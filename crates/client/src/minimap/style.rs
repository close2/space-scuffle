//! The minimap's presentation data, `assets/catalog/minimap.ron` (plan `2026-12-01-minimap` D-9).
//!
//! # Responsibility
//! Reads and validates the file at run time from the runtime assets root, by the same pattern as
//! the player palette (`player_presentation`): one typed error naming the file and, for a bad
//! value, the field. The file holds presentation only (sizes, colours, levels); it names no unit,
//! structure or faction, and the simulation never reads it.
//!
//! # Units
//! - Colours are authored as sRGB channels in `[0, 1]` and kept both as authored and as linear
//!   RGBA, the form the shader blends in.
//! - `side_points` is in egui points; pixel sizes (`min_dot_px`, `border_px`) are physical pixels
//!   of the minimap image.
//!
//! # Invariants
//! - A loaded [`MinimapStyle`] passed every check of [`MinimapStyle::from_file`]: every colour is
//!   finite and in range, `level_brightness` has one entry per cliff level, sizes are positive.
//! - Nothing is substituted for a bad value: loading fails and says which field is wrong.

use std::path::{Path, PathBuf};

use bevy::prelude::*;
use serde::Deserialize;

use crate::battle_pipeline::fog_field::FogLevels;
use sim_map::CliffLevel;

/// Path of the file beneath the runtime assets root.
pub const MINIMAP_STYLE_PATH: &str = "catalog/minimap.ron";

/// The only `format_version` this loader reads: 2, without creep's tint, which moved to each
/// look of `creep_look.ron` (plan `2026-12-16-per-faction-creep` D-1). A file still holding
/// format 1's `creep_color` or `creep_mix` is refused as unknown fields.
pub const MINIMAP_STYLE_FORMAT: u32 = 2;

/// Number of cliff levels, `0..=CliffLevel::MAX`: the length `level_brightness` must have.
pub const CLIFF_LEVELS: usize = CliffLevel::MAX.0 as usize + 1;

/// Why the minimap's style could not be loaded.
#[derive(Debug, thiserror::Error)]
pub enum MinimapStyleError {
    /// The file could not be read.
    #[error("cannot read minimap style {path}: {source}")]
    Io {
        /// The path that was tried.
        path: PathBuf,
        /// The I/O failure.
        #[source]
        source: std::io::Error,
    },
    /// The file is not valid RON for the schema.
    #[error("invalid minimap style {path}: {source}")]
    Parse {
        /// The path that was read.
        path: PathBuf,
        /// The parse failure, with its position.
        #[source]
        source: Box<ron::error::SpannedError>,
    },
    /// A field parsed but holds a value the minimap cannot use.
    #[error("invalid minimap style {path}: field `{field}` {reason}")]
    Value {
        /// The path that was read.
        path: PathBuf,
        /// The field at fault, as written in the file.
        field: &'static str,
        /// What is wrong with it.
        reason: &'static str,
    },
}

/// One authored colour: sRGB channels in `[0, 1]`.
type SrgbTriple = (f32, f32, f32);

/// The file as authored.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct StyleFile {
    format_version: u32,
    side_points: f32,
    background: SrgbTriple,
    level_brightness: Vec<f32>,
    unpathable_color: SrgbTriple,
    edge_mix: f32,
    fog_darkening: FogFile,
    min_dot_px: f32,
    border_px: f32,
    border_color: SrgbTriple,
    resource_color: SrgbTriple,
    watchtower_color: SrgbTriple,
    watchtower_half: f32,
    frustum_color: SrgbTriple,
    frustum_px: f32,
    frustum_max_distance: f32,
    team_colors: TeamFile,
    attacked_color: SrgbTriple,
    flash_ticks: u32,
    snapshot_alpha: f32,
    remembered_alpha: f32,
    rally_color: SrgbTriple,
    rally_px: f32,
    order_path_colors: OrderPathFile,
    order_path_px: f32,
    alerts: AlertsFile,
}

/// The authored colours of order paths, one per [`OrderPathKind`](sim_types::OrderPathKind).
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
struct OrderPathFile {
    #[serde(rename = "move")]
    move_: SrgbTriple,
    attack: SrgbTriple,
    other: SrgbTriple,
}

/// `alerts` as authored (`core` `AlertData:3–35`).
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct AlertsFile {
    attack: AttackFile,
    ping: PingFile,
    completion: CompletionFile,
    revealed: RevealedFile,
    ring_radius_px: (f32, f32),
    ring_px: f32,
    text_town: String,
    text_unit: String,
    text_completion: String,
}

/// `alerts.completion` as authored (plan `2026-12-09-nydus-network` D-11, Amendment 1; 5.0.14
/// `NydusDetect`, which sets no life of its own and so takes the root default, `core`
/// `AlertData:3–22`).
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
struct CompletionFile {
    life_ticks: u32,
}

/// `alerts.revealed` as authored.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
struct RevealedFile {
    ring_ticks: u32,
    repeat_ticks: u32,
    rings: usize,
    group_radius: f32,
    min_px: f32,
    color: SrgbTriple,
}

/// `alerts.attack` as authored (`core` `AlertData:22–35`, the `Attack` alert).
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
struct AttackFile {
    ping_ticks: u32,
    life_ticks: u32,
    overlap_ticks: u32,
    overlap_global: u32,
    overlap_local: u32,
    overlap_radius: f32,
    color: SrgbTriple,
}

/// `alerts.ping` as authored (`core` `AlertData:3–21`, the default alert).
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
struct PingFile {
    ping_ticks: u32,
    color: SrgbTriple,
}

/// The attack alert's timing and overlap rule (plan D-13), in presented ticks and world units.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AttackAlertStyle {
    /// How long its ping plays (`PingTime`).
    pub ping_ticks: u32,
    /// How long it stays in the alert list (`Life`).
    pub life_ticks: u32,
    /// The window of the overlap rule (`OverlapDuration`).
    pub overlap_ticks: u32,
    /// Alerts in the window anywhere that hold a new one back (`OverlapGlobalCount`).
    pub overlap_global: u32,
    /// Alerts in the window nearby that hold a new one back (`OverlapLocalCount`).
    pub overlap_local: u32,
    /// What counts as nearby, world units (`OverlapLocalRadius`).
    pub overlap_radius: f32,
    /// Its ping's colour (`PingColor`).
    pub color: MinimapColor,
}

/// The player's own ping (plan D-13).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PingStyle {
    /// How long it plays, ticks.
    pub ping_ticks: u32,
    /// Its colour.
    pub color: MinimapColor,
}

/// The alert an enemy structure's completion raises (plan `2026-12-09-nydus-network` D-11,
/// Amendment 1): an alert-log entry and a feed line, with no ping on the minimap.
#[derive(Debug, Clone, PartialEq)]
pub struct CompletionAlertStyle {
    /// How long it stays in the alert list, presented ticks (`Life`).
    pub life_ticks: u32,
    /// The feed line before the structure's display name.
    pub text_before: String,
    /// The feed line after the structure's display name.
    pub text_after: String,
}

/// How the minimap points at the revealed buildings of an opponent
/// ([`super::revealed::Revealed`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RevealedStyle {
    /// How long a ring plays, presented ticks.
    pub ring_ticks: u32,
    /// Presented ticks from one round of rings to the next, at least `ring_ticks`.
    pub repeat_ticks: u32,
    /// Most rings in one round.
    pub rings: usize,
    /// Buildings this close together share a ring, world units.
    pub group_radius: f32,
    /// Least side of a revealed building's square, image pixels.
    pub min_px: f32,
    /// The rings' colour.
    pub color: MinimapColor,
}

/// The placeholder `alerts.text_completion` names the structure with.
pub const COMPLETION_NAME_PLACEHOLDER: &str = "{name}";

/// Alerts and pings (plan D-13).
#[derive(Debug, Clone, PartialEq)]
pub struct AlertStyle {
    /// The "under attack" alert.
    pub attack: AttackAlertStyle,
    /// The player's ping.
    pub ping: PingStyle,
    /// An enemy structure's completion alert (plan `2026-12-09-nydus-network` D-11).
    pub completion: CompletionAlertStyle,
    /// The revealed buildings of an opponent.
    pub revealed: RevealedStyle,
    /// A ring's radius at its start and its end, image pixels.
    pub ring_radius_px: (f32, f32),
    /// A ring's width, image pixels.
    pub ring_px: f32,
    /// The feed line of a structure struck.
    pub text_town: String,
    /// The feed line of a unit struck.
    pub text_unit: String,
}

/// `fog_darkening` as authored.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
struct FogFile {
    visible: f32,
    fogged: f32,
    unexplored: f32,
}

/// `team_colors` as authored (`core` `GameUIData:561–590` `OverrideColors`).
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
struct TeamFile {
    #[serde(rename = "self")]
    own: SrgbTriple,
    ally: SrgbTriple,
    hostile: SrgbTriple,
    neutral: SrgbTriple,
    selected: SrgbTriple,
}

/// Order-path colours by kind, validated.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OrderPathColors {
    /// A move's leg.
    pub move_: MinimapColor,
    /// An attack-move's or an attack's leg.
    pub attack: MinimapColor,
    /// Any other order's leg.
    pub other: MinimapColor,
}

impl OrderPathColors {
    /// The colour of a leg into a place of `kind`.
    #[must_use]
    pub const fn of(&self, kind: sim_types::OrderPathKind) -> MinimapColor {
        match kind {
            sim_types::OrderPathKind::Move => self.move_,
            sim_types::OrderPathKind::Attack => self.attack,
            sim_types::OrderPathKind::Other => self.other,
        }
    }
}

/// How far each visibility state darkens the terrain toward the background, in `[0, 1]`
/// (`StarCraft` II's `MinimapTerrain.fx` lerps to black by the fog's level).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FogDarkening {
    /// A cell the viewer sees now.
    pub visible: f32,
    /// A cell the viewer saw before.
    pub fogged: f32,
    /// A cell the viewer never saw.
    pub unexplored: f32,
}

impl FogDarkening {
    /// The darkening of a cell the world's fog field draws at `level`, anchored on `levels`, the
    /// field's level of each state (plan `2026-12-02-fog-of-war-presentation` D-1, WP3).
    ///
    /// At a state's level it is that state's darkening; between two states' levels, on the way
    /// of a fade (D-7), it is interpolated linearly in the level between their darkenings, so the
    /// minimap fades with the world. A level outside `[unexplored, visible]` is clamped to it.
    /// Levels that do not order `unexplored < fogged < visible` (the fog's loader refuses them)
    /// fall to the darkening of the nearer state above.
    #[must_use]
    pub fn of_level(self, levels: FogLevels, level: u8) -> f32 {
        let between = |low: u8, high: u8, dark_low: f32, dark_high: f32| {
            if high <= low {
                return dark_high;
            }
            let share = f32::from(level.clamp(low, high) - low) / f32::from(high - low);
            dark_low + (dark_high - dark_low) * share
        };
        if level >= levels.fogged {
            between(levels.fogged, levels.visible, self.fogged, self.visible)
        } else {
            between(
                levels.unexplored,
                levels.fogged,
                self.unexplored,
                self.fogged,
            )
        }
    }
}

/// `StarCraft` II's team colours (`OverrideColors`), used in team colour mode.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TeamColors {
    /// The viewer's own units (`SelfMinimap`).
    pub own: MinimapColor,
    /// Allied players' units (unused while the game has no teams).
    pub ally: MinimapColor,
    /// Every other player's units.
    pub hostile: MinimapColor,
    /// Neutral units.
    pub neutral: MinimapColor,
    /// The viewer's selected units.
    pub selected: MinimapColor,
}

/// One validated colour.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MinimapColor {
    /// The authored sRGB channels, each in `[0, 1]`.
    pub srgb: [f32; 3],
    /// Linear RGB with alpha 1, the form the shader blends in.
    pub linear: [f32; 4],
}

impl MinimapColor {
    /// Validates the authored triple of `field`.
    fn prepare(field: &'static str, rgb: SrgbTriple) -> Result<Self, (&'static str, &'static str)> {
        let (r, g, b) = rgb;
        if [r, g, b]
            .iter()
            .any(|channel| !channel.is_finite() || !(0.0..=1.0).contains(channel))
        {
            return Err((field, "must hold finite sRGB channels in [0, 1]"));
        }
        let linear = Color::srgb(r, g, b).to_linear();
        Ok(Self {
            srgb: [r, g, b],
            linear: [linear.red, linear.green, linear.blue, 1.0],
        })
    }
}

/// The validated presentation values of the minimap.
#[derive(Resource, Debug, Clone, PartialEq)]
pub struct MinimapStyle {
    /// Side of the minimap square in the command panel, in egui points.
    pub side_points: f32,
    /// Colour outside the map and the colour fog darkens toward (`core` `GameUIData:694`).
    pub background: MinimapColor,
    /// Brightness factor of each cliff level, lowest first; ramps interpolate.
    pub level_brightness: [f32; CLIFF_LEVELS],
    /// Colour of ground no ground unit may walk.
    pub unpathable: MinimapColor,
    /// How far a cliff edge's texel is mixed toward the theme's cliff colour, in `[0, 1]`.
    pub edge_mix: f32,
    /// How far fog darkens the terrain, per visibility state.
    pub fog_darkening: FogDarkening,
    /// Smallest side of a dot, in image pixels (`MinUnitDotSize`, `core` `GameUIData:696`).
    pub min_dot_px: f32,
    /// Border width of a dot, in image pixels (`BorderSize`, `:693`).
    pub border_px: f32,
    /// Border colour of a dot (`UnitBorderColor`, `:691`).
    pub border: MinimapColor,
    /// Colour of resources (`ResourceUnitColor`, `:688`).
    pub resource: MinimapColor,
    /// Colour of watchtowers.
    pub watchtower: MinimapColor,
    /// Half-width of a watchtower's square, in world units.
    pub watchtower_half: f32,
    /// Colour of the camera's view trapezoid (`FrustumColor`, `:687`).
    pub frustum: MinimapColor,
    /// Width of the trapezoid's edges, in image pixels.
    pub frustum_px: f32,
    /// Farthest a corner of the trapezoid lies from the camera, in world units; a corner ray
    /// that meets the ground farther away (or never) is cut there (D-8).
    pub frustum_max_distance: f32,
    /// The team colours.
    pub team: TeamColors,
    /// Colour of a struck unit's square while it flashes (`OverrideColors` `Attacked`).
    pub attacked: MinimapColor,
    /// How long a struck unit's square flashes, ticks (`UnitDamageFlashDuration`).
    pub flash_ticks: u32,
    /// Opacity of an attacker snapshot's square, in `[0, 1]` (D-6).
    pub snapshot_alpha: f32,
    /// Opacity of a remembered structure's square, in `[0, 1]` (Amendment 1, D-17).
    pub remembered_alpha: f32,
    /// Colour of rally lines (`DefaultPathColor index="Minimap"`).
    pub rally: MinimapColor,
    /// Width of rally lines, image pixels.
    pub rally_px: f32,
    /// Colours of order-path legs by kind (plan `2026-12-02-small-fixes-round` N-4: 5.0.14's
    /// `OrderArray` colours, `CAbilMove` green, `CAbilAttack` red, the `CAbil` default green).
    pub order_paths: OrderPathColors,
    /// Width of order-path lines, image pixels.
    pub order_path_px: f32,
    /// Alerts and pings.
    pub alerts: AlertStyle,
}

impl MinimapStyle {
    /// Loads and validates [`MINIMAP_STYLE_PATH`] beneath `assets_root`.
    ///
    /// # Errors
    /// [`MinimapStyleError::Io`] when the file cannot be read, [`MinimapStyleError::Parse`] when
    /// it does not parse, [`MinimapStyleError::Value`] naming the first field that is out of range.
    pub fn load(assets_root: &Path) -> Result<Self, MinimapStyleError> {
        let path = assets_root.join(MINIMAP_STYLE_PATH);
        let text = std::fs::read_to_string(&path).map_err(|source| MinimapStyleError::Io {
            path: path.clone(),
            source,
        })?;
        Self::from_text(&path, &text)
    }

    /// Parses and validates `text`, the contents of the file at `path` (named in errors only).
    ///
    /// # Errors
    /// As [`Self::load`], except that nothing is read from disk.
    pub fn from_text(path: &Path, text: &str) -> Result<Self, MinimapStyleError> {
        let file: StyleFile = ron::from_str(text).map_err(|source| MinimapStyleError::Parse {
            path: path.to_path_buf(),
            source: Box::new(source),
        })?;
        Self::from_file(&file).map_err(|(field, reason)| MinimapStyleError::Value {
            path: path.to_path_buf(),
            field,
            reason,
        })
    }

    /// Validates every field of `file`, in file order.
    fn from_file(file: &StyleFile) -> Result<Self, (&'static str, &'static str)> {
        if file.format_version != MINIMAP_STYLE_FORMAT {
            return Err(("format_version", "must be 2"));
        }
        if !file.side_points.is_finite() || file.side_points <= 0.0 {
            return Err(("side_points", "must be positive and finite"));
        }
        let background = MinimapColor::prepare("background", file.background)?;
        let level_brightness: [f32; CLIFF_LEVELS] =
            file.level_brightness.as_slice().try_into().map_err(|_| {
                (
                    "level_brightness",
                    "must have one entry per cliff level (4)",
                )
            })?;
        if level_brightness
            .iter()
            .any(|value| !value.is_finite() || !(0.0..=1.0).contains(value))
        {
            return Err(("level_brightness", "entries must be finite and in [0, 1]"));
        }
        let unpathable = MinimapColor::prepare("unpathable_color", file.unpathable_color)?;
        if !unit_interval(file.edge_mix) {
            return Err(("edge_mix", "must be finite and in [0, 1]"));
        }
        let fog = file.fog_darkening;
        if ![fog.visible, fog.fogged, fog.unexplored]
            .into_iter()
            .all(unit_interval)
        {
            return Err(("fog_darkening", "levels must be finite and in [0, 1]"));
        }
        if !file.min_dot_px.is_finite() || file.min_dot_px <= 0.0 {
            return Err(("min_dot_px", "must be positive and finite"));
        }
        if !file.border_px.is_finite() || file.border_px < 0.0 {
            return Err(("border_px", "must be finite and not negative"));
        }
        if !file.watchtower_half.is_finite() || file.watchtower_half <= 0.0 {
            return Err(("watchtower_half", "must be positive and finite"));
        }
        positive("frustum_px", file.frustum_px)?;
        positive("frustum_max_distance", file.frustum_max_distance)?;
        if file.flash_ticks == 0 {
            return Err(("flash_ticks", "must be at least one tick"));
        }
        if !unit_interval(file.snapshot_alpha) {
            return Err(("snapshot_alpha", "must be finite and in [0, 1]"));
        }
        if !unit_interval(file.remembered_alpha) {
            return Err(("remembered_alpha", "must be finite and in [0, 1]"));
        }
        positive("rally_px", file.rally_px)?;
        positive("order_path_px", file.order_path_px)?;
        let paths = file.order_path_colors;
        let alerts = alert_style(&file.alerts)?;
        let team = file.team_colors;
        Ok(Self {
            side_points: file.side_points,
            background,
            level_brightness,
            unpathable,
            edge_mix: file.edge_mix,
            fog_darkening: FogDarkening {
                visible: fog.visible,
                fogged: fog.fogged,
                unexplored: fog.unexplored,
            },
            min_dot_px: file.min_dot_px,
            border_px: file.border_px,
            border: MinimapColor::prepare("border_color", file.border_color)?,
            resource: MinimapColor::prepare("resource_color", file.resource_color)?,
            watchtower: MinimapColor::prepare("watchtower_color", file.watchtower_color)?,
            watchtower_half: file.watchtower_half,
            frustum: MinimapColor::prepare("frustum_color", file.frustum_color)?,
            frustum_px: file.frustum_px,
            frustum_max_distance: file.frustum_max_distance,
            team: TeamColors {
                own: MinimapColor::prepare("team_colors", team.own)?,
                ally: MinimapColor::prepare("team_colors", team.ally)?,
                hostile: MinimapColor::prepare("team_colors", team.hostile)?,
                neutral: MinimapColor::prepare("team_colors", team.neutral)?,
                selected: MinimapColor::prepare("team_colors", team.selected)?,
            },
            attacked: MinimapColor::prepare("attacked_color", file.attacked_color)?,
            flash_ticks: file.flash_ticks,
            snapshot_alpha: file.snapshot_alpha,
            remembered_alpha: file.remembered_alpha,
            rally: MinimapColor::prepare("rally_color", file.rally_color)?,
            rally_px: file.rally_px,
            order_paths: OrderPathColors {
                move_: MinimapColor::prepare("order_path_colors", paths.move_)?,
                attack: MinimapColor::prepare("order_path_colors", paths.attack)?,
                other: MinimapColor::prepare("order_path_colors", paths.other)?,
            },
            order_path_px: file.order_path_px,
            alerts,
        })
    }
}

/// Validates `alerts`.
fn alert_style(file: &AlertsFile) -> Result<AlertStyle, (&'static str, &'static str)> {
    let attack = file.attack;
    if [attack.ping_ticks, attack.life_ticks, attack.overlap_ticks].contains(&0)
        || file.ping.ping_ticks == 0
        || file.completion.life_ticks == 0
    {
        return Err(("alerts", "ticks must be at least one"));
    }
    if attack.overlap_global == 0 || attack.overlap_local == 0 {
        return Err(("alerts", "overlap counts must be at least one"));
    }
    positive("alerts", attack.overlap_radius)?;
    let (start, end) = file.ring_radius_px;
    positive("alerts", start)?;
    if !end.is_finite() || start > end {
        return Err(("alerts", "ring_radius_px must grow: start <= end"));
    }
    positive("alerts", file.ring_px)?;
    let revealed = file.revealed;
    if revealed.ring_ticks == 0 || revealed.repeat_ticks < revealed.ring_ticks {
        return Err(("alerts", "revealed rings must end before the next ones"));
    }
    if revealed.rings == 0 {
        return Err(("alerts", "revealed buildings need at least one ring"));
    }
    positive("alerts", revealed.group_radius)?;
    positive("alerts", revealed.min_px)?;
    let mut parts = file.text_completion.split(COMPLETION_NAME_PLACEHOLDER);
    let (Some(before), Some(after), None) = (parts.next(), parts.next(), parts.next()) else {
        return Err((
            "alerts",
            "text_completion must name the structure with {name} exactly once",
        ));
    };
    let completion = CompletionAlertStyle {
        life_ticks: file.completion.life_ticks,
        text_before: before.to_owned(),
        text_after: after.to_owned(),
    };
    Ok(AlertStyle {
        attack: AttackAlertStyle {
            ping_ticks: attack.ping_ticks,
            life_ticks: attack.life_ticks,
            overlap_ticks: attack.overlap_ticks,
            overlap_global: attack.overlap_global,
            overlap_local: attack.overlap_local,
            overlap_radius: attack.overlap_radius,
            color: MinimapColor::prepare("alerts", attack.color)?,
        },
        ping: PingStyle {
            ping_ticks: file.ping.ping_ticks,
            color: MinimapColor::prepare("alerts", file.ping.color)?,
        },
        completion,
        revealed: RevealedStyle {
            ring_ticks: revealed.ring_ticks,
            repeat_ticks: revealed.repeat_ticks,
            rings: revealed.rings,
            group_radius: revealed.group_radius,
            min_px: revealed.min_px,
            color: MinimapColor::prepare("alerts", revealed.color)?,
        },
        ring_radius_px: file.ring_radius_px,
        ring_px: file.ring_px,
        text_town: file.text_town.clone(),
        text_unit: file.text_unit.clone(),
    })
}

/// `Ok` when `value` of `field` is positive and finite.
fn positive(field: &'static str, value: f32) -> Result<(), (&'static str, &'static str)> {
    if value.is_finite() && value > 0.0 {
        Ok(())
    } else {
        Err((field, "must be positive and finite"))
    }
}

/// Whether `value` is finite and in `[0, 1]`.
fn unit_interval(value: f32) -> bool {
    value.is_finite() && (0.0..=1.0).contains(&value)
}

/// The banner's text when the minimap's pipeline failed; the log holds the renderer's message.
const RENDER_FAILURE: &str =
    "the minimap shader (shaders/minimap.wgsl) failed to compile; see the log";

/// Whether the minimap's style loaded, and why not.
///
/// A failure is kept as text so the HUD's failure banner can show it with no formatting per
/// frame; it also ends the app with an error, as a bad palette does (charter §1.2: no silent
/// fallback).
#[derive(Resource, Debug, Default)]
pub struct MinimapStyleStatus {
    failure: Option<String>,
}

impl MinimapStyleStatus {
    /// The failure's text, if loading failed.
    #[must_use]
    pub fn failure_text(&self) -> Option<&str> {
        self.failure.as_deref()
    }

    /// Records `error`, once.
    pub fn reject(&mut self, error: &MinimapStyleError) {
        if self.failure.is_none() {
            self.failure = Some(error.to_string());
        }
    }

    /// Records that the minimap's shader failed in the renderer, which logged the cause, once.
    pub fn reject_render(&mut self) {
        if self.failure.is_none() {
            self.failure = Some(RENDER_FAILURE.to_owned());
        }
    }
}

#[cfg(test)]
#[allow(
    clippy::expect_used,
    clippy::panic,
    reason = "a failed test is a panic"
)]
mod tests {
    use super::*;

    const GOOD: &str = r#"(
        format_version: 2,
        side_points: 172.0,
        background: (0.0, 0.0, 0.0),
        level_brightness: [0.55, 0.70, 0.85, 1.0],
        unpathable_color: (0.06, 0.06, 0.08),
        edge_mix: 0.6,
        fog_darkening: (visible: 0.0, fogged: 0.45, unexplored: 0.85),
        min_dot_px: 3.0,
        border_px: 1.0,
        border_color: (0.0, 0.0, 0.0),
        resource_color: (0.494, 0.749, 0.945),
        watchtower_color: (0.9, 0.9, 0.9),
        watchtower_half: 1.0,
        frustum_color: (1.0, 1.0, 1.0),
        frustum_px: 1.0,
        frustum_max_distance: 200.0,
        team_colors: (self: (0.0, 0.7333, 0.0), ally: (1.0, 1.0, 0.0), hostile: (1.0, 0.0, 0.0),
                      neutral: (0.4941, 0.749, 0.945), selected: (0.0, 1.0, 0.0)),
        attacked_color: (1.0, 0.0, 0.0),
        flash_ticks: 75,
        snapshot_alpha: 1.0,
        remembered_alpha: 1.0,
        rally_color: (1.0, 1.0, 1.0),
        rally_px: 1.0,
        order_path_colors: (move: (0.0, 1.0, 0.0), attack: (1.0, 0.0, 0.0), other: (0.0, 1.0, 0.0)),
        order_path_px: 1.0,
        alerts: (
            attack: (ping_ticks: 107, life_ticks: 268, overlap_ticks: 268, overlap_global: 2,
                     overlap_local: 1, overlap_radius: 15.0, color: (1.0, 0.0, 0.0)),
            ping: (ping_ticks: 107, color: (1.0, 1.0, 0.0)),
            completion: (life_ticks: 143),
            revealed: (ring_ticks: 107, repeat_ticks: 500, rings: 4, group_radius: 12.0, min_px: 7.0,
                       color: (1.0, 1.0, 0.0)),
            ring_radius_px: (4.0, 14.0), ring_px: 2.0,
            text_town: "Your base is under attack.",
            text_unit: "Your forces are under attack.",
            text_completion: "A {name} has emerged.",
        ),
    )"#;

    fn parse(text: &str) -> Result<MinimapStyle, MinimapStyleError> {
        MinimapStyle::from_text(Path::new("catalog/minimap.ron"), text)
    }

    fn field_of(text: &str) -> &'static str {
        match parse(text) {
            Err(MinimapStyleError::Value { field, .. }) => field,
            other => panic!("expected a value error, got {other:?}"),
        }
    }

    #[test]
    fn a_good_file_loads() {
        let style = parse(GOOD).expect("the sample is valid");
        assert_eq!(style.side_points, 172.0);
        assert_eq!(style.background.linear, [0.0, 0.0, 0.0, 1.0]);
        assert_eq!(style.level_brightness, [0.55, 0.70, 0.85, 1.0]);
    }

    #[test]
    fn each_bad_value_names_its_field() {
        assert_eq!(
            field_of(&GOOD.replace("(0.0, 0.0, 0.0)", "(0.0, 2.0, 0.0)")),
            "background"
        );
        assert_eq!(
            field_of(&GOOD.replace("[0.55, 0.70, 0.85, 1.0]", "[0.55, 0.70]")),
            "level_brightness"
        );
        assert_eq!(
            field_of(&GOOD.replace("edge_mix: 0.6", "edge_mix: -1.0")),
            "edge_mix"
        );
        assert_eq!(field_of(&GOOD.replace("172.0", "0.0")), "side_points");
        assert_eq!(
            field_of(&GOOD.replace("fogged: 0.45", "fogged: 1.45")),
            "fog_darkening"
        );
        assert_eq!(
            field_of(&GOOD.replace("min_dot_px: 3.0", "min_dot_px: 0.0")),
            "min_dot_px"
        );
        assert_eq!(
            field_of(&GOOD.replace("hostile: (1.0, 0.0, 0.0)", "hostile: (1.0, -0.1, 0.0)")),
            "team_colors"
        );
        assert_eq!(
            field_of(&GOOD.replace("flash_ticks: 75", "flash_ticks: 0")),
            "flash_ticks"
        );
        assert_eq!(
            field_of(&GOOD.replace("snapshot_alpha: 1.0", "snapshot_alpha: 1.5")),
            "snapshot_alpha"
        );
        assert_eq!(
            field_of(&GOOD.replace("remembered_alpha: 1.0", "remembered_alpha: -0.5")),
            "remembered_alpha"
        );
        assert_eq!(
            field_of(&GOOD.replace("(4.0, 14.0)", "(14.0, 4.0)")),
            "alerts"
        );
        assert_eq!(
            field_of(&GOOD.replace("overlap_global: 2", "overlap_global: 0")),
            "alerts"
        );
        assert_eq!(
            field_of(&GOOD.replace("life_ticks: 268", "life_ticks: 0")),
            "alerts"
        );
        assert_eq!(
            field_of(&GOOD.replace("repeat_ticks: 500", "repeat_ticks: 100")),
            "alerts"
        );
        assert_eq!(field_of(&GOOD.replace("rings: 4", "rings: 0")), "alerts");
        assert_eq!(
            field_of(&GOOD.replace("frustum_px: 1.0", "frustum_px: 0.0")),
            "frustum_px"
        );
        assert_eq!(
            field_of(&GOOD.replace("frustum_max_distance: 200.0", "frustum_max_distance: -1.0")),
            "frustum_max_distance"
        );
        assert_eq!(
            field_of(&GOOD.replace(
                "frustum_color: (1.0, 1.0, 1.0)",
                "frustum_color: (1.0, 1.5, 1.0)"
            )),
            "frustum_color"
        );
        assert_eq!(
            field_of(&GOOD.replace("format_version: 2", "format_version: 1")),
            "format_version"
        );
    }

    /// Plan `2026-12-16-per-faction-creep` D-1: creep's tint moved to each look of
    /// `creep_look.ron`; a file still holding format 1's creep fields is refused, never read
    /// past.
    #[test]
    fn the_old_creep_fields_are_refused() {
        for field in ["creep_color: (0.36, 0.12, 0.32),", "creep_mix: 0.7,"] {
            let text = GOOD.replace("edge_mix: 0.6,", &format!("edge_mix: 0.6, {field}"));
            assert_ne!(text, GOOD);
            assert!(
                matches!(parse(&text), Err(MinimapStyleError::Parse { .. })),
                "{field}"
            );
        }
    }

    /// Plan `2026-12-09-nydus-network` D-11: the completion line splits around its one
    /// `{name}`; a line without it, or with two, and a zero life are refused.
    #[test]
    fn the_completion_alert_names_its_structure_once_and_lives() {
        let style = parse(GOOD).expect("the sample is valid");
        let completion = &style.alerts.completion;
        assert_eq!(completion.life_ticks, 143);
        assert_eq!(
            (
                completion.text_before.as_str(),
                completion.text_after.as_str()
            ),
            ("A ", " has emerged.")
        );
        for bad in ["\"Something emerged.\"", "\"{name} and {name}\""] {
            let text = GOOD.replace("\"A {name} has emerged.\"", bad);
            assert_eq!(field_of(&text), "alerts", "{bad}");
        }
        assert_eq!(
            field_of(&GOOD.replace(
                "completion: (life_ticks: 143)",
                "completion: (life_ticks: 0)"
            )),
            "alerts"
        );
    }

    #[test]
    fn an_unknown_field_does_not_parse() {
        let text = GOOD.replace("edge_mix: 0.6,", "edge_mix: 0.6, unknown_field: 1.0,");
        assert!(matches!(parse(&text), Err(MinimapStyleError::Parse { .. })));
    }

    /// WP3 (plan `2026-12-02-fog-of-war-presentation` D-1): at a state's level the darkening is
    /// that state's; between two states' levels it is linear in the level; outside the range it
    /// is clamped; unordered levels fall to the state above.
    #[test]
    fn the_darkening_of_a_level_interpolates_between_the_states() {
        let darkening = FogDarkening {
            visible: 0.0,
            fogged: 0.45,
            unexplored: 0.85,
        };
        let levels = FogLevels {
            visible: 255,
            fogged: 77,
            unexplored: 5,
        };
        let close = |a: f32, b: f32| (a - b).abs() < 1e-6;
        assert!(close(darkening.of_level(levels, 255), 0.0));
        assert!(close(darkening.of_level(levels, 77), 0.45));
        assert!(close(darkening.of_level(levels, 5), 0.85));
        assert!(
            close(darkening.of_level(levels, 166), 0.225),
            "half way, fogged to visible"
        );
        assert!(
            close(darkening.of_level(levels, 41), 0.65),
            "half way, unexplored to fogged"
        );
        assert!(
            close(darkening.of_level(levels, 0), 0.85),
            "below unexplored, clamped"
        );
        let flat = FogLevels {
            visible: 77,
            fogged: 77,
            unexplored: 77,
        };
        assert!(close(darkening.of_level(flat, 77), 0.0));
        assert!(close(darkening.of_level(flat, 10), 0.45));
    }
}
