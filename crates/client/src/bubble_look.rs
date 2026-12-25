//! Which look the bubbles wear: their videos, or one of three looks with a still picture.
//!
//! # Responsibility
//! - [`BubbleLook`] is the player's choice, a resource: the video look (the default), or a still
//!   picture in clear glass, in tinted half-transparent glass or on a solid token. The match menu
//!   and `--bubble-look` write it; nothing else does.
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
use sim_types::{AnimState, AttackSwing, Tick};

use crate::bubble_optics::{GlassShadowOptics, OpticsError};
use crate::bubble_shader::{BubbleUniformGpu, FLAG_LOOK_MASK, FLAG_LOOK_SHIFT};
use crate::flipbook_clock::CLOCK_UNITS_PER_TICK;
use crate::ResolvedAssetsRoot;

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
    #[default]
    Video,
    /// A still picture in clear glass.
    Clear,
    /// A still picture in half-transparent glass of the owner's colour.
    Tinted,
    /// A still picture on a solid token.
    Solid,
}

impl BubbleLook {
    /// Every look, in the order the match menu lists them.
    pub const ALL: [Self; 4] = [Self::Video, Self::Clear, Self::Tinted, Self::Solid];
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
        }
    }

    /// The look's bits in `BubbleUniformGpu::feature_flags`: 0 for the videos, else one more than
    /// its index in [`STILL_LOOKS_BUFFER`].
    #[must_use]
    pub const fn flag_bits(self) -> u32 {
        (self as u32) << FLAG_LOOK_SHIFT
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
#[error("unknown bubble look '{0}': expected video, clear, tinted or solid")]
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
    /// Strength of the blink of a struck picture.
    pub hit: f32,
    /// Length of that blink, in seconds of game time.
    pub hit_seconds: f32,
    /// Strength of the selection's light line inside the owner's.
    pub selection: f32,
    /// Strength of the low-health look.
    pub danger: f32,
    /// Health ratio below which the low-health look sets in.
    pub danger_below: f32,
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
        /// Shot length, hit length, kick in radii, hit strength.
        pub times: Vec4,
        /// Selection strength, danger strength, the health ratio it sets in below, bevel.
        pub signs: Vec4,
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
    pub fn gpu(&self) -> StillLookGpu {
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
                signals.hit,
            ),
            signs: Vec4::new(
                signals.selection,
                signals.danger,
                signals.danger_below,
                edge.bevel,
            ),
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
            ("signals.hit", signals.hit, 0.0, 2.0),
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
}

impl StillTrack {
    /// The track after a record with the decaying hit flashes `hull` and `shield` (0 to 1) is
    /// presented at `presented`: a published hit begins a new blink unless the last one began less
    /// than `gap` ticks before it.
    #[must_use]
    pub fn observed(self, (hull, shield): (f32, f32), presented: Tick, gap: u32) -> Self {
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
            }
        } else {
            self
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
            BubbleLook::Solid => Some(&self.looks.solid),
        }
    }

    /// The three looks as [`STILL_LOOKS_BUFFER`] holds them.
    #[must_use]
    pub fn gpu(&self) -> [StillLookGpu; 3] {
        [
            self.looks.clear.gpu(),
            self.looks.tinted.gpu(),
            self.looks.solid.gpu(),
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
    /// of the atlas `meta`, the flashes of its swing and the blink in `track`. A foundation keeps
    /// the frame of its progress. The video look gets the uniform back as it is.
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
            return uniform;
        }
        let still = meta
            .and_then(|meta| self.stills.get(&meta.name))
            .unwrap_or(&self.default_still);
        let frame_base = if uniform.anim_state == AnimState::Constructing as u32 {
            uniform.frame_base
        } else {
            still.layer(meta)
        };
        let aim_angle_rad = match (swing, at.turreted) {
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
        BubbleUniformGpu {
            feature_flags: uniform.feature_flags & !FLAG_LOOK_MASK | look.flag_bits(),
            frame_base,
            anim_origin,
            anim_period,
            anim_mode,
            frame_count,
            anim_offset: still.view.packed(),
            aim_angle_rad,
            // The blink's clock replaces the decaying flashes, which would modify the material on
            // every tick of their decay.
            shield_hit_flash: 0.0,
            hull_hit_flash: 0.0,
            hull_hit_angle_rad: 0.0,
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
        assert_eq!(quiet.observed((0.0, 0.0), Tick(50), gap), quiet);
        // First seen two ticks late: the flash has decayed by two eighths.
        let struck = quiet.observed((0.75, 0.0), Tick(52), gap);
        assert_eq!(struck.blink, Some((Tick(50), false)));
        assert_eq!(struck.observed((0.5, 0.0), Tick(54), gap), struck);
        assert_eq!(struck.observed((0.0, 1.0), Tick(58), gap), struck);
        let again = struck.observed((0.0, 1.0), Tick(59), gap);
        assert_eq!(again.blink, Some((Tick(59), true)));
    }

    #[test]
    fn the_videos_keep_their_uniform_and_a_foundation_its_progress() {
        let stills = shipped();
        let at = StillInstant {
            turreted: false,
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
        for look in BubbleLook::STILL {
            let still = stills.restyle(look, uniform, None, None, track, at);
            assert_eq!(BubbleLook::of_flags(still.feature_flags), look);
            assert_eq!(still.frame_base, 0);
            let raised = BubbleUniformGpu {
                anim_state: AnimState::Constructing as u32,
                ..uniform
            };
            let still = stills.restyle(look, raised, None, None, track, at);
            assert_eq!(still.frame_base, 5);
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
