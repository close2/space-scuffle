//! The sounds the game knows: `assets/catalog/sounds.ron` and the clips it names.
//!
//! # Responsibility
//! [`Sounds::load`] reads the catalog and every clip of it under `assets/audio/`. Whoever wants a
//! sound asks for it by name ([`Sounds::id`]): a battle effect by its own name in `effects.ron`, so
//! that no code names a unit. Where a unit's mode has a shot of its own sound, the catalog says so
//! ([`Sounds::of_shot`]).
//!
//! # Invariants
//! - Loaded sounds are complete: a file that is missing or no clip is an error, never a silent
//!   entry. An empty catalog is a valid one; a name that is not in it is a sound nobody made yet.
//! - Every number is within the limits the catalog's own comments give.

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use serde::Deserialize;

use super::clip::{Clip, ClipError};
use crate::parallel::{load_workers, map_in_parallel};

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
    #[error("cannot read the sound catalog {}: {source}", path.display())]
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
    /// A shot is to have a sound that is not in the catalog.
    #[error("a shot is to sound as {0:?}, which is not in the catalog")]
    Shot(String),
    /// A clip is missing or damaged.
    #[error("the sound {name:?}: {} {source}", path.display())]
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
    sounds: Vec<EntryFile>,
}

/// A shot that does not sound as its effect, as it is written.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ShotFile {
    unit: String,
    mode: String,
    effect: String,
    sound: String,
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
    /// The shots with a sound of their own, and which.
    shots: Vec<(ShotFile, SoundId)>,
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
        let mut shots = Vec::with_capacity(file.shots.len());
        for shot in file.shots {
            let Some(&sound) = names.get(&shot.sound) else {
                return Err(SoundsError::Shot(shot.sound));
            };
            shots.push((shot, sound));
        }
        let directory = assets_root.join(AUDIO_DIRECTORY);
        let sounds = map_in_parallel(file.sounds, load_workers(), |entry| {
            read_sound(&directory, &entry)
        });
        Ok(Self {
            names,
            shots,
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

    /// The sound of the shot `effect` that the unit `unit` fires with the weapon of its mode `mode`
    /// (their names in the catalogs), if that is another than the effect's own.
    #[must_use]
    pub fn of_shot(&self, effect: &str, unit: &str, mode: &str) -> Option<SoundId> {
        let mut shots = self.shots.iter();
        let found =
            shots.find(|(shot, _)| shot.effect == effect && shot.unit == unit && shot.mode == mode);
        found.map(|&(_, sound)| sound)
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
    use sim_core::catalog::RuntimeCatalogs;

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

    /// A misspelt name in `shots` would be heard as the sound of the effect, without an error.
    #[test]
    fn every_shipped_shot_with_a_sound_of_its_own_exists() {
        let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let sounds = Sounds::load(&assets).unwrap();
        let units = RuntimeCatalogs::load_from_directory(assets.join("catalog"))
            .unwrap()
            .units;
        assert!(!sounds.shots.is_empty());
        for (shot, _) in &sounds.shots {
            let unit = units.get_by_slug(&shot.unit).unwrap();
            let fired = unit.effects.weapons.iter().any(|weapon| {
                weapon.mode.as_ref() == Some(&shot.mode)
                    && weapon.travel.as_ref() == Some(&shot.effect)
            });
            assert!(fired, "{shot:?}");
        }
    }

    #[test]
    fn a_shot_of_a_mode_may_have_a_sound_of_its_own() {
        let entry = r#"(name: "boom", files: ["a.wav"], gain: 1.0, repeat: 0.0, at_once: 1)"#;
        let with = |sound: &str| {
            let shot = format!(r#"(unit: "gun", mode: "up", effect: "shell", sound: "{sound}")"#);
            load(8, &format!("{entry}], shots: [{shot}"))
        };
        let sounds = with("boom").unwrap();
        assert_eq!(sounds.of_shot("shell", "gun", "up"), sounds.id("boom"));
        for (effect, unit, mode) in [
            ("shell", "gun", "down"),
            ("shell", "bow", "up"),
            ("arrow", "gun", "up"),
        ] {
            assert_eq!(sounds.of_shot(effect, unit, mode), None);
        }
        assert!(matches!(with("bang"), Err(SoundsError::Shot(_))));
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
