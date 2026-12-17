//! Flipbook atlas metadata definitions and RON serialization.
//!
//! This module defines [`FlipbookAtlasMeta`], [`ActionSlice`], and [`FlipbookLayout`],
//! which describe the layout of packed image atlases, frame rates, dimensions, and
//! the sub-slice ranges corresponding to gameplay animation states ([`AnimState`]).
//!
//! A mode atlas (plan `2026-11-09-effect-visualization.md` WP13, Amendment 10) holds the clips
//! of one catalog mode of a unit: its [`AnimState`] slices in `actions`, and the two morphs into
//! and out of the mode ([`Morph`]) in `morphs`. A default atlas has no morphs, and the field is
//! then neither read nor written, so every manifest baked before it keeps its bytes.
//!
//! A **damaged slice** (plan `2026-12-16-damaged-media-state.md`, D-1) is the damaged variant of
//! a state's clip, which the client shows while a bubble's life is below a threshold read from
//! data. It is a condition of a state, not a new action (the simulation publishes no "damaged"
//! action), so it is keyed [`SliceKey::Damaged`]`(state)` and kept in its own map, `damaged`.
//! Like `morphs`, the map is neither read nor written while empty, so every committed manifest
//! keeps its bytes. Only a state a living bubble loops through ([`DAMAGED_STATES`]: `Idle`,
//! `Walk`, `Attack`, `Cast`) has a damaged variant. A damaged slice lives in one of two layouts:
//! - **packed** into the identity's own atlas (plan D-2 (a)): the base state's slice must then
//!   be in the same manifest, since a damaged slice without its base could never be shown;
//! - in a **companion atlas** `<slug>.damaged` (plan Amendment 1, [`damaged_companion_name`]),
//!   whose manifest has no actions and no morphs, only damaged slices, and whose every base
//!   state the identity's manifest holds ([`FlipbookAtlasMeta::validate_companion`]). The client
//!   composes the two into one texture array (plan `2026-12-16-flipbook-media-memory.md`, D-4).
//!
//! A mode atlas (one with morphs) never holds a damaged slice.
//!
//! Every slice of a manifest, whatever its map, is reached through [`FlipbookAtlasMeta::slices`]
//! and [`FlipbookAtlasMeta::slice`], so code that treats slices alike needs no per-map match.
//!
//! In accordance with the Space Scuffle architectural charter, all action mappings use
//! deterministic ordered collections ([`BTreeMap`]) to guarantee reproducible serialization
//! across runs and platform targets. Written files end every line in `\n` on every host.

use crate::error::BakerError;
use ron::ser::PrettyConfig;
use serde::{Deserialize, Serialize};
use sim_types::enums::AnimState;
use std::collections::BTreeMap;
use std::path::Path;

/// Line terminator of every written `*.flipbook.ron` file.
///
/// Invariant: flipbook metadata is committed and digested, so its bytes must not depend on the
/// host that baked it. `ron` defaults `PrettyConfig::new_line` to `\r\n` when built for Windows,
/// which is why this value is always set explicitly.
const MANIFEST_RON_NEWLINE: &str = "\n";

/// Applies the canonical `*.flipbook.ron` layout to `base`, replacing its newline.
///
/// `base` is a parameter so that tests can start from the Windows default on any host.
fn canonical_pretty_config(base: PrettyConfig) -> PrettyConfig {
    base.new_line(MANIFEST_RON_NEWLINE.to_string())
}

/// Layout format of the packed flipbook atlas image file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FlipbookLayout {
    /// Single vertical strip of frames stacked along the Y axis.
    ///
    /// The resulting image has dimensions:
    /// - `width = frame_width`
    /// - `height = frame_height * total_frames`
    VerticalStrip,
    /// Two-dimensional grid sheet with explicit columns and rows.
    Grid {
        /// Number of frame columns along the horizontal axis.
        columns: u32,
        /// Number of frame rows along the vertical axis.
        rows: u32,
    },
}

/// Sliced range of frames corresponding to a specific unit or structure animation state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ActionSlice {
    /// Zero-indexed starting frame index in the packed atlas.
    pub start_frame: u32,
    /// Total number of consecutive frames allocated to this action.
    pub frame_count: u32,
    /// Whether the animation cycle loops continuously while the action persists.
    pub looping: bool,
    /// If non-looping, whether the renderer holds on the final frame (e.g., Die or Constructing finish).
    pub hold_last_frame: bool,
    /// Real play time of one pass through the slice, in milliseconds (plan
    /// `docs/plans/2026-11-04-battle-flipbook-animation.md`, D-6), so a clip plays at the speed
    /// it was filmed at however few of its frames the atlas keeps.
    ///
    /// Written by the video bake from the clip's decoded frame count at the decode rate
    /// ([`crate::ffmpeg_importer::clip_duration_ms`]). `None` for slices with no source clip
    /// length (procedural atlases, a still image, every manifest baked before the field
    /// existed); the renderer then plays `frame_count / fps`. An absent value is neither read
    /// nor written, so older manifests keep their bytes and provenance hashes. Never `Some(0)`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u32>,
}

/// A morph between a unit's default stance and one of its catalog modes (plan
/// `2026-11-09-effect-visualization.md` WP13): the clip played while the simulation channels the
/// mode switch (`sim_types::ModeTransitionView`), stretched over the channel's nominal ticks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Morph {
    /// From the default stance into the mode (siege, burrow).
    Enter,
    /// From the mode back to the default stance (unsiege, unburrow).
    Leave,
}

impl Morph {
    /// Both morphs, in declaration order.
    pub const ALL: [Self; 2] = [Self::Enter, Self::Leave];

    /// File-name stem of the morph (`enter`, `leave`).
    #[must_use]
    pub const fn stem(self) -> &'static str {
        match self {
            Self::Enter => "enter",
            Self::Leave => "leave",
        }
    }
}

/// The states that may have a damaged variant ([`SliceKey::Damaged`]), in declaration order:
/// those a living bubble loops through. A foundation shows its build progress instead of a
/// damaged `Constructing`, and a death plays its own clip instead of a damaged `Die` (plan
/// `2026-12-16-damaged-media-state.md`, D-1).
pub const DAMAGED_STATES: [AnimState; 4] = [
    AnimState::Idle,
    AnimState::Walk,
    AnimState::Attack,
    AnimState::Cast,
];

/// Suffix of a damaged companion atlas's name ([`damaged_companion_name`]).
pub const DAMAGED_COMPANION_SUFFIX: &str = ".damaged";

/// The name of the damaged companion atlas of the identity `slug`: `<slug>.damaged` (plan
/// `2026-12-16-damaged-media-state.md`, Amendment 1). A slug holds no dot, so the name can meet
/// neither a slug nor a mode atlas `<slug>-<mode>`.
#[must_use]
pub fn damaged_companion_name(slug: &str) -> String {
    format!("{slug}{DAMAGED_COMPANION_SUFFIX}")
}

/// What one slice of an atlas shows: an animation state, the damaged variant of one, or a morph
/// of a mode atlas.
///
/// Ordered with every action before every damaged variant before every morph, so a bake that
/// packs its clips in key order lays an atlas out as its actions, then its damaged slices, then
/// its morphs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SliceKey {
    /// An animation state the simulation publishes (or the client displays).
    Action(AnimState),
    /// The damaged variant of a state's clip (plan `2026-12-16-damaged-media-state.md`, D-1),
    /// shown instead of the state's clip while the bubble's life is below the threshold.
    Damaged(AnimState),
    /// A morph into or out of the atlas's mode.
    Morph(Morph),
}

impl SliceKey {
    /// Every slice key, in key order: the six actions, the six damaged variants, the two morphs.
    ///
    /// The damaged variants of `Constructing` and `Die` are listed because they are keys (a
    /// stem parses to them); [`FlipbookAtlasMeta::validate`] refuses them in a manifest.
    pub const ALL: [Self; 14] = [
        Self::Action(AnimState::Constructing),
        Self::Action(AnimState::Idle),
        Self::Action(AnimState::Walk),
        Self::Action(AnimState::Attack),
        Self::Action(AnimState::Cast),
        Self::Action(AnimState::Die),
        Self::Damaged(AnimState::Constructing),
        Self::Damaged(AnimState::Idle),
        Self::Damaged(AnimState::Walk),
        Self::Damaged(AnimState::Attack),
        Self::Damaged(AnimState::Cast),
        Self::Damaged(AnimState::Die),
        Self::Morph(Morph::Enter),
        Self::Morph(Morph::Leave),
    ];

    /// File-name stem of the slice: the state's (`idle`, `attack`, ...), the damaged variant's
    /// (`damaged` for `Idle`, the media repository's `<slug>_damaged.mp4`; `damaged_<state>`
    /// for every other state), or the morph's (`enter`, `leave`).
    #[must_use]
    pub fn stem(self) -> &'static str {
        match self {
            Self::Action(state) => crate::veo_plan::state_slug(state),
            Self::Damaged(state) => damaged_stem(state),
            Self::Morph(morph) => morph.stem(),
        }
    }

    /// The state whose per-state data (loop treatment, seam repair) the slice uses: an action's
    /// own state, or the base state of a damaged variant. `None` for a morph.
    #[must_use]
    pub const fn base_state(self) -> Option<AnimState> {
        match self {
            Self::Action(state) | Self::Damaged(state) => Some(state),
            Self::Morph(_) => None,
        }
    }

    /// Parses a stem written by [`Self::stem`]. Matching is exact: no shortening is accepted,
    /// so `damaged` never stands for a longer `damaged_<state>`.
    ///
    /// # Errors
    /// [`UnknownSlice`] for any other text.
    pub fn parse(text: &str) -> Result<Self, UnknownSlice> {
        Self::ALL
            .into_iter()
            .find(|slot| slot.stem() == text)
            .ok_or_else(|| UnknownSlice {
                name: text.to_string(),
            })
    }

    /// How audit reasons name the slice: an action's state as `Idle`, a damaged variant as
    /// `Damaged Idle`, a morph as `Enter`.
    #[must_use]
    pub fn label(self) -> String {
        match self {
            Self::Action(state) => format!("{state:?}"),
            Self::Damaged(state) => format!("Damaged {state:?}"),
            Self::Morph(morph) => format!("{morph:?}"),
        }
    }
}

/// The stem of the damaged variant of `state` ([`SliceKey::stem`]).
const fn damaged_stem(state: AnimState) -> &'static str {
    match state {
        AnimState::Idle => "damaged",
        AnimState::Walk => "damaged_walk",
        AnimState::Attack => "damaged_attack",
        AnimState::Constructing => "damaged_constructing",
        AnimState::Cast => "damaged_cast",
        AnimState::Die => "damaged_die",
    }
}

impl std::fmt::Display for SliceKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.stem())
    }
}

/// A text that names no slice.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error(
    "unknown slice '{name}'; valid: idle, walk, attack, constructing, cast, die, damaged, \
     damaged_walk, damaged_attack, damaged_constructing, damaged_cast, damaged_die, enter, leave"
)]
pub struct UnknownSlice {
    /// The text given.
    pub name: String,
}

/// Serializes a [`SliceKey`] as its stem (`idle`, `enter`, ...), as the ledger writes it.
pub mod slice_name {
    use super::SliceKey;
    use serde::{Deserialize, Deserializer, Serializer};

    /// Writes the slice's stem.
    ///
    /// # Errors
    /// Only the serializer's own errors.
    pub fn serialize<S: Serializer>(slice: &SliceKey, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(slice.stem())
    }

    /// Reads a slice's stem.
    ///
    /// # Errors
    /// A string that names no slice.
    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<SliceKey, D::Error> {
        let text = String::deserialize(deserializer)?;
        SliceKey::parse(&text).map_err(serde::de::Error::custom)
    }
}

/// Serializes a [`SliceKey`] as its [`SliceKey::label`] (`Idle`, `Damaged Idle`, `Enter`), as
/// audit reasons write a slice: a state is written as its `Debug` name, as it was before damaged
/// slices existed.
pub mod slice_label {
    use super::SliceKey;
    use serde::Serializer;

    /// Writes the slice's label.
    ///
    /// # Errors
    /// Only the serializer's own errors.
    pub fn serialize<S: Serializer>(slice: &SliceKey, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&slice.label())
    }

    /// Writes two slices as a sequence of their labels.
    ///
    /// # Errors
    /// Only the serializer's own errors.
    pub fn serialize_pair<S: Serializer>(
        slices: &[SliceKey; 2],
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(slices.iter().map(|slice| slice.label()))
    }
}

/// Authoritative flipbook atlas metadata matching `<atlas_name>.flipbook.ron`.
///
/// Contains all geometric and timing parameters necessary for the client rendering
/// layer to sample individual animation frames from GPU textures or Texture2DArrays.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FlipbookAtlasMeta {
    /// Identifier name of the atlas (e.g. `"marine"`, `"concept_video"`).
    pub name: String,
    /// Width of a single animation frame in pixels.
    pub frame_width: u32,
    /// Height of a single animation frame in pixels.
    pub frame_height: u32,
    /// Playback framerate in frames per second (FPS).
    pub fps: u32,
    /// Total number of frames packed in the atlas image.
    pub total_frames: u32,
    /// Geometric packing layout of frames.
    pub layout: FlipbookLayout,
    /// Deterministic mapping of animation states to frame slices.
    #[serde(deserialize_with = "deserialize_unique_actions")]
    pub actions: BTreeMap<AnimState, ActionSlice>,
    /// The damaged variants of states, keyed by their base state (see the module docs). Empty,
    /// and then neither read nor written, for every atlas without one.
    #[serde(
        default,
        deserialize_with = "deserialize_unique_actions",
        skip_serializing_if = "BTreeMap::is_empty"
    )]
    pub damaged: BTreeMap<AnimState, ActionSlice>,
    /// The morphs of a mode atlas, played once over the mode switch's channel and held on their
    /// last frame (see the module docs). Empty, and then neither read nor written, for a
    /// default atlas.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub morphs: BTreeMap<Morph, ActionSlice>,
    /// What the atlas's alpha channel means (plan `2026-12-09-grey-backdrop-ml-matting.md`,
    /// D-7). `Opaque`, the default, is neither read nor written, so every manifest written
    /// before matted atlases keeps its exact bytes.
    #[serde(default, skip_serializing_if = "AtlasAlpha::is_opaque")]
    pub alpha: AtlasAlpha,
}

/// What an atlas's alpha channel holds (plan `2026-12-09-grey-backdrop-ml-matting.md`, D-7).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum AtlasAlpha {
    /// Every pixel is opaque; the client draws the frames as they are.
    #[default]
    Opaque,
    /// Straight (unpremultiplied) 8-bit alpha with sRGB colour, the colour padded under alpha 0
    /// (landing plan D-7); the client premultiplies after decoding. Written by a plated or
    /// keyed bake.
    Straight,
}

impl AtlasAlpha {
    /// Whether this is [`AtlasAlpha::Opaque`] (serde's skip test).
    #[must_use]
    pub fn is_opaque(&self) -> bool {
        matches!(self, Self::Opaque)
    }
}

fn deserialize_unique_actions<'de, D>(
    deserializer: D,
) -> Result<BTreeMap<AnimState, ActionSlice>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    struct UniqueActions;
    impl<'de> serde::de::Visitor<'de> for UniqueActions {
        type Value = BTreeMap<AnimState, ActionSlice>;

        fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            formatter.write_str("a map of states to slices with each state declared exactly once")
        }

        fn visit_map<M: serde::de::MapAccess<'de>>(
            self,
            mut map: M,
        ) -> Result<Self::Value, M::Error> {
            let mut actions = BTreeMap::new();
            while let Some((action, slice)) = map.next_entry::<AnimState, ActionSlice>()? {
                match actions.entry(action) {
                    std::collections::btree_map::Entry::Vacant(entry) => {
                        entry.insert(slice);
                    }
                    std::collections::btree_map::Entry::Occupied(_) => {
                        return Err(serde::de::Error::custom(format!(
                            "duplicate slice for the state {action:?}"
                        )));
                    }
                }
            }
            Ok(actions)
        }
    }
    deserializer.deserialize_map(UniqueActions)
}

impl FlipbookAtlasMeta {
    /// Validates all structural invariants of the atlas metadata.
    ///
    /// # Invariants Checked:
    /// 1. Frame dimensions must be strictly positive (`> 0`).
    /// 2. Playback framerate must be strictly positive (`> 0`).
    /// 3. Total frame count must be strictly positive (`> 0`).
    /// 4. Every action slice must contain at least 1 frame (`frame_count > 0`).
    /// 5. Every action slice's range (`start_frame + frame_count`) must not exceed `total_frames`.
    /// 6. An action slice's `duration_ms`, when present, must be strictly positive.
    /// 7. If layout is `Grid`, `columns * rows` must be `>= total_frames`.
    ///
    /// Rules 4 to 6 hold for every slice (actions, damaged variants, morphs), and the damaged
    /// slices obey the rules of the module docs (only [`DAMAGED_STATES`], none in a mode atlas,
    /// the base state present in a packed atlas).
    ///
    /// # Errors
    /// Returns [`BakerError::ValidationFailed`] if any invariant is violated.
    pub fn validate(&self) -> Result<(), BakerError> {
        if self.frame_width == 0 || self.frame_height == 0 {
            return Err(BakerError::ValidationFailed {
                name: self.name.clone(),
                reason: "Frame dimensions must be strictly greater than zero".into(),
            });
        }
        if self.fps == 0 {
            return Err(BakerError::ValidationFailed {
                name: self.name.clone(),
                reason: "Framerate (FPS) must be strictly greater than zero".into(),
            });
        }
        if self.total_frames == 0 {
            return Err(BakerError::ValidationFailed {
                name: self.name.clone(),
                reason: "Total frames must be strictly greater than zero".into(),
            });
        }
        if let FlipbookLayout::Grid { columns, rows } = self.layout {
            if columns == 0 || rows == 0 {
                return Err(BakerError::ValidationFailed {
                    name: self.name.clone(),
                    reason: "Grid layout columns and rows must both be greater than zero".into(),
                });
            }
            if columns.saturating_mul(rows) < self.total_frames {
                return Err(BakerError::ValidationFailed {
                    name: self.name.clone(),
                    reason: format!(
                        "Grid capacity ({}x{} = {}) is smaller than total frames ({})",
                        columns,
                        rows,
                        columns.saturating_mul(rows),
                        self.total_frames
                    ),
                });
            }
        }
        for (state, slice) in self.slices() {
            if slice.frame_count == 0 {
                return Err(BakerError::ValidationFailed {
                    name: self.name.clone(),
                    reason: format!("Slice '{state}' has a frame count of 0"),
                });
            }
            if slice.duration_ms == Some(0) {
                return Err(BakerError::ValidationFailed {
                    name: self.name.clone(),
                    reason: format!(
                        "Slice '{state}' has a duration of 0 ms; an unknown duration is omitted"
                    ),
                });
            }
            let end_frame = slice.start_frame.saturating_add(slice.frame_count);
            if end_frame > self.total_frames {
                return Err(BakerError::ValidationFailed {
                    name: self.name.clone(),
                    reason: format!(
                        "Slice '{state}' range ({}..{}) exceeds total frames {}",
                        slice.start_frame, end_frame, self.total_frames
                    ),
                });
            }
        }
        self.validate_damaged()
    }

    /// The damaged-slice rules of [`Self::validate`] (plan `2026-12-16-damaged-media-state.md`,
    /// D-1 and Amendment 1): every damaged state is one of [`DAMAGED_STATES`]; a mode atlas
    /// (one with morphs) holds no damaged slice; and an atlas with actions (the packed layout)
    /// holds the base state of each damaged slice. An atlas without actions is a companion,
    /// whose base states are in its identity's manifest ([`Self::validate_companion`]).
    fn validate_damaged(&self) -> Result<(), BakerError> {
        let refuse = |reason: String| {
            Err(BakerError::ValidationFailed {
                name: self.name.clone(),
                reason,
            })
        };
        if let Some(state) = self
            .damaged
            .keys()
            .find(|state| !DAMAGED_STATES.contains(state))
        {
            return refuse(format!(
                "Slice '{}' is refused: {state:?} has no damaged variant (only Idle, Walk, \
                 Attack and Cast do)",
                SliceKey::Damaged(*state)
            ));
        }
        if !self.damaged.is_empty() && !self.morphs.is_empty() {
            return refuse("A mode atlas cannot hold a damaged slice".into());
        }
        if self.actions.is_empty() {
            return Ok(());
        }
        match self
            .damaged
            .keys()
            .find(|state| !self.actions.contains_key(state))
        {
            Some(state) => refuse(format!(
                "Slice '{}' has no base slice '{}' in the atlas",
                SliceKey::Damaged(*state),
                SliceKey::Action(*state)
            )),
            None => Ok(()),
        }
    }

    /// Validates this manifest as the damaged companion atlas of `identity` (plan
    /// `2026-12-16-damaged-media-state.md`, Amendment 1 A1.2): it passes [`Self::validate`]; its
    /// name is [`damaged_companion_name`] of the identity's; it has no actions and no morphs and
    /// at least one damaged slice; its frame size equals the identity's; and the identity, a
    /// default atlas (no morphs), holds the base state of each damaged slice.
    ///
    /// The bake of a companion and the client's composition both call it.
    ///
    /// # Errors
    /// [`BakerError::ValidationFailed`] (naming this companion) for the first rule broken.
    pub fn validate_companion(&self, identity: &Self) -> Result<(), BakerError> {
        self.validate()?;
        let refuse = |reason: String| {
            Err(BakerError::ValidationFailed {
                name: self.name.clone(),
                reason,
            })
        };
        let expected = damaged_companion_name(&identity.name);
        if self.name != expected {
            return refuse(format!(
                "A damaged companion of '{}' must be named '{expected}'",
                identity.name
            ));
        }
        if !self.actions.is_empty() || !self.morphs.is_empty() {
            return refuse("A damaged companion holds damaged slices only".into());
        }
        if self.damaged.is_empty() {
            return refuse("A damaged companion holds at least one damaged slice".into());
        }
        if (self.frame_width, self.frame_height) != (identity.frame_width, identity.frame_height) {
            return refuse(format!(
                "Frame size {}x{} differs from the identity's {}x{}",
                self.frame_width, self.frame_height, identity.frame_width, identity.frame_height
            ));
        }
        if !identity.morphs.is_empty() {
            return refuse(format!(
                "'{}' is a mode atlas, which has no damaged companion",
                identity.name
            ));
        }
        match self
            .damaged
            .keys()
            .find(|state| !identity.actions.contains_key(state))
        {
            Some(state) => refuse(format!(
                "Slice '{}' has no base slice '{}' in '{}'",
                SliceKey::Damaged(*state),
                SliceKey::Action(*state),
                identity.name
            )),
            None => Ok(()),
        }
    }

    /// The manifest of this identity's atlas composed with its damaged companion `companion`
    /// into one texture array (plan `2026-12-16-flipbook-media-memory.md` D-4): this manifest
    /// with the companion's frames appended (`total_frames` is the sum) and each companion slice
    /// shifted by this atlas's `total_frames` into the `damaged` map. The result is the packed
    /// form of the damaged-media plan's D-2 (a), so the client reads it as it reads a packed
    /// atlas.
    ///
    /// # Errors
    /// [`BakerError::ValidationFailed`] when `companion` fails [`Self::validate_companion`]
    /// against this manifest, when this atlas already packs damaged slices (a damaged variant
    /// would be shown twice), when the two differ in alpha meaning or frame rate (one array is
    /// sampled and played as one atlas), or when the sum overflows; the composed manifest is
    /// validated too.
    pub fn composed_with_companion(&self, companion: &Self) -> Result<Self, BakerError> {
        companion.validate_companion(self)?;
        let refuse = |reason: &str| {
            Err(BakerError::ValidationFailed {
                name: companion.name.clone(),
                reason: reason.into(),
            })
        };
        if !self.damaged.is_empty() {
            return refuse("its identity already packs damaged slices");
        }
        if self.alpha != companion.alpha {
            return refuse("its alpha meaning differs from its identity's");
        }
        if self.fps != companion.fps {
            return refuse("its frame rate differs from its identity's");
        }
        let Some(total_frames) = self.total_frames.checked_add(companion.total_frames) else {
            return refuse("the composed frame count overflows");
        };
        let mut damaged = BTreeMap::new();
        for (state, slice) in &companion.damaged {
            let Some(start_frame) = slice.start_frame.checked_add(self.total_frames) else {
                return refuse("a shifted slice overflows");
            };
            damaged.insert(
                *state,
                ActionSlice {
                    start_frame,
                    ..*slice
                },
            );
        }
        let composed = Self {
            total_frames,
            damaged,
            ..self.clone()
        };
        composed.validate()?;
        Ok(composed)
    }

    /// Every slice of the atlas with its key, in key order: the actions, then the damaged
    /// variants, then the morphs ([`SliceKey`]'s order).
    pub fn slices(&self) -> impl Iterator<Item = (SliceKey, &ActionSlice)> {
        let actions = self
            .actions
            .iter()
            .map(|(state, slice)| (SliceKey::Action(*state), slice));
        let damaged = self
            .damaged
            .iter()
            .map(|(state, slice)| (SliceKey::Damaged(*state), slice));
        let morphs = self
            .morphs
            .iter()
            .map(|(morph, slice)| (SliceKey::Morph(*morph), slice));
        actions.chain(damaged).chain(morphs)
    }

    /// The slice `key` of the atlas, if it has one.
    #[must_use]
    pub fn slice(&self, key: SliceKey) -> Option<&ActionSlice> {
        match key {
            SliceKey::Action(state) => self.actions.get(&state),
            SliceKey::Damaged(state) => self.damaged.get(&state),
            SliceKey::Morph(morph) => self.morphs.get(&morph),
        }
    }

    /// Stores `slice` as the slice `key` of the atlas, returning the slice it replaces, if any.
    pub fn insert_slice(&mut self, key: SliceKey, slice: ActionSlice) -> Option<ActionSlice> {
        match key {
            SliceKey::Action(state) => self.actions.insert(state, slice),
            SliceKey::Damaged(state) => self.damaged.insert(state, slice),
            SliceKey::Morph(morph) => self.morphs.insert(morph, slice),
        }
    }

    /// Serializes this metadata struct into formatted RON format and writes it to disk.
    ///
    /// # Errors
    /// Returns [`BakerError::ValidationFailed`] if metadata fails validation,
    /// [`BakerError::RonError`] on serialization failure, or [`BakerError::Io`] on write error.
    pub fn save_to_ron(&self, path: &Path) -> Result<(), BakerError> {
        self.validate()?;
        let ron_string =
            ron::ser::to_string_pretty(self, canonical_pretty_config(PrettyConfig::default()))?;
        std::fs::write(path, ron_string).map_err(|source| BakerError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        Ok(())
    }

    /// Loads and validates metadata from a `.ron` file on disk.
    ///
    /// # Errors
    /// Returns [`BakerError::Io`] on read failure, [`BakerError::RonError`] on parsing error,
    /// or [`BakerError::ValidationFailed`] if deserialized metadata violates invariants.
    pub fn load_from_ron(path: &Path) -> Result<Self, BakerError> {
        let content = std::fs::read_to_string(path).map_err(|source| BakerError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        let meta: Self = ron::from_str(&content)?;
        meta.validate()?;
        Ok(meta)
    }
}

#[cfg(test)]
mod tests {
    use super::{
        canonical_pretty_config, FlipbookAtlasMeta, FlipbookLayout, Morph, SliceKey,
        DAMAGED_STATES, MANIFEST_RON_NEWLINE,
    };
    use ron::ser::PrettyConfig;
    use sim_types::enums::AnimState;
    use std::collections::BTreeMap;

    /// The config `PrettyConfig::default()` returns on Windows, reproduced on any host.
    ///
    /// On Linux the `ron` default is already `\n`, so only this base can show the override working.
    fn windows_default() -> PrettyConfig {
        PrettyConfig::default().new_line("\r\n".to_string())
    }

    fn sample() -> FlipbookAtlasMeta {
        FlipbookAtlasMeta {
            name: "newline_probe".into(),
            frame_width: 64,
            frame_height: 64,
            fps: 15,
            total_frames: 4,
            layout: FlipbookLayout::VerticalStrip,
            actions: BTreeMap::new(),
            damaged: BTreeMap::new(),
            morphs: BTreeMap::new(),
            alpha: super::AtlasAlpha::Opaque,
        }
    }

    #[test]
    fn canonical_config_replaces_a_windows_default_newline() {
        assert_eq!(MANIFEST_RON_NEWLINE, "\n");
        assert_eq!(
            canonical_pretty_config(windows_default()).new_line,
            MANIFEST_RON_NEWLINE
        );
    }

    #[test]
    fn encoding_from_a_windows_default_writes_no_carriage_return() -> Result<(), ron::Error> {
        let encoded =
            ron::ser::to_string_pretty(&sample(), canonical_pretty_config(windows_default()))?;
        assert!(encoded.contains('\n'));
        assert!(!encoded.contains('\r'));
        Ok(())
    }

    #[test]
    fn save_to_ron_writes_no_carriage_return() -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        let path = directory.path().join("probe.flipbook.ron");
        sample().save_to_ron(&path)?;
        let bytes = std::fs::read(&path)?;
        assert!(bytes.contains(&b'\n'));
        assert!(!bytes.contains(&b'\r'));
        Ok(())
    }

    #[test]
    fn every_slice_key_stem_parses_back_and_stems_are_unique() {
        for slot in SliceKey::ALL {
            assert_eq!(SliceKey::parse(slot.stem()), Ok(slot), "{slot:?}");
            assert_eq!(slot.to_string(), slot.stem());
        }
        let stems: std::collections::BTreeSet<&str> =
            SliceKey::ALL.iter().map(|slot| slot.stem()).collect();
        assert_eq!(stems.len(), SliceKey::ALL.len());
        assert_eq!(SliceKey::Damaged(AnimState::Idle).stem(), "damaged");
        for state in AnimState::ALL {
            assert!(SliceKey::ALL.contains(&SliceKey::Action(state)));
            assert!(SliceKey::ALL.contains(&SliceKey::Damaged(state)));
            if state != AnimState::Idle {
                assert_eq!(
                    SliceKey::Damaged(state).stem(),
                    format!("damaged_{}", SliceKey::Action(state).stem())
                );
            }
        }
    }

    #[test]
    fn damaged_is_matched_exactly_never_as_a_shortening() {
        assert_eq!(
            SliceKey::parse("damaged"),
            Ok(SliceKey::Damaged(AnimState::Idle))
        );
        for text in [
            "damage",
            "dam",
            "damaged_",
            "damaged_idle",
            "damaged_wal",
            "Damaged",
            "damaged walk",
        ] {
            let parsed = SliceKey::parse(text);
            assert!(parsed.is_err(), "{text} parsed as {parsed:?}");
            if let Err(error) = parsed {
                assert_eq!(error.name, text);
                assert!(error.to_string().contains("damaged_walk"), "{error}");
            }
        }
    }

    #[test]
    fn keys_order_actions_then_damaged_variants_then_morphs() {
        let mut sorted = SliceKey::ALL;
        sorted.sort();
        assert_eq!(sorted, SliceKey::ALL, "ALL is in key order");
        assert!(SliceKey::Action(AnimState::Die) < SliceKey::Damaged(AnimState::Constructing));
        assert!(SliceKey::Damaged(AnimState::Die) < SliceKey::Morph(Morph::Enter));
    }

    #[test]
    fn a_damaged_variant_takes_its_base_state_and_is_labelled_damaged() {
        assert_eq!(
            SliceKey::Damaged(AnimState::Walk).base_state(),
            Some(AnimState::Walk)
        );
        assert_eq!(
            SliceKey::Action(AnimState::Walk).base_state(),
            Some(AnimState::Walk)
        );
        assert_eq!(SliceKey::Morph(Morph::Leave).base_state(), None);
        assert_eq!(SliceKey::Action(AnimState::Idle).label(), "Idle");
        assert_eq!(SliceKey::Damaged(AnimState::Idle).label(), "Damaged Idle");
        assert_eq!(SliceKey::Morph(Morph::Enter).label(), "Enter");
        assert_eq!(
            DAMAGED_STATES,
            [
                AnimState::Idle,
                AnimState::Walk,
                AnimState::Attack,
                AnimState::Cast
            ]
        );
    }
}
