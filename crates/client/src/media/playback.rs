//! How fast an atlas's clips play, where that differs from the speed they were filmed at.
//!
//! # Responsibility
//! This module owns the authored list `assets/catalog/playback_rates.ron` and its loader.
//! [`PlaybackRates`] maps an atlas name and an animation state to a rate in percent of the
//! filmed speed; [`PlaybackRates::retime`] applies it to a manifest at admission, by shortening
//! or lengthening the slice's `duration_ms`. A state the list does not name plays as filmed.
//!
//! # How it fits
//! [`load_registry`](super::load_registry) retimes each admitted manifest once, so the battle,
//! the Lab and every portrait read one play time and nothing is computed per frame. The files
//! under `textures/` are not changed: a manifest keeps its clip's real length, and changing a
//! rate needs neither a bake nor a rebuild (charter §3.3).
//!
//! # Invariants
//! - Only a state's own slice is retimed, never its damaged variant, which is another film.
//! - A swing's Attack is stretched over the weapon's period whatever its slice lasts
//!   ([`battle_lanes`](crate::flipbook_clock::battle_lanes)), so a rate cannot bring an attack
//!   clip out of step with its shots.
//! - Every named atlas belongs to a catalog identity, and a rate is 1 to
//!   [`MAX_RATE_PERCENT`]; anything else is a typed [`PlaybackRatesError`]. A bundle without the
//!   file (a temporary test bundle) plays everything as filmed.

use asset_baker::manifest::FlipbookAtlasMeta;
use asset_baker::mode_media::MODE_ATLAS_SEPARATOR;
use serde::Deserialize;
use sim_core::UnitCatalog;
use sim_types::AnimState;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The list's path relative to the assets root.
pub const PLAYBACK_RATES_PATH: &str = "catalog/playback_rates.ron";

/// The only format version this client reads.
const FORMAT_VERSION: u32 = 1;

/// The rate at which a clip plays at the speed it was filmed at, in percent.
const FILMED_PERCENT: u32 = 100;

/// The highest rate, in percent: a 4 s clip then lasts 0.4 s.
pub const MAX_RATE_PERCENT: u32 = 1000;

/// A list of playback rates that cannot be used.
#[derive(Debug, thiserror::Error)]
pub enum PlaybackRatesError {
    /// The file exists but could not be read.
    #[error("cannot read the playback rates {path}: {source}")]
    Read {
        /// The exact runtime path.
        path: PathBuf,
        /// The operating system's error.
        source: std::io::Error,
    },
    /// The file is not a list of playback rates.
    #[error("invalid playback rates syntax: {0}")]
    Parse(#[from] ron::error::SpannedError),
    /// The file's `format_version` is not one this client reads.
    #[error("playback rates format_version {found} is not {FORMAT_VERSION}")]
    Version {
        /// The version found.
        found: u32,
    },
    /// An atlas name belongs to no catalog identity.
    #[error("the playback rates name the atlas {atlas}, which no catalog identity has")]
    UnknownAtlas {
        /// The name given.
        atlas: String,
    },
    /// A rate is zero or above [`MAX_RATE_PERCENT`].
    #[error("the playback rate of {atlas} {state:?} is {percent} %, not 1 to {MAX_RATE_PERCENT}")]
    OutOfRange {
        /// The atlas.
        atlas: String,
        /// The state.
        state: AnimState,
        /// The rate given, in percent.
        percent: u32,
    },
}

/// Playback rates per atlas and state; empty when every clip plays as filmed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PlaybackRates {
    rates: BTreeMap<String, BTreeMap<AnimState, u32>>,
}

/// The file as written.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RatesFile {
    format_version: u32,
    rates: BTreeMap<String, BTreeMap<AnimState, u32>>,
}

impl PlaybackRates {
    /// Loads the list of the asset bundle at `root`; a bundle without one has no rates.
    ///
    /// # Errors
    /// [`PlaybackRatesError::Read`] when the file exists but cannot be read, else as
    /// [`Self::parse`].
    pub fn load_from_bundle(
        root: &Path,
        catalog: &UnitCatalog,
    ) -> Result<Self, PlaybackRatesError> {
        let path = root.join(PLAYBACK_RATES_PATH);
        match std::fs::read_to_string(&path) {
            Ok(text) => Self::parse(&text, catalog),
            Err(source) if source.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(source) => Err(PlaybackRatesError::Read { path, source }),
        }
    }

    /// Parses a list and checks its version, atlas names and rates.
    ///
    /// # Errors
    /// The first [`PlaybackRatesError`] that applies.
    pub fn parse(text: &str, catalog: &UnitCatalog) -> Result<Self, PlaybackRatesError> {
        let file: RatesFile = ron::from_str(text)?;
        if file.format_version != FORMAT_VERSION {
            return Err(PlaybackRatesError::Version {
                found: file.format_version,
            });
        }
        for (atlas, states) in &file.rates {
            let slug = atlas
                .split_once(MODE_ATLAS_SEPARATOR)
                .map_or(atlas.as_str(), |(slug, _)| slug);
            if catalog
                .get_by_slug(slug)
                .is_none_or(|found| found.slug != slug)
            {
                return Err(PlaybackRatesError::UnknownAtlas {
                    atlas: atlas.clone(),
                });
            }
            for (state, percent) in states {
                if !(1..=MAX_RATE_PERCENT).contains(percent) {
                    return Err(PlaybackRatesError::OutOfRange {
                        atlas: atlas.clone(),
                        state: *state,
                        percent: *percent,
                    });
                }
            }
        }
        Ok(Self { rates: file.rates })
    }

    /// Every `(atlas, state, percent)` of the list.
    pub fn iter(&self) -> impl Iterator<Item = (&str, AnimState, u32)> {
        self.rates.iter().flat_map(|(atlas, states)| {
            states
                .iter()
                .map(move |(state, percent)| (atlas.as_str(), *state, *percent))
        })
    }

    /// Sets the play time of each slice of `atlas`'s manifest `meta` that the list names: its
    /// filmed length divided by the rate, rounded to the nearest millisecond, at least 1 ms.
    pub fn retime(&self, atlas: &str, meta: &mut FlipbookAtlasMeta) {
        let Some(states) = self.rates.get(atlas) else {
            return;
        };
        let fps = u64::from(meta.fps.max(1));
        for (state, percent) in states {
            let Some(slice) = meta.actions.get_mut(state) else {
                continue;
            };
            let filmed_ms = slice
                .duration_ms
                .map_or(u64::from(slice.frame_count) * 1000 / fps, u64::from);
            let percent = u64::from(*percent).max(1);
            let played_ms = (filmed_ms * u64::from(FILMED_PERCENT) + percent / 2) / percent;
            slice.duration_ms = Some(u32::try_from(played_ms.max(1)).unwrap_or(u32::MAX));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use asset_baker::manifest::{ActionSlice, FlipbookLayout};

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    /// The shipped catalog and the assets root it came from.
    fn shipped() -> Result<(UnitCatalog, PathBuf), Box<dyn std::error::Error>> {
        let root = crate::ResolvedAssetsRoot::resolve()?.as_path().to_owned();
        Ok((asset_baker::load_catalogs(&root)?.units, root))
    }

    /// A manifest with a 48-frame Walk and Idle of the given play time at 15 frames a second.
    fn meta(duration_ms: Option<u32>) -> FlipbookAtlasMeta {
        let slice = |start_frame| ActionSlice {
            start_frame,
            frame_count: 48,
            looping: true,
            hold_last_frame: false,
            duration_ms,
        };
        FlipbookAtlasMeta {
            name: "atlas".into(),
            frame_width: 4,
            frame_height: 4,
            fps: 15,
            total_frames: 96,
            layout: FlipbookLayout::VerticalStrip,
            actions: BTreeMap::from([(AnimState::Idle, slice(0)), (AnimState::Walk, slice(48))]),
            damaged: BTreeMap::from([(AnimState::Walk, slice(48))]),
            morphs: BTreeMap::new(),
            alpha: asset_baker::manifest::AtlasAlpha::Straight,
        }
    }

    #[test]
    fn only_the_named_state_of_the_named_atlas_is_retimed() -> TestResult {
        let (catalog, _) = shipped()?;
        let slug = &catalog.archetypes().next().ok_or("no archetype")?.slug;
        let rates = PlaybackRates::parse(
            &format!("(format_version: 1, rates: {{\"{slug}\": {{Walk: 200}}}})"),
            &catalog,
        )?;
        let filmed = meta(Some(3933));
        let mut retimed = filmed.clone();
        rates.retime(slug, &mut retimed);
        assert_eq!(retimed.actions[&AnimState::Walk].duration_ms, Some(1967));
        assert_eq!(
            retimed.actions[&AnimState::Idle],
            filmed.actions[&AnimState::Idle]
        );
        assert_eq!(retimed.damaged, filmed.damaged, "another film");
        let mut other = filmed.clone();
        rates.retime("another atlas", &mut other);
        assert_eq!(other, filmed);
        // An atlas from before `duration_ms` lasts `frame_count / fps` as filmed.
        let mut legacy = meta(None);
        rates.retime(slug, &mut legacy);
        assert_eq!(legacy.actions[&AnimState::Walk].duration_ms, Some(1600));
        assert_eq!(legacy.actions[&AnimState::Idle].duration_ms, None);
        Ok(())
    }

    #[test]
    fn a_list_with_an_unknown_atlas_rate_or_version_is_refused() -> TestResult {
        let (catalog, _) = shipped()?;
        let slug = &catalog.archetypes().next().ok_or("no archetype")?.slug;
        let parse = |version: u32, atlas: &str, percent: u32| {
            PlaybackRates::parse(
                &format!(
                    "(format_version: {version}, rates: {{\"{atlas}\": {{Walk: {percent}}}}})"
                ),
                &catalog,
            )
        };
        assert!(parse(1, slug, MAX_RATE_PERCENT).is_ok());
        assert!(matches!(
            parse(2, slug, 200),
            Err(PlaybackRatesError::Version { found: 2 })
        ));
        assert!(matches!(
            parse(1, "no such identity", 200),
            Err(PlaybackRatesError::UnknownAtlas { .. })
        ));
        for percent in [0, MAX_RATE_PERCENT + 1] {
            assert!(matches!(
                parse(1, slug, percent),
                Err(PlaybackRatesError::OutOfRange { .. })
            ));
        }
        Ok(())
    }

    #[test]
    fn the_shipped_list_names_slices_that_exist() -> TestResult {
        let (catalog, root) = shipped()?;
        assert!(root.join(PLAYBACK_RATES_PATH).is_file());
        let rates = PlaybackRates::load_from_bundle(&root, &catalog)?;
        for (atlas, state, _) in rates.iter() {
            let path = root.join(format!("textures/{atlas}.flipbook.ron"));
            let meta = FlipbookAtlasMeta::load_from_ron(&path)?;
            assert!(meta.actions.contains_key(&state), "{atlas} {state:?}");
        }
        Ok(())
    }
}
