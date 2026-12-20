//! Where a baked state's clip and plate set live in the media repository (plan
//! `docs/plans/2026-12-09-grey-backdrop-ml-matting.md`, Amendment 7 §A7.4 and §A7.5 (1)).
//!
//! # Responsibility
//! - [`MediaReference`] is a state's `media` field in a provenance record: the media
//!   repository commit that holds the clip and the plate set, their paths relative to the
//!   repository's root, and the SHA-256 of the plate set's `plates.ron`.
//! - [`MediaSource`] is the baker's `--media-source <ROOT>=<COMMIT>`: a checkout of the media
//!   repository and the commit it is said to hold. It turns the clip and plate-set paths of a
//!   bake into a [`MediaReference`], and a reframed mode's start picture into its recorded
//!   path, refusing a path outside the checkout.
//! - [`MediaRepository`] is `assets/media/media_repository.ron`, the one repository every
//!   reference points into. The URL is data, so no Rust names it.
//! - [`reference_problem`] is the well-formedness check of a reference that every audit runs
//!   without the media (§A7.5 (1)); `verify-media` checks the contents.
//!
//! # How it fits
//! `provenance` writes a reference for every state of a bake given `--media-source`, and its
//! audit calls [`reference_problem`] instead of hashing the clip in the bundle's `videos`
//! directory. `rebake` and `media_verify` read the clip and the plate set back through
//! [`resolve`].
//!
//! # Invariants
//! - The baker never runs git: a commit is recorded as given, and `verify-media` checks what
//!   the commit holds.
//! - A recorded path is relative, uses `/` and holds only normal components, so it can never
//!   name a file outside the checkout it is resolved in.

use super::{canonical, file_sha256, ProvenanceError, StateProvenance};
use crate::manifest::SliceKey;
use crate::plates::record::PLATE_RECORD_FILE;
use crate::StateMatte;
use serde::{Deserialize, Serialize};
use std::path::{Component, Path, PathBuf};

/// The media repository file's path relative to the asset root.
pub const MEDIA_REPOSITORY_FILE: &str = "media/media_repository.ron";

/// Number of hex digits of a full git commit hash.
const COMMIT_DIGITS: usize = 40;

/// Number of hex digits of a SHA-256.
const SHA256_DIGITS: usize = 64;

/// Where one state's clip and plate set are in the media repository.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MediaReference {
    /// The media repository commit that holds both files, 40 lowercase hex digits.
    pub commit: String,
    /// The clip's path relative to the repository root, `/`-separated (for example
    /// `raw/videos_g3/<slug>_<state>.mp4`).
    pub clip: String,
    /// The plate-set directory relative to the repository root
    /// (`plates/<generation>/<clip stem>/<plate-set id>`), for a plated state only.
    pub plates: Option<String>,
    /// SHA-256 of that set's `plates.ron`, lowercase hex, with `plates`: it pins the tool's
    /// parameters, the host, the seed and every plate's hash.
    pub plates_record_sha256: Option<String>,
}

/// A checkout of the media repository and the commit it holds (`--media-source ROOT=COMMIT`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaSource {
    /// The checkout's root, canonical.
    root: PathBuf,
    /// The commit recorded in every reference.
    commit: String,
}

impl MediaSource {
    /// A source at the checkout `root` holding `commit`.
    ///
    /// # Errors
    /// [`ProvenanceError::MediaSourceInvalid`] when `commit` is not 40 lowercase hex digits,
    /// [`ProvenanceError::Io`] when `root` cannot be resolved.
    pub fn new(root: &Path, commit: &str) -> Result<Self, ProvenanceError> {
        if !is_lower_hex(commit, COMMIT_DIGITS) {
            return Err(ProvenanceError::MediaSourceInvalid {
                value: format!("{}={commit}", root.display()),
                reason: "the commit is not 40 lowercase hex digits".into(),
            });
        }
        Ok(Self {
            root: canonical(root)?,
            commit: commit.to_string(),
        })
    }

    /// Parses `ROOT=COMMIT`, splitting at the last `=` (a commit holds none).
    ///
    /// # Errors
    /// [`ProvenanceError::MediaSourceInvalid`] for another shape, and the errors of
    /// [`MediaSource::new`].
    pub fn parse(value: &str) -> Result<Self, ProvenanceError> {
        let (root, commit) = value
            .rsplit_once('=')
            .filter(|(root, _)| !root.is_empty())
            .ok_or_else(|| ProvenanceError::MediaSourceInvalid {
                value: value.to_string(),
                reason: "expected ROOT=COMMIT".into(),
            })?;
        Self::new(Path::new(root), commit)
    }

    /// The checkout's root, canonical.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The commit recorded in every reference.
    #[must_use]
    pub fn commit(&self) -> &str {
        &self.commit
    }

    /// The reference of slice `slot`, whose clip is `clip` and, for a plated slice, whose plate
    /// set is the directory `plates`. The plate set's `plates.ron` is hashed.
    ///
    /// # Errors
    /// [`ProvenanceError::MediaPathOutside`] for a clip or plate set that is not inside the
    /// checkout; [`ProvenanceError::Io`] when a path cannot be resolved or `plates.ron` read.
    pub fn reference(
        &self,
        slot: SliceKey,
        clip: &Path,
        plates: Option<&Path>,
    ) -> Result<MediaReference, ProvenanceError> {
        let clip = self.relative(slot, clip)?;
        let (plates, plates_record_sha256) = match plates {
            Some(dir) => (
                Some(self.relative(slot, dir)?),
                Some(file_sha256(&dir.join(PLATE_RECORD_FILE))?),
            ),
            None => (None, None),
        };
        Ok(MediaReference {
            commit: self.commit.clone(),
            clip,
            plates,
            plates_record_sha256,
        })
    }

    /// The path of a reframed mode's start picture `picture` relative to the root,
    /// `/`-separated, as [`crate::provenance::ReframeRecord::picture`] records it (plan
    /// `2026-12-17-mode-handin-v2.md`, D-7).
    ///
    /// # Errors
    /// [`ProvenanceError::MediaPictureOutside`] for a picture that is not inside the checkout;
    /// [`ProvenanceError::Io`] when it cannot be resolved.
    pub fn picture(&self, picture: &Path) -> Result<String, ProvenanceError> {
        self.relative_with(picture, || ProvenanceError::MediaPictureOutside {
            path: picture.to_path_buf(),
            root: self.root.clone(),
        })
    }

    /// `path` relative to the root, `/`-separated.
    fn relative(&self, slot: SliceKey, path: &Path) -> Result<String, ProvenanceError> {
        self.relative_with(path, || ProvenanceError::MediaPathOutside {
            slot,
            path: path.to_path_buf(),
            root: self.root.clone(),
        })
    }

    /// `path` relative to the root, `/`-separated; `outside()` when it is not inside.
    fn relative_with(
        &self,
        path: &Path,
        outside: impl Fn() -> ProvenanceError,
    ) -> Result<String, ProvenanceError> {
        let resolved = canonical(path)?;
        let inner = resolved.strip_prefix(&self.root).map_err(|_| outside())?;
        let parts = inner
            .components()
            .map(|component| match component {
                Component::Normal(part) => part.to_str().ok_or_else(&outside),
                _ => Err(outside()),
            })
            .collect::<Result<Vec<&str>, _>>()?;
        if parts.is_empty() {
            return Err(outside());
        }
        Ok(parts.join("/"))
    }
}

/// `relative` inside `root`: `None` unless `relative` is a non-empty `/`-separated path of
/// normal components, so the result can never leave `root`.
#[must_use]
pub fn resolve(root: &Path, relative: &str) -> Option<PathBuf> {
    normal_parts(relative).map(|parts| parts.iter().fold(root.to_path_buf(), |p, s| p.join(s)))
}

/// The parts of a `/`-separated relative path of normal components, or `None`.
fn normal_parts(relative: &str) -> Option<Vec<&str>> {
    let parts: Vec<&str> = relative.split('/').collect();
    let normal = parts.iter().all(|part| {
        let mut components = Path::new(part).components();
        matches!(
            (components.next(), components.next()),
            (Some(Component::Normal(_)), None)
        ) && !part.contains('\\')
    });
    (normal && !parts.is_empty()).then_some(parts)
}

/// Whether `text` is `digits` lowercase hex digits.
fn is_lower_hex(text: &str, digits: usize) -> bool {
    text.len() == digits
        && text
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

/// Why `record`'s `media` reference is malformed, or `None` when it is well formed or absent
/// (plan Amendment 7 §A7.5 (1)): the commit is 40 lowercase hex digits; the clip is a relative
/// path of normal components whose file name is the record's clip; `plates` is present exactly
/// when the matte is `Plates`, and is then `plates/<generation>/<clip stem>/<plate_set_id>`,
/// where `<generation>` is the origin's style generation; `plates_record_sha256` is 64
/// lowercase hex digits, present with `plates`. Without a declared media repository
/// (`repository_declared` false) no reference is well formed.
#[must_use]
pub fn reference_problem(record: &StateProvenance, repository_declared: bool) -> Option<String> {
    let media = record.media.as_ref()?;
    if !repository_declared {
        return Some(format!(
            "no media repository is declared ({MEDIA_REPOSITORY_FILE})"
        ));
    }
    if !is_lower_hex(&media.commit, COMMIT_DIGITS) {
        return Some(format!(
            "commit '{}' is not 40 lowercase hex digits",
            media.commit
        ));
    }
    match normal_parts(&media.clip) {
        Some(parts) if parts.last() == Some(&record.clip.as_str()) => {}
        _ => {
            return Some(format!(
                "clip '{}' is not a relative path ending in '{}'",
                media.clip, record.clip
            ))
        }
    }
    plates_problem(record, media)
}

/// The `plates` part of [`reference_problem`].
fn plates_problem(record: &StateProvenance, media: &MediaReference) -> Option<String> {
    let plate_set_id = match &record.matte {
        Some(StateMatte::Plates { plate_set_id, .. }) => Some(plate_set_id),
        _ => None,
    };
    match (plate_set_id, &media.plates, &media.plates_record_sha256) {
        (None, None, None) => None,
        (None, _, _) => Some("plates are named, but the state was not baked from plates".into()),
        (Some(_), None, _) => Some("the state was baked from plates, but none are named".into()),
        (Some(_), Some(_), None) => Some("plates_record_sha256 is missing".into()),
        (Some(id), Some(plates), Some(sha256)) => {
            let Some(generation) = record.origin.style_version() else {
                return Some("the clip's origin names no style generation".into());
            };
            let stem = Path::new(&record.clip)
                .file_stem()
                .and_then(|stem| stem.to_str())
                .unwrap_or_default();
            let expected = format!("plates/{generation}/{stem}/{id}");
            if *plates != expected {
                Some(format!("plates '{plates}' is not '{expected}'"))
            } else if !is_lower_hex(sha256, SHA256_DIGITS) {
                Some(format!(
                    "plates_record_sha256 '{sha256}' is not 64 lowercase hex digits"
                ))
            } else {
                None
            }
        }
    }
}

/// `assets/media/media_repository.ron`: the one media repository every reference points into.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MediaRepository {
    /// The repository's public URL, `https://github.com/<owner>/<name>`.
    pub url: String,
}

impl MediaRepository {
    /// Reads and checks `<assets>/media/media_repository.ron`.
    ///
    /// # Errors
    /// [`ProvenanceError::Io`], [`ProvenanceError::Parse`], or
    /// [`ProvenanceError::MediaRepositoryInvalid`] for a URL of another shape.
    pub fn load(assets_root: &Path) -> Result<Self, ProvenanceError> {
        let path = assets_root.join(MEDIA_REPOSITORY_FILE);
        let text = std::fs::read_to_string(&path).map_err(|source| ProvenanceError::Io {
            path: path.clone(),
            source,
        })?;
        let repository: Self = ron::from_str(&text).map_err(|source| ProvenanceError::Parse {
            path: path.clone(),
            source,
        })?;
        repository
            .check()
            .map_err(|reason| ProvenanceError::MediaRepositoryInvalid { path, reason })?;
        Ok(repository)
    }

    /// `Err` naming the problem unless the URL is `https://github.com/<owner>/<name>` with
    /// names of ASCII letters, digits, `-`, `_` and `.`.
    fn check(&self) -> Result<(), String> {
        let path = self
            .url
            .strip_prefix("https://github.com/")
            .ok_or_else(|| format!("'{}' is not an https://github.com/ URL", self.url))?;
        let parts: Vec<&str> = path.split('/').collect();
        let named = |part: &&str| {
            !part.is_empty()
                && !part.starts_with('.')
                && part
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"-_.".contains(&byte))
        };
        if parts.len() == 2
            && parts.iter().all(named)
            && !path.to_ascii_lowercase().ends_with(".git")
        {
            Ok(())
        } else {
            Err(format!(
                "'{}' is not https://github.com/<owner>/<name>",
                self.url
            ))
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn a_path_outside_the_root_is_refused_and_one_inside_is_relative() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("media");
        std::fs::create_dir_all(root.join("raw/videos_g3")).unwrap();
        let clip = root.join("raw/videos_g3/a_idle.mp4");
        std::fs::write(&clip, b"clip").unwrap();
        let outside = dir.path().join("a_idle.mp4");
        std::fs::write(&outside, b"clip").unwrap();
        let source = MediaSource::new(&root, &"a".repeat(40)).unwrap();
        let slot = SliceKey::Action(sim_types::AnimState::Idle);
        let reference = source.reference(slot, &clip, None).unwrap();
        assert_eq!(reference.clip, "raw/videos_g3/a_idle.mp4");
        assert_eq!(reference.plates, None);
        assert!(matches!(
            source.reference(slot, &outside, None),
            Err(ProvenanceError::MediaPathOutside { .. })
        ));
        assert!(matches!(
            source.reference(slot, &root, None),
            Err(ProvenanceError::MediaPathOutside { .. })
        ));
    }

    #[test]
    fn a_media_source_needs_a_full_lowercase_commit() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().display().to_string();
        assert!(MediaSource::parse(&format!("{root}={}", "a".repeat(40))).is_ok());
        for bad in [
            format!("{root}={}", "A".repeat(40)),
            format!("{root}={}", "a".repeat(39)),
            format!("={}", "a".repeat(40)),
            root.clone(),
        ] {
            assert!(
                matches!(
                    MediaSource::parse(&bad),
                    Err(ProvenanceError::MediaSourceInvalid { .. })
                ),
                "{bad}"
            );
        }
    }

    #[test]
    fn resolve_refuses_every_path_that_could_leave_the_root() {
        let root = Path::new("/checkout");
        assert_eq!(
            resolve(root, "raw/videos_g3/a.mp4"),
            Some(PathBuf::from("/checkout/raw/videos_g3/a.mp4"))
        );
        for bad in [
            "",
            "/raw/a.mp4",
            "raw/../a.mp4",
            "./a.mp4",
            "raw//a.mp4",
            "a\\b",
        ] {
            assert_eq!(resolve(root, bad), None, "{bad:?}");
        }
    }

    #[test]
    fn only_a_github_repository_url_is_a_media_repository() {
        let ok = MediaRepository {
            url: "https://github.com/owner/some-media.repo".into(),
        };
        assert!(ok.check().is_ok());
        for bad in [
            "http://github.com/owner/name",
            "https://gitlab.com/owner/name",
            "https://github.com/owner",
            "https://github.com/owner/name/",
            "https://github.com/owner/name.git",
            "https://github.com/owner/../name",
        ] {
            let repository = MediaRepository { url: bad.into() };
            assert!(repository.check().is_err(), "{bad}");
        }
    }
}
