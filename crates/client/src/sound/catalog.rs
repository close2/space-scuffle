//! The sounds the game knows: `assets/catalog/sounds.ron` and the clips it names.
//!
//! # Responsibility
//! [`Sounds::load`] reads the catalog and every clip of it under `assets/audio/`. Whoever wants a
//! sound asks for it by name ([`Sounds::id`]): a battle effect by its own name in `effects.ron`, so
//! that no code names a unit. Where a unit's shot, ability or start from its carrier has a sound of its
//! own, the catalog says so ([`Sounds::of_shot`], [`Sounds::of_ability`], [`Sounds::of_launch`]).
//!
//! # Invariants
//! - Loaded sounds are complete: a file that is missing or no clip is an error, never a silent
//!   entry. An empty catalog is a valid one; a name that is not in it is a sound nobody made yet, also
//!   where the catalog itself gives it to a unit: `sound::page_tests` finds a misspelt one.
//! - Every number is within the limits the catalog's own comments give.

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use serde::Deserialize;

use super::clip::{Clip, ClipError};
use crate::parallel::{load_workers, map_in_parallel};
use crate::user_folders::shown;

/// The catalog's path relative to the assets root.
pub const SOUNDS_PATH: &str = "catalog/sounds.ron";

/// The directory of the clips, relative to the assets root.
pub const AUDIO_DIRECTORY: &str = "audio";

/// The only format version this client reads.
const FORMAT_VERSION: u32 = 1;

/// The most sounds that may ever be heard at the same time.
pub const MOST_VOICES: usize = 64;

/// The largest factor on a clip's own level.
const MOST_GAIN: f32 = 4.0;

/// Why the sounds cannot be used.
#[derive(Debug, thiserror::Error)]
pub enum SoundsError {
    /// The catalog cannot be read.
    #[error("cannot read the sound catalog {}: {source}", shown(path))]
    Read {
        /// The catalog's path.
        path: PathBuf,
        /// Why not.
        #[source]
        source: std::io::Error,
    },
    /// The catalog does not follow its format.
    #[error("invalid sound catalog syntax: {0}")]
    Parse(#[from] ron::error::SpannedError),
    /// The catalog states a format version this client does not read.
    #[error("sound catalog format version {0} is not {FORMAT_VERSION}")]
    Version(u32),
    /// The number of voices is out of range.
    #[error("{0} voices are not 1 to {MOST_VOICES}")]
    Voices(usize),
    /// Two entries have one name.
    #[error("the sound {0:?} is in the catalog twice")]
    Twice(String),
    /// A value of an entry is out of range.
    #[error("the sound {name:?} {problem}")]
    Entry {
        /// The entry's name.
        name: String,
        /// What is wrong with it.
        problem: &'static str,
    },
    /// A clip is missing or damaged.
    #[error("the sound {name:?}: {} {source}", shown(path))]
    Clip {
        /// The entry's name.
        name: String,
        /// The clip's path.
        path: PathBuf,
        /// Why it is of no use.
        #[source]
        source: ClipError,
    },
}

/// The catalog as it is written.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CatalogFile {
    format_version: u32,
    voices: usize,
    #[serde(default)]
    shots: Vec<ShotFile>,
    #[serde(default)]
    abilities: Vec<AbilityFile>,
    #[serde(default)]
    launches: Vec<LaunchFile>,
    sounds: Vec<EntryFile>,
}

/// The sounds that belong to single units.
#[derive(Debug)]
pub(super) struct OwnSounds {
    pub(super) shots: Vec<ShotFile>,
    pub(super) abilities: Vec<AbilityFile>,
    pub(super) launches: Vec<LaunchFile>,
}

/// A shot that does not sound as its effect, as it is written.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ShotFile {
    pub(super) unit: String,
    /// The mode whose weapon fires it; `None` for the unit's weapon in no mode.
    #[serde(default)]
    pub(super) mode: Option<String>,
    pub(super) effect: String,
    pub(super) sound: String,
}

/// An ability with a sound, as it is written.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct AbilityFile {
    pub(super) unit: String,
    pub(super) ability: String,
    pub(super) sound: String,
}

/// A unit that sounds when its carrier lets it go, as it is written.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct LaunchFile {
    pub(super) unit: String,
    pub(super) sound: String,
}

/// One entry as it is written.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EntryFile {
    name: String,
    files: Vec<String>,
    gain: f32,
    repeat: f32,
    at_once: usize,
    #[serde(default, rename = "loop")]
    looped: bool,
}

impl EntryFile {
    /// What is wrong with the entry's values, if anything is.
    fn problem(&self) -> Option<&'static str> {
        let inside = |file: &String| {
            let mut parts = Path::new(file).components();
            !file.is_empty() && parts.all(|part| matches!(part, Component::Normal(_)))
        };
        if self.name.is_empty() {
            Some("has no name")
        } else if self.files.is_empty() {
            Some("names no file")
        } else if !self.files.iter().all(inside) {
            Some("names a file outside the audio directory")
        } else if !(self.gain > 0.0 && self.gain <= MOST_GAIN) {
            Some("has a gain that is not above 0 and at most 4")
        } else if !(self.repeat >= 0.0 && self.repeat.is_finite()) {
            Some("has a repeat that is no time")
        } else if self.at_once == 0 {
            Some("may never sound")
        } else {
            None
        }
    }
}

/// Which sound of a [`Sounds`], valid for that one only.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SoundId(pub(super) usize);

/// One sound.
#[derive(Debug)]
pub struct Sound {
    /// Its variants, at least one.
    pub clips: Vec<Arc<Clip>>,
    /// Factor on the clips' own level.
    pub gain: f32,
    /// Seconds before it may start again.
    pub repeat: f64,
    /// How many of it may be heard at the same time.
    pub at_once: usize,
    /// Whether it goes on for as long as what it belongs to.
    pub looped: bool,
}

/// All sounds of the game.
#[derive(Debug)]
pub struct Sounds {
    names: BTreeMap<String, SoundId>,
    /// What single units sound like. A sound of it that nobody made yet has no [`SoundId`].
    pub(super) own: OwnSounds,
    all: Vec<Sound>,
    voices: usize,
}

impl Sounds {
    /// Reads the catalog under `assets_root` and every clip it names.
    ///
    /// # Errors
    /// [`SoundsError`] for the first thing that is wrong with either.
    pub fn load(assets_root: &Path) -> Result<Self, SoundsError> {
        let path = assets_root.join(SOUNDS_PATH);
        let text =
            std::fs::read_to_string(&path).map_err(|source| SoundsError::Read { path, source })?;
        let file: CatalogFile = ron::from_str(&text)?;
        if file.format_version != FORMAT_VERSION {
            return Err(SoundsError::Version(file.format_version));
        }
        if !(1..=MOST_VOICES).contains(&file.voices) {
            return Err(SoundsError::Voices(file.voices));
        }
        let mut names = BTreeMap::new();
        for (index, entry) in file.sounds.iter().enumerate() {
            if let Some(problem) = entry.problem() {
                let name = entry.name.clone();
                return Err(SoundsError::Entry { name, problem });
            }
            if names.insert(entry.name.clone(), SoundId(index)).is_some() {
                return Err(SoundsError::Twice(entry.name.clone()));
            }
        }
        let directory = assets_root.join(AUDIO_DIRECTORY);
        let sounds = map_in_parallel(file.sounds, load_workers(), |entry| {
            read_sound(&directory, &entry)
        });
        Ok(Self {
            names,
            own: OwnSounds {
                shots: file.shots,
                abilities: file.abilities,
                launches: file.launches,
            },
            all: sounds.into_iter().collect::<Result<_, _>>()?,
            voices: file.voices,
        })
    }

    /// Whether there is no sound at all.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.all.is_empty()
    }

    /// How many sounds there are.
    #[must_use]
    pub fn len(&self) -> usize {
        self.all.len()
    }

    /// How many may be heard at the same time.
    #[must_use]
    pub const fn voices(&self) -> usize {
        self.voices
    }

    /// The sound called `name`, or `None` when nobody made it yet.
    #[must_use]
    pub fn id(&self, name: &str) -> Option<SoundId> {
        self.names.get(name).copied()
    }

    /// The sound of the shot `effect` that the unit `unit` fires with the weapon of its mode `mode`, or
    /// of none (their names in the catalogs), if that is another than the effect's own and was made.
    #[must_use]
    pub fn of_shot(&self, effect: &str, unit: &str, mode: Option<&str>) -> Option<SoundId> {
        let mut shots = self.own.shots.iter();
        let found = shots.find(|shot| {
            shot.effect == effect && shot.unit == unit && shot.mode.as_deref() == mode
        })?;
        self.id(&found.sound)
    }

    /// The sound of the ability `ability` of the unit `unit` (their names in the catalogs), if it has
    /// one and it was made.
    #[must_use]
    pub fn of_ability(&self, unit: &str, ability: &str) -> Option<SoundId> {
        let mut abilities = self.own.abilities.iter();
        let found = abilities.find(|own| own.unit == unit && own.ability == ability)?;
        self.id(&found.sound)
    }

    /// The sound with which the unit `unit` leaves its carrier, if it has one and it was made.
    #[must_use]
    pub fn of_launch(&self, unit: &str) -> Option<SoundId> {
        let mut launches = self.own.launches.iter();
        self.id(&launches.find(|own| own.unit == unit)?.sound)
    }

    /// The sound `id`, which is of this catalog.
    #[must_use]
    pub fn sound(&self, id: SoundId) -> &Sound {
        &self.all[id.0]
    }
}

/// Reads the clips of `entry` under `directory`.
fn read_sound(directory: &Path, entry: &EntryFile) -> Result<Sound, SoundsError> {
    let read = |file: &String| {
        let path = directory.join(file);
        Clip::read(&path)
            .map(Arc::new)
            .map_err(|source| SoundsError::Clip {
                name: entry.name.clone(),
                path,
                source,
            })
    };
    Ok(Sound {
        clips: entry.files.iter().map(read).collect::<Result<_, _>>()?,
        gain: entry.gain,
        repeat: entry.repeat.into(),
        at_once: entry.at_once,
        looped: entry.looped,
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
pub(super) mod tests {
    use super::super::clip::tests::wav;
    use super::*;

    /// Loads a catalog of `entries` beside two clips of a tenth of a second, `a.wav` and `b.wav`.
    pub fn load(voices: usize, entries: &str) -> Result<Sounds, SoundsError> {
        let root = tempfile::tempdir().unwrap();
        for directory in ["catalog", AUDIO_DIRECTORY] {
            std::fs::create_dir(root.path().join(directory)).unwrap();
        }
        for name in ["a.wav", "b.wav"] {
            let path = root.path().join(AUDIO_DIRECTORY).join(name);
            std::fs::write(path, wav(4_800, 48_000, 16)).unwrap();
        }
        let text = format!("(format_version: 1, voices: {voices}, sounds: [{entries}])");
        std::fs::write(root.path().join(SOUNDS_PATH), text).unwrap();
        Sounds::load(root.path())
    }

    #[test]
    fn the_shipped_catalog_and_all_its_clips_load() {
        let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        Sounds::load(&assets).unwrap();
    }

    #[test]
    fn a_unit_may_have_sounds_of_its_own() {
        let entry = r#"(name: "boom", files: ["a.wav"], gain: 1.0, repeat: 0.0, at_once: 1)"#;
        let own = r#"
            shots: [
                (unit: "gun", mode: Some("up"), effect: "shell", sound: "boom"),
                (unit: "bow", effect: "shell", sound: "boom"),
                (unit: "rod", effect: "shell", sound: "not made"),
            ],
            abilities: [(unit: "gun", ability: "Mend", sound: "boom")],
            launches: [(unit: "drone", sound: "boom")]"#;
        let sounds = load(8, &format!("{entry}], {}", own.trim_end_matches(']'))).unwrap();
        let boom = sounds.id("boom");
        assert!(boom.is_some());
        assert_eq!(sounds.of_shot("shell", "gun", Some("up")), boom);
        assert_eq!(sounds.of_shot("shell", "bow", None), boom);
        for (effect, unit, mode) in [
            ("shell", "gun", Some("down")),
            ("shell", "gun", None),
            ("shell", "bow", Some("up")),
            ("arrow", "bow", None),
            ("shell", "rod", None),
        ] {
            assert_eq!(sounds.of_shot(effect, unit, mode), None);
        }
        assert_eq!(sounds.of_ability("gun", "Mend"), boom);
        assert_eq!(sounds.of_ability("bow", "Mend"), None);
        assert_eq!(sounds.of_launch("drone"), boom);
        assert_eq!(sounds.of_launch("gun"), None);
    }

    #[test]
    fn a_sound_is_found_by_its_name_and_one_nobody_made_is_none() {
        let sounds = load(
            8,
            r#"(name: "hum", files: ["a.wav", "b.wav"], gain: 0.5, repeat: 0.1, at_once: 2, loop: true)"#,
        )
        .unwrap();
        let hum = sounds.sound(sounds.id("hum").unwrap());
        assert_eq!((hum.clips.len(), hum.at_once, hum.looped), (2, 2, true));
        assert_eq!(sounds.id("bang"), None);
        assert!(load(8, "").unwrap().is_empty());
    }

    #[test]
    fn what_is_wrong_with_a_catalog_is_an_error() {
        let entry = |name: &str, file: &str, numbers: &str| {
            format!(r#"(name: "{name}", files: [{file}], {numbers}),"#)
        };
        let fine = "gain: 1.0, repeat: 0.0, at_once: 1";
        let good = entry("x", r#""a.wav""#, fine);
        assert!(load(8, &good).is_ok());
        assert!(matches!(load(0, &good), Err(SoundsError::Voices(0))));
        assert!(matches!(load(65, &good), Err(SoundsError::Voices(65))));
        let twice = good.repeat(2);
        assert!(matches!(load(8, &twice), Err(SoundsError::Twice(_))));
        for file in ["gone.wav", "gone.ogg", "a.mp3"] {
            let missing = load(8, &entry("x", &format!("{file:?}"), fine));
            assert!(matches!(missing, Err(SoundsError::Clip { .. })), "{file}");
        }
        for (file, numbers) in [
            ("", fine),
            (r#""../audio/a.wav""#, fine),
            (r#""/a.wav""#, fine),
            (r#""a.wav""#, "gain: 0.0, repeat: 0.0, at_once: 1"),
            (r#""a.wav""#, "gain: NaN, repeat: 0.0, at_once: 1"),
            (r#""a.wav""#, "gain: 1.0, repeat: -1.0, at_once: 1"),
            (r#""a.wav""#, "gain: 1.0, repeat: inf, at_once: 1"),
            (r#""a.wav""#, "gain: 1.0, repeat: 0.0, at_once: 0"),
        ] {
            let refused = load(8, &entry("x", file, numbers));
            assert!(
                matches!(refused, Err(SoundsError::Entry { .. })),
                "{file} {numbers}"
            );
        }
        let unknown = entry("x", r#""a.wav""#, &format!("{fine}, pitch: 1.0"));
        assert!(matches!(load(8, &unknown), Err(SoundsError::Parse(_))));
    }
}
