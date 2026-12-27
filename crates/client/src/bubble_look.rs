//! Which look the bubbles wear: their videos, one of three looks with a still picture, or 3D models
//! ([`crate::unit_models`]).
//!
//! # Responsibility
//! - [`BubbleLook`] is the player's choice, a resource: the videos, a still picture in clear glass,
//!   in tinted half-transparent glass or on a solid token (the default), or 3D models. The match
//!   menu and `--bubble-look` write it; nothing else does. It holds from match to match, and
//!   [`crate::skirmish::settings`] remembers what the menu chose for the next start.
//! - [`BubbleStills`] is the authored data of the still looks, `assets/catalog/bubble_stills.ron`:
//!   the parameters of each look ([`StillLook`]) and, per atlas, which frame is its still and the
//!   circle of that frame the bubble shows ([`StillView`]).
//! - [`BubbleStills::restyle`] turns the uniform of a bubble in the video look into the one of a
//!   still look: the look's bits in the feature flags, the still's layer, and the still signals
//!   (its shots, its last hit) in the flipbook lanes, which a still does not play.
//!
//! # How it fits
//! The parameters of the three looks sit in one storage buffer every bubble material binds
//! ([`STILL_LOOKS_BUFFER`], binding 6), written once at startup. A bubble names its look by two
//! bits of its uniform, so a switch rewrites each bubble's uniform once and loads no media: a still
//! is a layer of the atlas the video look plays. `assets/shaders/bubble_still.wgsl` draws them.
//!
//! # Invariants
//! - In the video look nothing here touches a uniform: every value is the one of a client without
//!   this module.
//! - A flash starts at most once per [`BubbleStills::flash_gap_seconds`] of *real* time and bubble,
//!   also when the battle runs faster (photosensitivity): a weapon that fires faster flashes on
//!   every n-th shot, and a hit during the gap starts no new blink.
//! - A building is a tile with cut corners, a unit a ball; what a building does is in
//!   [`buildings`](self::BuildingCues).
//! - What a unit does besides ([`still_signs`], [`StillTrack`]) is a few bits and the ticks at which
//!   a motion or a cast began and ends, so a bubble's material changes with what it does and
//!   never while it goes on. Events flash; what lasts is a shape or a slow movement.
//! - An enemy's cast shows only as far as the snapshot publishes it: a change of mode. The
//!   viewer's own channels and prepared abilities come from its `PlayerView`.
//! - Sustained fire at one attack period keeps the lanes equal from shot to shot, so it modifies no
//!   material, as in the video look; a blink writes its bubble's uniform once, when it starts.
//! - The shot is the simulation's own release tick (`AttackSwing`), never a guess.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use asset_baker::manifest::FlipbookAtlasMeta;
use bevy::app::AppExit;
use bevy::prelude::*;
use bevy::render::storage::ShaderStorageBuffer;
use serde::Deserialize;
use sim_core::UnitArchetype;
use sim_types::{
    AnimState, AttackSwing, BubbleRenderInstance, Concealment, EntityId, PlayerView, ResourceKind,
    ShapeKind, Tick, WeaponVisualKind,
};

use crate::bubble_optics::{GlassShadowOptics, OpticsError};
use crate::bubble_shader::{BubbleUniformGpu, FLAG_LOOK_MASK, FLAG_LOOK_SHIFT};
use crate::flipbook_clock::CLOCK_UNITS_PER_TICK;
use crate::ResolvedAssetsRoot;

mod buildings;
pub use buildings::{BuildingCues, OwnBuilding};

/// Path of the still looks' data, relative to the assets root.
pub const BUBBLE_STILLS_PATH: &str = "catalog/bubble_stills.ron";

/// The only format version this client reads.
pub const BUBBLE_STILLS_FORMAT_VERSION: u32 = 1;

/// Fixed id of the still looks' parameters every bubble material binds at binding 6: one
/// [`StillLookGpu`] per still look, in the order of [`BubbleLook::STILL`]. All zero until
/// `bubble_stills.ron` is loaded at `Startup`, before any battle bubble is prepared.
pub const STILL_LOOKS_BUFFER: Handle<ShaderStorageBuffer> =
    Handle::weak_from_u128(0x57f1_1b0b_2026_1225_b0bb_1e10_0c4b_0c1a);

/// Bit of a still's `anim_mode` lane: `frame_count` holds the clock time its last blink began.
pub const STILL_HIT_BIT: u32 = 1 << 4;
/// Bit of a still's `anim_mode` lane: that blink is a hit the shield took.
pub const STILL_SHIELD_BIT: u32 = 1 << 5;

/// Ticks over which the simulation lets a published hit flash decay from 1 to 0
/// (`BubbleRenderInstance::hull_hit_flash`), so its value tells the tick of the hit.
const HIT_FLASH_TICKS: f32 = 8.0;

/// How the bubbles of a battle look.
#[derive(Resource, Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum BubbleLook {
    /// The unit's videos play in clear glass.
    Video,
    /// A still picture in clear glass.
    Clear,
    /// A still picture in half-transparent glass of the owner's colour.
    Tinted,
    /// A still picture on a solid token: the look a match starts in unless the player names another
    /// (Q0291).
    #[default]
    Solid,
    /// A 3D model on the ground where the unit has one ([`crate::unit_models`]), else the solid look.
    Models,
}

impl BubbleLook {
    /// Every look, in the order the match menu lists them.
    pub const ALL: [Self; 5] = [
        Self::Video,
        Self::Clear,
        Self::Tinted,
        Self::Solid,
        Self::Models,
    ];
    /// The looks with a still picture, in the order of [`STILL_LOOKS_BUFFER`].
    pub const STILL: [Self; 3] = [Self::Clear, Self::Tinted, Self::Solid];

    /// The look's name on the command line.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Video => "video",
            Self::Clear => "clear",
            Self::Tinted => "tinted",
            Self::Solid => "solid",
            Self::Models => "models",
        }
    }

    /// The look's caption in the match menu.
    #[must_use]
    pub const fn caption(self) -> &'static str {
        match self {
            Self::Video => "Video",
            Self::Clear => "Still, clear",
            Self::Tinted => "Still, tinted",
            Self::Solid => "Still, solid",
            Self::Models => "3D models",
        }
    }

    /// The look's bits in `BubbleUniformGpu::feature_flags`: 0 for the videos, else one more than
    /// its index in [`STILL_LOOKS_BUFFER`]. What has no 3D model is a solid token there.
    #[must_use]
    pub const fn flag_bits(self) -> u32 {
        let drawn = match self {
            Self::Models => Self::Solid,
            look => look,
        };
        (drawn as u32) << FLAG_LOOK_SHIFT
    }

    /// The look a bubble's feature flags name.
    #[must_use]
    pub const fn of_flags(flags: u32) -> Self {
        match (flags & FLAG_LOOK_MASK) >> FLAG_LOOK_SHIFT {
            1 => Self::Clear,
            2 => Self::Tinted,
            3 => Self::Solid,
            _ => Self::Video,
        }
    }
}

/// A look's name that is none of [`BubbleLook::ALL`].
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("unknown bubble look '{0}': expected video, clear, tinted, solid or models")]
pub struct UnknownBubbleLook(String);

impl FromStr for BubbleLook {
    type Err = UnknownBubbleLook;

    fn from_str(name: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|look| look.name() == name)
            .ok_or_else(|| UnknownBubbleLook(name.to_owned()))
    }
}

/// A failure to load valid still looks from the assets root.
#[derive(Debug, thiserror::Error)]
pub enum BubbleStillsError {
    /// The file could not be read.
    #[error("cannot read the still bubbles {path}: {source}")]
    Read {
        /// Exact attempted runtime path.
        path: PathBuf,
        /// Operating-system failure.
        source: std::io::Error,
    },
    /// The RON document does not match the schema.
    #[error("invalid still bubbles syntax: {0}")]
    Parse(#[from] ron::error::SpannedError),
    /// The document states a format version this client does not read.
    #[error("still bubbles format version {0} is not {BUBBLE_STILLS_FORMAT_VERSION}")]
    Version(u32),
    /// A value is not finite or outside its range.
    #[error("still bubbles: {name} = {value} is outside {min}..={max}")]
    Range {
        /// The value's schema name, behind its look's or atlas's.
        name: String,
        /// The authored value.
        value: f32,
        /// Least value allowed.
        min: f32,
        /// Greatest value allowed.
        max: f32,
    },
    /// A look's glass shadow is invalid.
    #[error("still bubbles: {0}")]
    Shadow(#[from] OpticsError),
}

/// Linear RGB, each channel in `[0, 1]`.
type LinearRgb = (f32, f32, f32);

/// How the still picture is graded and placed.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StillPicture {
    /// Exposure of the picture, in stops.
    pub exposure_stops: f32,
    /// Saturation of the picture; 1 leaves it.
    pub saturation: f32,
    /// Share of the difference to the blurred picture added back: local contrast.
    pub sharpen: f32,
    /// Radius of the bubble, in radii, that the edge of the still's view circle reaches.
    pub fill: f32,
}

/// What stands behind the picture.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StillPlate {
    /// The plate's own colour.
    pub color: LinearRgb,
    /// Opacity at the plate's middle: 0 is clear glass, 1 a solid token.
    pub opacity: f32,
    /// Opacity at the plate's edge.
    pub edge_opacity: f32,
    /// Share of the owner's colour in the plate's colour.
    pub owner_share: f32,
    /// Light behind the picture's middle, as a multiple of the plate's colour.
    pub core_light: f32,
    /// Strength of the ball's shading, on the plate fully and on the picture by a part.
    pub shade: f32,
}

/// The bubble's edge: a line in the owner's colour and the glow inside it.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StillEdge {
    /// Width of the line in radii.
    pub width: f32,
    /// Least width of the line in pixels.
    pub min_pixels: f32,
    /// Greatest width of the line in pixels.
    pub max_pixels: f32,
    /// Strength of the owner's colour glowing inwards from the line.
    pub inner_glow: f32,
    /// How much the line is lit as a round bevel: lighter towards the light, darker away from it.
    pub bevel: f32,
}

/// The light on the bubble.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StillGloss {
    /// Strength of the highlight towards the light.
    pub highlight: f32,
    /// Sharpness of the highlight: the exponent of its lobe.
    pub sharpness: f32,
    /// Strength of the light the ball gathers on the side away from the light.
    pub bounce: f32,
    /// Darkness of the soft halo around the picture, which parts it from what is behind.
    pub halo: f32,
}

/// The signals of what the unit does.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StillSignals {
    /// Colour of the flash of a shot, on the side of its target.
    pub shot_color: LinearRgb,
    /// Strength of that flash.
    pub shot: f32,
    /// Length of the flash of a shot, in seconds of game time.
    pub shot_seconds: f32,
    /// How far the picture is thrown back from the target by a shot, in radii.
    pub kick: f32,
    /// Length of that blink, in seconds of game time.
    pub hit_seconds: f32,
    /// Strength of the selection's light line inside the owner's.
    pub selection: f32,
    /// Strength of the low-health look.
    pub danger: f32,
    /// Health ratio below which the low-health look sets in.
    pub danger_below: f32,
}

/// The cues of what a unit does, alike in all three looks. Lengths are radii of the bubble, times
/// seconds of game time, colours linear RGB.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StillCues {
    /// A shot: how strongly the owner's line flares on the target's side.
    pub flare: f32,
    /// A shot: length of the flame beyond the line.
    pub burst: f32,
    /// A shot: how far the ball is thrown back.
    pub recoil: f32,
    /// A blow: how far the ball is thrown at its target.
    pub lunge: f32,
    /// A blow: colour of the slash.
    pub slash_color: LinearRgb,
    /// A blow: opacity of the slash.
    pub slash: f32,
    /// A hit: share of the picture inked in the blink's colour.
    pub hit_ink: f32,
    /// A hit: share of the plate lit.
    pub hit_plate: f32,
    /// A hit: how far the ball is jolted.
    pub hit_jolt: f32,
    /// Hit on the hull: half the width, at the rim, of the tear it opens. A hit on the shield opens none.
    pub hit_tear: f32,
    /// Walking: tilt of the picture to either side, in radians.
    pub tilt: f32,
    /// Walking: height of the bounce.
    pub bounce: f32,
    /// Walking: time of a stride, two bounces.
    pub stride_seconds: f32,
    /// Moving: length of the nose ahead.
    pub nose: f32,
    /// Working: how far the ball nods at its work.
    pub nod: f32,
    /// Working: time of a nod.
    pub nod_seconds: f32,
    /// Channelling: time the arc takes round the ball.
    pub channel_seconds: f32,
    /// Carrying: colour of a crystal.
    pub crystal_color: LinearRgb,
    /// Carrying: colour of gas.
    pub gas_color: LinearRgb,
    /// Carrying: size of the load.
    pub load: f32,
    /// Anchored: colour of the feet.
    pub feet_color: LinearRgb,
    /// Anchored: size of the feet.
    pub feet: f32,
    /// Casting and changing mode: colour of the ring that fills.
    pub progress_color: LinearRgb,
    /// Casting and changing mode: opacity of that ring.
    pub progress: f32,
    /// Hidden: dashes of the owner's line.
    pub dashes: f32,
    /// Hidden: drawn share of a dash.
    pub dash_share: f32,
    /// Hidden: opacity left to the body.
    pub hidden_body: f32,
    /// A flyer: radius of its ball in radii of the bubble. Around it stands a clear shell, through
    /// which the units below show; 1 is a ball without a shell.
    pub flyer_ball: f32,
    /// A flyer: width in radii of the line around its shell, in the owner's colour.
    pub flyer_line: f32,
    /// A flyer: opacity of the owner's colour at the shell's edge.
    pub flyer_tint: f32,
    /// What a building tells.
    pub buildings: BuildingCues,
}

impl StillCues {
    /// Checks every value's range.
    fn validate(&self) -> Result<(), BubbleStillsError> {
        for (name, value, min, max) in [
            ("flare", self.flare, 0.0, 1.0),
            ("burst", self.burst, 0.0, 1.0),
            ("recoil", self.recoil, 0.0, 0.3),
            ("lunge", self.lunge, 0.0, 0.3),
            ("slash", self.slash, 0.0, 1.0),
            ("hit_ink", self.hit_ink, 0.0, 1.0),
            ("hit_plate", self.hit_plate, 0.0, 1.0),
            ("hit_jolt", self.hit_jolt, 0.0, 0.3),
            ("hit_tear", self.hit_tear, 0.0, 0.3),
            ("tilt", self.tilt, 0.0, 0.5),
            ("bounce", self.bounce, 0.0, 0.3),
            ("stride_seconds", self.stride_seconds, 0.2, 5.0),
            ("nose", self.nose, 0.0, 0.4),
            ("nod", self.nod, 0.0, 0.3),
            ("nod_seconds", self.nod_seconds, 0.2, 5.0),
            ("channel_seconds", self.channel_seconds, 0.5, 10.0),
            ("load", self.load, 0.0, 0.6),
            ("feet", self.feet, 0.0, 0.4),
            ("progress", self.progress, 0.0, 1.0),
            ("dashes", self.dashes, 1.0, 40.0),
            ("dash_share", self.dash_share, 0.0, 1.0),
            ("hidden_body", self.hidden_body, 0.0, 1.0),
            ("flyer_ball", self.flyer_ball, 0.3, 1.0),
            ("flyer_line", self.flyer_line, 0.0, 0.3),
            ("flyer_tint", self.flyer_tint, 0.0, 1.0),
        ] {
            check(value, min, max, || format!("cues.{name}"))?;
        }
        self.buildings.validate()
    }
}

/// The parameters of one still look.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StillLook {
    /// The picture's grading and size.
    pub picture: StillPicture,
    /// What stands behind it.
    pub plate: StillPlate,
    /// The line in the owner's colour.
    pub edge: StillEdge,
    /// The light on the bubble.
    pub gloss: StillGloss,
    /// What tells what the unit does.
    pub signals: StillSignals,
    /// The bubble's shadow on the ground, in place of `bubble_optics.ron`'s.
    pub shadow: GlassShadowOptics,
}

mod gpu_layout {
    //! Holds one `ShaderType` struct, so the lint expectation below covers nothing else.
    #![expect(
        dead_code,
        reason = "the ShaderType derive emits layout checks nothing calls"
    )]

    use bevy::prelude::*;
    use bevy::render::render_resource::ShaderType;

    /// One [`StillLook`](super::StillLook) as `struct StillLook` of `bubble_still.wgsl`; times in
    /// flipbook clock units.
    #[derive(Debug, Clone, Copy, Default, PartialEq, ShaderType)]
    pub struct StillLookGpu {
        /// Exposure stops, saturation, sharpening, fill.
        pub picture: Vec4,
        /// Linear RGB, opacity in the middle.
        pub plate: Vec4,
        /// Owner's share, core light, shade, opacity at the edge.
        pub body: Vec4,
        /// Width in radii, least and greatest width in pixels, inner glow.
        pub edge: Vec4,
        /// Highlight, its sharpness, bounce, halo.
        pub gloss: Vec4,
        /// Linear RGB of a shot's flash, its strength.
        pub shot: Vec4,
        /// Shot length, hit length, kick in radii, unused.
        pub times: Vec4,
        /// Selection strength, danger strength, the health ratio it sets in below, bevel.
        pub signs: Vec4,
        /// Flare of the line at a shot, flame beyond it, recoil, lunge.
        pub fire: Vec4,
        /// Linear RGB of a slash, its opacity.
        pub blow: Vec4,
        /// Ink of a struck picture, light of its plate, jolt, unused.
        pub struck: Vec4,
        /// Tilt in radians, bounce, seconds of a stride, nose.
        pub motion: Vec4,
        /// Nod, its seconds, seconds of a channel's turn, unused.
        pub work: Vec4,
        /// Linear RGB of a crystal, size of a load.
        pub crystal: Vec4,
        /// Linear RGB of gas, unused.
        pub gas: Vec4,
        /// Linear RGB of an anchored unit's feet, their size.
        pub clamps: Vec4,
        /// Linear RGB of the progress ring, its opacity.
        pub progress: Vec4,
        /// Dashes of a hidden unit's line, their drawn share, opacity of its body, unused.
        pub hidden: Vec4,
        /// A building's tile: half its width and height, cut of its corners, width of its gauge.
        pub tile: Vec4,
        /// Fill of its picture, opacity of what is not raised yet, reach of finished work, light
        /// lost without power.
        pub state: Vec4,
        /// Linear RGB of a morphing building's gauge, unused.
        pub morph: Vec4,
        /// A flyer's ball, width of its shell's line, tint of the shell, unused.
        pub flyer: Vec4,
    }
}
pub use gpu_layout::StillLookGpu;

impl StillLook {
    /// The look as the shader reads it.
    #[must_use]
    #[expect(
        clippy::cast_precision_loss,
        reason = "the clock's units per tick, 1024, are exact in f32"
    )]
    pub fn gpu(&self, cues: &StillCues) -> StillLookGpu {
        let rgb = |(r, g, b): LinearRgb, w: f32| Vec4::new(r, g, b, w);
        let units = |seconds: f32| {
            seconds * f32::from(sim_types::TICKS_PER_SECOND) * CLOCK_UNITS_PER_TICK as f32
        };
        let Self {
            picture,
            plate,
            edge,
            gloss,
            signals,
            shadow: _,
        } = self;
        let dome = &cues.buildings;
        StillLookGpu {
            picture: Vec4::new(
                picture.exposure_stops,
                picture.saturation,
                picture.sharpen,
                picture.fill,
            ),
            plate: rgb(plate.color, plate.opacity),
            body: Vec4::new(
                plate.owner_share,
                plate.core_light,
                plate.shade,
                plate.edge_opacity,
            ),
            edge: Vec4::new(
                edge.width,
                edge.min_pixels,
                edge.max_pixels,
                edge.inner_glow,
            ),
            gloss: Vec4::new(gloss.highlight, gloss.sharpness, gloss.bounce, gloss.halo),
            shot: rgb(signals.shot_color, signals.shot),
            times: Vec4::new(
                units(signals.shot_seconds),
                units(signals.hit_seconds),
                signals.kick,
                0.0,
            ),
            signs: Vec4::new(
                signals.selection,
                signals.danger,
                signals.danger_below,
                edge.bevel,
            ),
            fire: Vec4::new(cues.flare, cues.burst, cues.recoil, cues.lunge),
            blow: rgb(cues.slash_color, cues.slash),
            struck: Vec4::new(cues.hit_ink, cues.hit_plate, cues.hit_jolt, cues.hit_tear),
            motion: Vec4::new(cues.tilt, cues.bounce, cues.stride_seconds, cues.nose),
            work: Vec4::new(cues.nod, cues.nod_seconds, cues.channel_seconds, 0.0),
            crystal: rgb(cues.crystal_color, cues.load),
            gas: rgb(cues.gas_color, 0.0),
            clamps: rgb(cues.feet_color, cues.feet),
            progress: rgb(cues.progress_color, cues.progress),
            hidden: Vec4::new(cues.dashes, cues.dash_share, cues.hidden_body, 0.0),
            tile: Vec4::new(dome.tile.0, dome.tile.1, dome.corner, dome.gauge),
            state: Vec4::new(dome.fill, dome.ghost, dome.finish, dome.unpowered_dim),
            morph: rgb(dome.morph_color, 0.0),
            flyer: Vec4::new(cues.flyer_ball, cues.flyer_line, cues.flyer_tint, 0.0),
        }
    }

    /// Checks every value's range; `look` names the look in the error.
    fn validate(&self, look: &str) -> Result<(), BubbleStillsError> {
        let Self {
            picture,
            plate,
            edge,
            gloss,
            signals,
            shadow,
        } = self;
        for (name, value, min, max) in [
            ("picture.exposure_stops", picture.exposure_stops, -2.0, 3.0),
            ("picture.saturation", picture.saturation, 0.0, 3.0),
            ("picture.sharpen", picture.sharpen, 0.0, 3.0),
            ("picture.fill", picture.fill, 0.4, 1.4),
            ("plate.color.0", plate.color.0, 0.0, 1.0),
            ("plate.color.1", plate.color.1, 0.0, 1.0),
            ("plate.color.2", plate.color.2, 0.0, 1.0),
            ("plate.opacity", plate.opacity, 0.0, 1.0),
            ("plate.edge_opacity", plate.edge_opacity, 0.0, 1.0),
            ("plate.owner_share", plate.owner_share, 0.0, 1.0),
            ("plate.core_light", plate.core_light, 0.0, 4.0),
            ("plate.shade", plate.shade, 0.0, 1.0),
            ("edge.width", edge.width, 0.0, 0.3),
            ("edge.min_pixels", edge.min_pixels, 0.5, 6.0),
            ("edge.max_pixels", edge.max_pixels, edge.min_pixels, 16.0),
            ("edge.inner_glow", edge.inner_glow, 0.0, 2.0),
            ("edge.bevel", edge.bevel, 0.0, 1.0),
            ("gloss.highlight", gloss.highlight, 0.0, 4.0),
            ("gloss.sharpness", gloss.sharpness, 1.0, 400.0),
            ("gloss.bounce", gloss.bounce, 0.0, 2.0),
            ("gloss.halo", gloss.halo, 0.0, 1.0),
            ("signals.shot_color.0", signals.shot_color.0, 0.0, 1.0),
            ("signals.shot_color.1", signals.shot_color.1, 0.0, 1.0),
            ("signals.shot_color.2", signals.shot_color.2, 0.0, 1.0),
            ("signals.shot", signals.shot, 0.0, 4.0),
            ("signals.shot_seconds", signals.shot_seconds, 0.05, 1.0),
            ("signals.kick", signals.kick, 0.0, 0.3),
            ("signals.hit_seconds", signals.hit_seconds, 0.05, 1.0),
            ("signals.selection", signals.selection, 0.0, 2.0),
            ("signals.danger", signals.danger, 0.0, 2.0),
            ("signals.danger_below", signals.danger_below, 0.0, 1.0),
        ] {
            check(value, min, max, || format!("{look}.{name}"))?;
        }
        Ok(shadow.validate()?)
    }
}

/// Refuses a `value` that is not finite or outside `min..=max`, by `name`.
fn check(
    value: f32,
    min: f32,
    max: f32,
    name: impl FnOnce() -> String,
) -> Result<(), BubbleStillsError> {
    if value.is_finite() && (min..=max).contains(&value) {
        return Ok(());
    }
    Err(BubbleStillsError::Range {
        name: name(),
        value,
        min,
        max,
    })
}

/// The circle of a frame a bubble shows, as shares of the frame: `(0, 0)` is its top left corner.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StillView {
    /// The circle's centre.
    pub centre: (f32, f32),
    /// The circle's radius.
    pub radius: f32,
}

impl StillView {
    /// The circle in one lane: ten bits each for the centre's x, its y and the radius, in steps of
    /// 1/1023 of the frame.
    #[must_use]
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "each value is clamped to 0..=1023 before the conversion"
    )]
    pub fn packed(self) -> u32 {
        let step = |value: f32| (value.clamp(0.0, 1.0) * 1023.0).round() as u32;
        step(self.centre.0) | step(self.centre.1) << 10 | step(self.radius) << 20
    }

    /// Checks that the circle's centre lies in the frame and its radius is of a usable size.
    fn validate(self, atlas: &str) -> Result<(), BubbleStillsError> {
        for (name, value, min) in [
            ("centre.0", self.centre.0, 0.0),
            ("centre.1", self.centre.1, 0.0),
            ("radius", self.radius, 0.05),
        ] {
            check(value, min, 1.0, || format!("{atlas}.{name}"))?;
        }
        Ok(())
    }
}

/// The still of one atlas: a frame of one of its states and the circle of it that is shown.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Still {
    /// The state whose clip the frame is taken from.
    pub state: AnimState,
    /// The frame, counted from the clip's first; past the clip's end it is the last.
    pub frame: u32,
    /// The part of the frame the bubble shows.
    pub view: StillView,
}

impl Still {
    /// The still's layer in the atlas `meta`; the first layer when the atlas lacks the state.
    fn layer(&self, meta: Option<&FlipbookAtlasMeta>) -> u32 {
        meta.and_then(|meta| meta.actions.get(&self.state))
            .map_or(0, |slice| {
                slice.start_frame + self.frame.min(slice.frame_count.saturating_sub(1))
            })
    }
}

/// The parameters of the three still looks.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StillLooks {
    /// [`BubbleLook::Clear`].
    pub clear: StillLook,
    /// [`BubbleLook::Tinted`].
    pub tinted: StillLook,
    /// [`BubbleLook::Solid`].
    pub solid: StillLook,
}

/// The authored data of the still looks (`assets/catalog/bubble_stills.ron`).
#[derive(Resource, Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BubbleStills {
    /// The document's format version, [`BUBBLE_STILLS_FORMAT_VERSION`].
    pub format_version: u32,
    /// Least real time between the starts of two flashes, or of two blinks, of one bubble.
    pub flash_gap_seconds: f32,
    /// The three looks.
    pub looks: StillLooks,
    /// The cues of what a unit does, alike in the three looks.
    pub cues: StillCues,
    /// The still of an atlas [`Self::stills`] does not name.
    pub default_still: Still,
    /// The stills by atlas name: the identity's slug, or `<slug>-<mode>` and `<slug>-<load>`.
    pub stills: BTreeMap<String, Still>,
}

/// What a still bubble has shown so far that its next frame depends on.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct StillTrack {
    /// Simulation tick of the hit whose blink began last, and whether the shield took it.
    pub blink: Option<(Tick, bool)>,
    /// Whether the unit is on its way, and the tick it set off or stopped; `None` until it first
    /// moves.
    pub motion: Option<(Tick, bool)>,
    /// Last tick of the cast or change of mode under way or just ended, and its length in ticks.
    pub progress: Option<(Tick, u16)>,
    /// Whether it is a building being raised.
    pub raising: bool,
    /// Tick the front job of the viewer's own building ends at.
    pub job: Option<Tick>,
}

/// Bits of a still bubble's `is_attacking` lane: what the unit does, as `STILL_MELEE` and the
/// constants after it in `bubble_dome.wgsl`.
pub mod still_sign {
    /// Its weapon strikes at arm's length.
    pub const MELEE: u32 = 1;
    /// It is on its way; `shield_hit_flash` holds the tick it set off (or, without the bit, stopped).
    pub const MOVING: u32 = 1 << 1;
    /// It carries minerals.
    pub const CRYSTAL: u32 = 1 << 2;
    /// It carries gas.
    pub const GAS: u32 = 1 << 3;
    /// It stands in a mode that cannot move.
    pub const ANCHORED: u32 = 1 << 4;
    /// It channels, with no end the client knows.
    pub const CHANNEL: u32 = 1 << 5;
    /// It gathers or builds.
    pub const WORKING: u32 = 1 << 6;
    /// It flies.
    pub const FLYING: u32 = 1 << 7;
    /// It is cloaked or burrowed.
    pub const HIDDEN: u32 = 1 << 8;
    /// It is a building that could work: it has a gauge, empty while it does nothing.
    pub const GAUGE: u32 = 1 << 9;
    /// It trains, researches or morphs: the gauge holds `build_progress`.
    pub const WORKS: u32 = 1 << 10;
    /// That work changes the building itself.
    pub const MORPHS: u32 = 1 << 11;
    /// It stands without power.
    pub const UNPOWERED: u32 = 1 << 12;
}

/// Least ticks a bubble shows that it moves, or stands, before it shows the other: a unit that is
/// nudged in a crowd does not flicker between the two.
const MOTION_HOLD_TICKS: u32 = 6;
/// Way in world units per tick, as records publish velocity, above which a unit shows that it moves.
const MOVING_SPEED: f32 = 0.012;
/// Ticks after its end during which a finished cast still shows its ring opening.
const PROGRESS_PULSE_TICKS: u32 = 8;
/// Height above its ground, in world units, from which a unit counts as flying.
const FLYING_HEIGHT: f32 = 0.5;

/// Whether `record` counts as flying, so a still look draws it as a ball in a clear shell.
fn flies(record: &BubbleRenderInstance) -> bool {
    record.world_pos[2] - record.ground_z > FLYING_HEIGHT
}

/// How far `at` lies outside what `record`'s look draws solid, negative inside: a ball, of a flyer
/// in a still look the ball inside its clear shell, and of a building there its tile. `at` and the
/// result are in radii of the bubble, `at` from its middle along the screen's axes; `stills` is none
/// in the video look. It is the outline `still_fragment` and `still_tile` draw.
#[must_use]
pub fn picture_edge(stills: Option<&BubbleStills>, record: &BubbleRenderInstance, at: Vec2) -> f32 {
    let Some(BubbleStills { cues, .. }) = stills else {
        return at.length() - 1.0;
    };
    match record.shape {
        ShapeKind::BuildingDome { .. } => cues.buildings.tile_edge(at),
        ShapeKind::UnitSphere if flies(record) => at.length() - cues.flyer_ball,
        ShapeKind::UnitSphere => at.length() - 1.0,
    }
}

/// What the viewer's view tells of a unit's casting beyond the snapshot. Of another player's unit it
/// tells that it casts, and not for how much longer.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct OwnCast {
    /// Whether it channels a spell or restores a unit; of another player's, or prepares an ability.
    pub channels: bool,
    /// Last tick and length in ticks of the ability it prepares.
    pub prepares: Option<(Tick, u16)>,
    /// Last tick and length in ticks of the morph it is in, as an egg or a cocoon.
    pub morphs: Option<(Tick, u16)>,
    /// What its own building does.
    pub building: OwnBuilding,
}

impl OwnCast {
    /// The casting of `unit` in `view`, whose lists are sorted by unit.
    #[must_use]
    pub fn of(view: &PlayerView, unit: EntityId) -> Self {
        let channels = view
            .channel_states
            .binary_search_by_key(&unit, |held| held.entity)
            .is_ok()
            || view
                .healings
                .binary_search_by_key(&unit, |healing| healing.entity)
                .is_ok()
            || view.casting_others.binary_search(&unit).is_ok();
        let span = |remaining: u32, total: u32| {
            let length = u16::try_from(total).unwrap_or(u16::MAX);
            (Tick(view.tick.0.saturating_add(remaining)), length)
        };
        let prepares = view
            .ability_preps
            .binary_search_by_key(&unit, |prep| prep.entity)
            .ok()
            .map(|index| {
                let prep = view.ability_preps[index];
                span(prep.remaining_ticks, prep.total_ticks)
            });
        let morphs = view
            .unit_morph(unit)
            .map(|morph| span(morph.remaining_ticks, morph.total_ticks));
        Self {
            channels,
            prepares,
            morphs,
            building: OwnBuilding::default(),
        }
    }

    /// What the video look shows of it: only that the unit casts, so an ability it prepares counts as
    /// a channel.
    #[must_use]
    pub fn in_a_video(self) -> Self {
        Self {
            channels: self.channels || self.prepares.is_some(),
            ..Self::default()
        }
    }
}

/// The [`still_sign`] bits of `record`, but for its motion: `kind` is its archetype and `cast` what
/// its owner knows of its casting.
#[must_use]
pub fn still_signs(
    record: &BubbleRenderInstance,
    kind: Option<&UnitArchetype>,
    cast: OwnCast,
) -> u32 {
    let anchored = record.stance.transition.is_none()
        && record.concealment != Concealment::Burrowed
        && record
            .stance
            .mode
            .and_then(|mode| kind?.modes.get(usize::from(mode)))
            .is_some_and(|mode| mode.is_immobile);
    let working = record.anim_state == AnimState::Cast && !cast.channels;
    [
        (
            still_sign::MELEE,
            record.weapon_visual == WeaponVisualKind::MeleeSlash,
        ),
        (
            still_sign::CRYSTAL,
            record.carried == Some(ResourceKind::Mineral),
        ),
        (still_sign::GAS, record.carried == Some(ResourceKind::Gas)),
        (still_sign::ANCHORED, anchored),
        (
            // A change of mode that can be broken off is a channel too, but its ring tells more.
            still_sign::CHANNEL,
            cast.channels && record.stance.transition.is_none(),
        ),
        (still_sign::WORKING, working),
        (still_sign::FLYING, flies(record)),
        (still_sign::HIDDEN, record.concealment.is_concealed()),
    ]
    .into_iter()
    .filter_map(|(bit, set)| set.then_some(bit))
    .fold(cast.building.signs, |signs, bit| signs | bit)
}

impl StillTrack {
    /// The track of a bubble that has shown nothing yet.
    pub const NEW: Self = Self {
        blink: None,
        motion: None,
        progress: None,
        raising: false,
        job: None,
    };

    /// The track after a record with the decaying hit flashes `hull` and `shield` (0 to 1) is
    /// presented at `presented`: a published hit begins a new blink unless the last one began less
    /// than `gap` ticks before it.
    #[must_use]
    pub fn struck(self, (hull, shield): (f32, f32), presented: Tick, gap: u32) -> Self {
        let on_shield = shield > hull;
        let flash = shield.max(hull);
        if flash <= 0.0 {
            return self;
        }
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "the flash is clamped to [0, 1], so the age is 0..=8"
        )]
        let age = ((1.0 - flash.min(1.0)) * HIT_FLASH_TICKS).round() as u32;
        let struck = presented.0.saturating_sub(age);
        let new = self
            .blink
            .is_none_or(|(last, _)| struck < last.0 || struck - last.0 >= gap);
        if new {
            Self {
                blink: Some((Tick(struck), on_shield)),
                ..self
            }
        } else {
            self
        }
    }

    /// The track after `record` is presented at `presented`: its hits ([`Self::struck`]), whether
    /// it moves, held for [`MOTION_HOLD_TICKS`], and the change of mode it is in, the ability
    /// `cast` prepares or the morph it tells of.
    #[must_use]
    pub fn observed(
        self,
        record: &BubbleRenderInstance,
        cast: OwnCast,
        presented: Tick,
        gap: u32,
    ) -> Self {
        let building = buildings::is_building(record);
        let hits = (record.hull_hit_flash, record.shield_hit_flash);
        let moves = record.velocity[0].hypot(record.velocity[1]) > MOVING_SPEED;
        let motion = match self.motion {
            Some((since, moving))
                if moving != moves && presented.0.saturating_sub(since.0) >= MOTION_HOLD_TICKS =>
            {
                Some((presented, moves))
            }
            None if moves => Some((presented, true)),
            held => held,
        };
        let changes = record.stance.transition.map(|change| {
            let end = presented
                .0
                .saturating_add(u32::from(change.remaining_ticks));
            (Tick(end), change.nominal_ticks.max(1))
        });
        let ended = self.progress.filter(|(end, _)| {
            // One that was broken off shows no end.
            let pulse = if building {
                buildings::FINISH_TICKS
            } else {
                PROGRESS_PULSE_TICKS
            };
            (end.0.saturating_sub(1)..end.0 + pulse).contains(&presented.0)
        });
        let track = Self {
            motion,
            progress: changes.or(cast.prepares).or(cast.morphs).or(ended),
            ..self.struck(hits, presented, gap)
        };
        if building {
            track.observed_building(record, cast.building, presented)
        } else {
            track
        }
    }
}

/// The lanes of the flashes of a unit in `swing`: the loop's period and the clock time in it at
/// which a flash begins, `(0, 0)` without a swing.
///
/// The loop is the attack period, or as many of them as reach `gap` ticks, and a flash begins at
/// the release of a shot. Sustained fire at one period keeps both values from swing to swing.
#[must_use]
pub fn shot_lanes(swing: Option<AttackSwing>, presented: Tick, gap: u32) -> (u32, u32) {
    let Some(swing) = swing else {
        return (0, 0);
    };
    let period = u32::from(swing.period_ticks).max(1);
    let release = i64::from(presented.0) - i64::from(swing.elapsed_ticks)
        + i64::from(swing.damage_point_ticks);
    let phase = u32::try_from(release.rem_euclid(i64::from(period))).unwrap_or(0);
    let shots = gap.div_ceil(period).max(1);
    (
        (period * shots).wrapping_mul(CLOCK_UNITS_PER_TICK),
        phase.wrapping_mul(CLOCK_UNITS_PER_TICK),
    )
}

impl BubbleStills {
    /// Loads and validates the data of the assets root `root`; nothing is substituted on failure.
    ///
    /// # Errors
    /// [`BubbleStillsError::Read`] when the file cannot be read, else as [`Self::parse`].
    pub fn load(root: &Path) -> Result<Self, BubbleStillsError> {
        let path = root.join(BUBBLE_STILLS_PATH);
        let text = std::fs::read_to_string(&path)
            .map_err(|source| BubbleStillsError::Read { path, source })?;
        Self::parse(&text)
    }

    /// Parses and validates a document.
    ///
    /// # Errors
    /// The first [`BubbleStillsError`] that applies.
    pub fn parse(text: &str) -> Result<Self, BubbleStillsError> {
        let data: Self = ron::from_str(text)?;
        if data.format_version != BUBBLE_STILLS_FORMAT_VERSION {
            return Err(BubbleStillsError::Version(data.format_version));
        }
        check(data.flash_gap_seconds, 1.0 / 3.0, 5.0, || {
            "flash_gap_seconds".to_owned()
        })?;
        for look in BubbleLook::STILL {
            if let Some(parameters) = data.look(look) {
                parameters.validate(look.name())?;
            }
        }
        data.cues.validate()?;
        data.default_still.view.validate("default_still")?;
        for (atlas, still) in &data.stills {
            still.view.validate(atlas)?;
        }
        Ok(data)
    }

    /// The parameters of `look`; `None` for the videos.
    #[must_use]
    pub const fn look(&self, look: BubbleLook) -> Option<&StillLook> {
        match look {
            BubbleLook::Video => None,
            BubbleLook::Clear => Some(&self.looks.clear),
            BubbleLook::Tinted => Some(&self.looks.tinted),
            BubbleLook::Solid | BubbleLook::Models => Some(&self.looks.solid),
        }
    }

    /// The three looks as [`STILL_LOOKS_BUFFER`] holds them.
    #[must_use]
    pub fn gpu(&self) -> [StillLookGpu; 3] {
        [
            self.looks.clear.gpu(&self.cues),
            self.looks.tinted.gpu(&self.cues),
            self.looks.solid.gpu(&self.cues),
        ]
    }

    /// [`Self::flash_gap_seconds`] in ticks of a battle that runs at `speed` times real time.
    #[must_use]
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss,
        reason = "the gap is validated to at most 5 seconds and the speed is a small multiple"
    )]
    pub fn flash_gap_ticks(&self, speed: u32) -> u32 {
        (self.flash_gap_seconds * f32::from(sim_types::TICKS_PER_SECOND) * speed.max(1) as f32)
            .ceil() as u32
    }

    /// `uniform`, the bubble of `record` in the video look, in the still look `look`: the still
    /// of the atlas `meta`, the flashes of its swing and the blink in `track`. A foundation shows
    /// the still of what will stand there. The video look gets the uniform back with one sign more:
    /// that the unit channels.
    #[must_use]
    pub fn restyle(
        &self,
        look: BubbleLook,
        uniform: BubbleUniformGpu,
        meta: Option<&FlipbookAtlasMeta>,
        swing: Option<AttackSwing>,
        track: StillTrack,
        at: StillInstant,
    ) -> BubbleUniformGpu {
        if look == BubbleLook::Video {
            return BubbleUniformGpu {
                is_attacking: uniform.is_attacking | at.signs & still_sign::CHANNEL,
                ..uniform
            };
        }
        let still = meta
            .and_then(|meta| self.stills.get(&meta.name))
            .unwrap_or(&self.default_still);
        let frame_base = still.layer(meta);
        // A building never turns its hull.
        let turreted = at.turreted || uniform.shape_kind == 1;
        let aim_angle_rad = match (swing, turreted) {
            (None, _) => 0.0,
            (Some(_), true) => uniform.aim_angle_rad,
            (Some(_), false) => uniform.heading_angle_rad,
        };
        let (anim_period, anim_origin) = shot_lanes(swing, at.presented, at.flash_gap);
        let (anim_mode, frame_count) = track.blink.map_or((0, 0), |(struck, shield)| {
            let kind = if shield { STILL_SHIELD_BIT } else { 0 };
            (
                STILL_HIT_BIT | kind,
                struck.0.wrapping_mul(CLOCK_UNITS_PER_TICK),
            )
        });
        let moving = track.motion.is_some_and(|(_, moving)| moving);
        // Ticks are exact in f32 for 186 hours of play; 0 says that nothing is held.
        #[expect(
            clippy::cast_precision_loss,
            reason = "a tick stays below 2^24 for 186 hours of play"
        )]
        let tick = |tick: Tick| tick.0.max(1) as f32;
        BubbleUniformGpu {
            is_attacking: at.signs | if moving { still_sign::MOVING } else { 0 },
            feature_flags: uniform.feature_flags & !FLAG_LOOK_MASK | look.flag_bits(),
            frame_base,
            anim_origin,
            anim_period,
            anim_mode,
            frame_count,
            anim_offset: still.view.packed(),
            aim_angle_rad,
            // The blink's clock replaces the decaying flashes, which would modify the material on
            // every tick of their decay; their lanes hold the ticks of the motion and the cast.
            shield_hit_flash: track.motion.map_or(0.0, |(since, _)| tick(since)),
            hull_hit_flash: track.progress.map_or(0.0, |(end, _)| tick(end)),
            hull_hit_angle_rad: track.progress.map_or(0.0, |(_, length)| f32::from(length)),
            ..uniform
        }
    }
}

/// What a still bubble tells besides its record's uniform, and when it is presented.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StillInstant {
    /// Whether the unit's weapon aims with a turret, so a shot flashes where the turret points;
    /// else it flashes ahead of the hull, which a hull weapon turns to its target.
    pub turreted: bool,
    /// The unit's [`still_sign`] bits ([`still_signs`]).
    pub signs: u32,
    /// Tick of the presented snapshot.
    pub presented: Tick,
    /// Least ticks between two flashes of one bubble ([`BubbleStills::flash_gap_ticks`]).
    pub flash_gap: u32,
}

/// Registers [`BubbleLook`] and loads [`BubbleStills`] at startup into [`STILL_LOOKS_BUFFER`].
pub struct BubbleLookPlugin;

impl Plugin for BubbleLookPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<BubbleLook>()
            .add_systems(Startup, load_bubble_stills);
    }
}

/// Inserts the shipped data and writes it into the shared buffer, or logs the typed failure and
/// ends the app with an error.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
fn load_bubble_stills(
    mut commands: Commands<'_, '_>,
    root: Res<'_, ResolvedAssetsRoot>,
    buffers: Option<ResMut<'_, Assets<ShaderStorageBuffer>>>,
    mut exit: EventWriter<'_, AppExit>,
) {
    match BubbleStills::load(root.as_path()) {
        Ok(stills) => {
            if let Some(buffer) =
                buffers.and_then(|buffers| buffers.into_inner().get_mut(STILL_LOOKS_BUFFER.id()))
            {
                buffer.set_data(stills.gpu());
            }
            commands.insert_resource(stills);
        }
        Err(error) => {
            error!("{error}");
            exit.send(AppExit::error());
        }
    }
}

#[cfg(test)]
#[allow(
    clippy::expect_used,
    reason = "a failed test is a panic; each message states what it relies on"
)]
mod tests {
    use super::*;

    fn assets() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets")
    }

    fn shipped() -> BubbleStills {
        BubbleStills::load(&assets()).expect("the shipped stills load")
    }

    fn swing(elapsed: u16, damage_point: u16, period: u16) -> AttackSwing {
        AttackSwing {
            elapsed_ticks: elapsed,
            damage_point_ticks: damage_point,
            period_ticks: period,
        }
    }

    /// Whether a flash begins at the clock time of `tick`, as the shader reads the lanes.
    fn flashes_at((period, origin): (u32, u32), tick: u32) -> bool {
        (tick * CLOCK_UNITS_PER_TICK) % period == origin % period
    }

    #[test]
    fn every_shipped_still_is_a_frame_of_its_atlas() {
        for (atlas, still) in &shipped().stills {
            let path = assets().join(format!("textures/{atlas}.flipbook.ron"));
            let text = std::fs::read_to_string(&path).expect("the still names a shipped atlas");
            let meta: FlipbookAtlasMeta = ron::from_str(&text).expect("a manifest");
            let slice = meta.actions.get(&still.state).expect("the atlas has it");
            assert!(still.frame < slice.frame_count, "{atlas}");
            assert_eq!(still.layer(Some(&meta)), slice.start_frame + still.frame);
        }
    }

    #[test]
    fn a_flash_begins_at_the_release_and_sustained_fire_keeps_the_lanes() {
        // Swings of 20 ticks from tick 100, released 3 ticks in.
        let gap = 9;
        let lanes = shot_lanes(Some(swing(0, 3, 20)), Tick(100), gap);
        for tick in 100..180 {
            let elapsed = u16::try_from((tick - 100) % 20).expect("small");
            assert_eq!(
                shot_lanes(Some(swing(elapsed, 3, 20)), Tick(tick), gap),
                lanes
            );
            assert_eq!(flashes_at(lanes, tick), elapsed == 3, "tick {tick}");
        }
        assert_eq!(shot_lanes(None, Tick(100), gap), (0, 0));
    }

    #[test]
    fn a_fast_weapon_flashes_on_every_nth_shot_at_every_speed() {
        let stills = shipped();
        for speed in 1..=4 {
            let gap = stills.flash_gap_ticks(speed);
            assert!(gap * 3 > 25 * speed, "at most three a second of real time");
            let lanes = shot_lanes(Some(swing(1, 1, 4)), Tick(41), gap);
            let flashes: Vec<u32> = (0..400).filter(|tick| flashes_at(lanes, *tick)).collect();
            assert!(flashes.len() > 1);
            assert!(flashes.windows(2).all(|pair| pair[1] - pair[0] >= gap));
            assert!(flashes.iter().all(|tick| tick % 4 == 1), "each is a shot");
        }
    }

    #[test]
    fn a_blink_starts_with_its_hit_and_never_within_the_gap_of_the_last() {
        let gap = 9;
        let quiet = StillTrack::default();
        assert_eq!(quiet.struck((0.0, 0.0), Tick(50), gap), quiet);
        // First seen two ticks late: the flash has decayed by two eighths.
        let struck = quiet.struck((0.75, 0.0), Tick(52), gap);
        assert_eq!(struck.blink, Some((Tick(50), false)));
        assert_eq!(struck.struck((0.5, 0.0), Tick(54), gap), struck);
        assert_eq!(struck.struck((0.0, 1.0), Tick(58), gap), struck);
        let again = struck.struck((0.0, 1.0), Tick(59), gap);
        assert_eq!(again.blink, Some((Tick(59), true)));
    }

    pub(super) fn record() -> BubbleRenderInstance {
        BubbleRenderInstance {
            entity_id: EntityId(1),
            shape: ShapeKind::UnitSphere,
            silhouette: sim_types::SilhouetteClass::HeavyHex,
            unit_type: sim_types::UnitTypeId::default(),
            owner: sim_types::PlayerId(0),
            world_pos: [0.0; 3],
            ground_z: 0.0,
            radius: 0.45,
            velocity: [0.0; 2],
            heading_angle_rad: 0.0,
            aim_angle_rad: 0.0,
            is_attacking: false,
            weapon_visual: WeaponVisualKind::Hitscan,
            attack_target_pos: None,
            anim_state: AnimState::Idle,
            attack_swing: None,
            hp_ratio: 1.0,
            construction_hp_ratio: None,
            raises_itself: false,
            shield_ratio: 1.0,
            shield_hit_flash: 0.0,
            hull_hit_angle_rad: 0.0,
            hull_hit_flash: 0.0,
            build_or_queue_progress: None,
            selected: false,
            concealment: Concealment::None,
            speed_boosted: false,
            stance: sim_types::StanceView::default(),
            status: sim_types::StatusFlags::default(),
            barrier_ratio: 0.0,
            housed: false,
            mode_zone: None,
            cliff_jump: None,
            carried: None,
        }
    }

    #[test]
    fn a_nudge_does_not_make_the_motion_flicker() {
        let (gap, cast) = (9, OwnCast::default());
        let still = record();
        let walking = BubbleRenderInstance {
            velocity: [0.1, 0.0],
            ..record()
        };
        let rested = StillTrack::NEW.observed(&still, cast, Tick(5), gap);
        assert_eq!(
            rested,
            StillTrack::NEW,
            "a unit that never moved holds nothing"
        );
        let mut track = rested.observed(&walking, cast, Tick(10), gap);
        assert_eq!(track.motion, Some((Tick(10), true)));
        track = track.observed(&still, cast, Tick(12), gap);
        assert_eq!(track.motion, Some((Tick(10), true)), "held");
        track = track.observed(&still, cast, Tick(16), gap);
        assert_eq!(track.motion, Some((Tick(16), false)));
    }

    /// A record of a unit whose change of mode of 50 ticks has `remaining_ticks` left.
    fn changing(remaining_ticks: u16) -> BubbleRenderInstance {
        BubbleRenderInstance {
            stance: sim_types::StanceView {
                mode: None,
                transition: Some(sim_types::ModeTransitionView {
                    entering: Some(0),
                    remaining_ticks,
                    nominal_ticks: 50,
                }),
            },
            ..record()
        }
    }

    #[test]
    fn a_change_of_mode_keeps_its_end_and_only_a_finished_one_shows_it() {
        let (gap, cast) = (9, OwnCast::default());
        let mut track = StillTrack::NEW.observed(&changing(50), cast, Tick(100), gap);
        for elapsed in 1..50 {
            track = track.observed(
                &changing(50 - elapsed),
                cast,
                Tick(100 + u32::from(elapsed)),
                gap,
            );
            assert_eq!(
                track.progress,
                Some((Tick(150), 50)),
                "it writes no material"
            );
        }
        let done = track.observed(&record(), cast, Tick(150), gap);
        assert_eq!(done.progress, Some((Tick(150), 50)));
        let gone = done.observed(&record(), cast, Tick(150 + PROGRESS_PULSE_TICKS), gap);
        assert_eq!(gone.progress, None);
        let begun = StillTrack::NEW.observed(&changing(30), cast, Tick(100), gap);
        let broken_off = begun.observed(&record(), cast, Tick(101), gap);
        assert_eq!(broken_off.progress, None);
    }

    #[test]
    fn the_viewers_own_casts_are_read_from_its_view() {
        let view = PlayerView {
            tick: Tick(40),
            ability_preps: vec![sim_types::player_view::AbilityPrepView {
                entity: EntityId(3),
                ability_index: 0,
                remaining_ticks: 10,
                total_ticks: 54,
            }],
            healings: vec![sim_types::player_view::HealingView {
                entity: EntityId(7),
                ability_index: 0,
                target: EntityId(8),
            }],
            casting_others: vec![EntityId(9)],
            ..PlayerView::default()
        };
        assert_eq!(
            OwnCast::of(&view, EntityId(3)).prepares,
            Some((Tick(50), 54))
        );
        let in_a_video = OwnCast::of(&view, EntityId(3)).in_a_video();
        assert!(in_a_video.channels && in_a_video.prepares.is_none());
        assert!(OwnCast::of(&view, EntityId(7)).channels);
        assert_eq!(OwnCast::of(&view, EntityId(8)), OwnCast::default());
        let seen = OwnCast::of(&view, EntityId(9));
        assert!(seen.channels && seen.prepares.is_none(), "another's");
    }

    #[test]
    fn the_signs_tell_the_load_the_hidden_and_the_anchored_apart() {
        let cast = OwnCast::default();
        assert_eq!(still_signs(&record(), None, cast), 0);
        let laden = BubbleRenderInstance {
            carried: Some(ResourceKind::Gas),
            weapon_visual: WeaponVisualKind::MeleeSlash,
            ..record()
        };
        assert_eq!(
            still_signs(&laden, None, cast),
            still_sign::GAS | still_sign::MELEE
        );
        let channels = OwnCast {
            channels: true,
            ..cast
        };
        assert_eq!(still_signs(&record(), None, channels), still_sign::CHANNEL);
        assert_eq!(
            still_signs(&changing(30), None, channels),
            0,
            "a change of mode has its ring"
        );
        let units = sim_fixtures::shipped_catalogs().units;
        for kind in units.archetypes() {
            for (index, mode) in kind.modes.iter().enumerate() {
                let concealment = match (mode.burrowed, mode.is_cloaked) {
                    (true, _) => Concealment::Burrowed,
                    (false, true) => Concealment::Cloaked,
                    (false, false) => Concealment::None,
                };
                let unit = BubbleRenderInstance {
                    stance: sim_types::StanceView {
                        mode: u8::try_from(index).ok(),
                        transition: None,
                    },
                    concealment,
                    ..record()
                };
                let signs = still_signs(&unit, Some(kind), cast);
                // A burrowed unit cannot move either; its mound says so already.
                assert_eq!(
                    signs & still_sign::ANCHORED != 0,
                    mode.is_immobile && !mode.burrowed,
                    "{} {}",
                    kind.slug,
                    mode.mode_name
                );
                assert_eq!(
                    signs & still_sign::HIDDEN != 0,
                    mode.burrowed || mode.is_cloaked
                );
            }
        }
    }

    #[test]
    fn the_videos_take_only_the_channel_and_a_foundation_shows_what_will_stand_there() {
        let stills = shipped();
        let at = StillInstant {
            turreted: false,
            signs: 0,
            presented: Tick(7),
            flash_gap: 9,
        };
        let track = StillTrack::default();
        let uniform = BubbleUniformGpu {
            frame_base: 5,
            hull_hit_flash: 0.5,
            ..BubbleUniformGpu::default()
        };
        let video = stills.restyle(BubbleLook::Video, uniform, None, None, track, at);
        assert_eq!(video, uniform);
        let busy = StillInstant {
            signs: still_sign::CHANNEL | still_sign::GAS | still_sign::HIDDEN,
            ..at
        };
        let attacking = BubbleUniformGpu {
            is_attacking: 1,
            ..uniform
        };
        assert_eq!(
            stills.restyle(BubbleLook::Video, attacking, None, None, track, busy),
            BubbleUniformGpu {
                is_attacking: 1 | still_sign::CHANNEL,
                ..uniform
            },
            "of the signs only the channel"
        );
        for look in BubbleLook::STILL {
            let still = stills.restyle(look, uniform, None, None, track, at);
            assert_eq!(BubbleLook::of_flags(still.feature_flags), look);
            assert_eq!(still.frame_base, 0);
            let raised = BubbleUniformGpu {
                anim_state: AnimState::Constructing as u32,
                ..uniform
            };
            let still = stills.restyle(look, raised, None, None, track, at);
            assert_eq!(still.frame_base, 0);
        }
    }

    #[test]
    fn a_value_out_of_range_and_an_unknown_version_are_refused() {
        let text = std::fs::read_to_string(assets().join(BUBBLE_STILLS_PATH)).expect("shipped");
        let strobing = text.replace("flash_gap_seconds: 0.36", "flash_gap_seconds: 0.1");
        assert!(matches!(
            BubbleStills::parse(&strobing),
            Err(BubbleStillsError::Range { .. })
        ));
        let newer = text.replace("format_version: 1", "format_version: 2");
        assert!(matches!(
            BubbleStills::parse(&newer),
            Err(BubbleStillsError::Version(2))
        ));
    }
}
