//! PNG masters of flipbook atlases in the media repository (plan
//! `docs/plans/2026-12-16-flipbook-media-memory.md`, Amendment 2 §A2.6, WP-M1).
//!
//! # Responsibility
//! - [`MasterReference`] is a provenance record's optional `master` citation: the media
//!   repository commit and the path (`masters/textures/<atlas>.png`) of the atlas's PNG master.
//!   Absent means the master is still `<atlas>.png` beside the record in this repository.
//! - [`AtlasStore`] answers "where are this atlas's master and manifest" for every tool that
//!   reads a master's pixels (`encode-gpu`, the bakes' GPU encode, `matte-sheet`,
//!   `verify-media`): the textures directory, plus an optional media checkout
//!   ([`MasterCheckout`]). A master read from a checkout must hash as the record's
//!   `atlas_sha256`; a missing file or another digest is a typed [`MasterError`] naming the
//!   commit and path. Nothing falls back to another file (charter §1.2).
//! - [`store_master`] moves a freshly baked `<atlas>.png` into a checkout's `masters/textures/`
//!   (the bakes, given `--media-checkout`), and [`pin_masters`] writes the citation of each
//!   record whose master the checkout holds with the recorded digest (`masters pin`).
//! - [`master_problem`] is the form check of a citation that the offline audit runs.
//!
//! # How it fits
//! `provenance::MediaProvenance` carries the citation; `gpu_texture` and `matte_check` read
//! masters through [`AtlasStore`]; `media_verify` resolves cited masters per commit
//! ([`MasterCheckout::PerCommit`]); the CLI exposes `--media-checkout <dir>` (default
//! `$SPACE_SCUFFLE_MEDIA`, [`MEDIA_CHECKOUT_ENV`]) and `masters pin`.
//!
//! # Invariants
//! - The baker never runs git: a checkout is taken to hold the commit it is said to hold, and
//!   `verify-media` (which checks out each cited commit itself) proves it.
//! - A cited path is always [`master_path_of`] of the record's own name; an interim
//!   placeholder's record cites none (its master is its donor's, which its donor's record
//!   cites).
//! - Pinning is all or nothing: a refused record leaves every file as it was.

use crate::provenance::{file_sha256, provenance_path, resolve, MediaProvenance, ProvenanceError};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// The directory of the masters inside the media repository.
pub const MASTERS_DIR: &str = "masters/textures";

/// The environment variable that names the default media checkout (`--media-checkout`).
pub const MEDIA_CHECKOUT_ENV: &str = "SPACE_SCUFFLE_MEDIA";

/// Number of hex digits of a full git commit hash.
const COMMIT_DIGITS: usize = 40;

/// Where an atlas's PNG master is in the media repository.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MasterReference {
    /// The media repository commit that holds the master, 40 lowercase hex digits; an ancestor
    /// of the repository's `main` (checked by `verify-media`).
    pub commit: String,
    /// The master's path relative to the repository root, always
    /// `masters/textures/<atlas>.png` ([`master_path_of`]).
    pub path: String,
}

/// The path of `atlas`'s master in the media repository, `masters/textures/<atlas>.png`.
#[must_use]
pub fn master_path_of(atlas: &str) -> String {
    format!("{MASTERS_DIR}/{atlas}.png")
}

/// Failures to find, check, move or pin a master.
#[derive(Debug, thiserror::Error)]
pub enum MasterError {
    /// The record cites a master, but no media checkout was given.
    #[error(
        "the master of '{atlas}' is {path} at media commit {commit}; give --media-checkout <dir> (or ${MEDIA_CHECKOUT_ENV}) with a checkout of that commit"
    )]
    CheckoutRequired {
        /// The atlas.
        atlas: String,
        /// The cited commit.
        commit: String,
        /// The cited path.
        path: String,
    },
    /// The master file is not where it must be.
    #[error("the master of '{atlas}' ({path} at media commit {commit}) is missing: no file '{}'", file.display())]
    Missing {
        /// The atlas.
        atlas: String,
        /// The commit the checkout is taken to hold (`uncommitted` for a master baked into a
        /// checkout and not yet pinned; `none` for one looked for in the textures directory).
        commit: String,
        /// The path in the media repository, or the file name in the textures directory.
        path: String,
        /// The file looked for.
        file: PathBuf,
    },
    /// The master file's SHA-256 is not the record's `atlas_sha256`.
    #[error(
        "the master of '{atlas}' ({path} at media commit {commit}) hashes {actual}, the record's atlas_sha256 is {recorded}; is the checkout at that commit?"
    )]
    Digest {
        /// The atlas.
        atlas: String,
        /// The cited (or assumed) commit.
        commit: String,
        /// The path in the media repository.
        path: String,
        /// SHA-256 of the file found.
        actual: String,
        /// The record's `atlas_sha256`.
        recorded: String,
    },
    /// A citation is malformed (see [`master_problem`]).
    #[error("the master citation of '{atlas}' is malformed: {reason}")]
    Citation {
        /// The atlas.
        atlas: String,
        /// What is wrong.
        reason: String,
    },
    /// `masters pin --commit` was given something other than 40 lowercase hex digits.
    #[error("'{commit}' is not a full commit (40 lowercase hex digits)")]
    Commit {
        /// The value given.
        commit: String,
    },
    /// An atlas asked for has no record, or only an interim placeholder's.
    #[error("no pinnable provenance record in '{}' for {names:?} (an interim placeholder's master is its donor's)", dir.display())]
    NotFound {
        /// The textures directory.
        dir: PathBuf,
        /// The names asked for.
        names: Vec<String>,
    },
    /// `masters pin` refused: some masters are missing or differ at that commit.
    #[error("masters pin --commit {commit} refused; nothing was written:\n{}", failures.join("\n"))]
    PinRefused {
        /// The commit.
        commit: String,
        /// One line per refused record.
        failures: Vec<String>,
    },
    /// A record could not be read or written.
    #[error(transparent)]
    Provenance(#[from] ProvenanceError),
    /// A file or directory could not be read, written or moved.
    #[error("cannot access '{}': {source}", path.display())]
    Io {
        /// The path.
        path: PathBuf,
        /// The I/O error.
        #[source]
        source: std::io::Error,
    },
}

/// A media checkout that masters are read from.
#[derive(Debug, Clone, Copy)]
pub enum MasterCheckout<'a> {
    /// One checkout of the media repository (`--media-checkout <dir>`), taken to hold the
    /// commit each citation names; a freshly baked, unpinned master is found at
    /// `<dir>/masters/textures/<atlas>.png`.
    Single(&'a Path),
    /// `<dir>/<commit>/` holds a checkout of each cited commit (`verify-media`); a cited master
    /// is always read there, even when a PNG is also in the textures directory.
    PerCommit(&'a Path),
}

/// Where the masters and manifests of a directory's atlases are: the textures directory and,
/// optionally, a media checkout. See the module docs.
#[derive(Debug, Clone, Copy)]
pub struct AtlasStore<'a> {
    /// The directory of the manifests, records and GPU files (and of uncommitted-away masters).
    pub textures: &'a Path,
    /// The media checkout, if any.
    pub checkout: Option<MasterCheckout<'a>>,
}

impl<'a> From<&'a Path> for AtlasStore<'a> {
    fn from(textures: &'a Path) -> Self {
        Self {
            textures,
            checkout: None,
        }
    }
}

impl<'a> From<&'a PathBuf> for AtlasStore<'a> {
    fn from(textures: &'a PathBuf) -> Self {
        Self::from(textures.as_path())
    }
}

impl<'a> AtlasStore<'a> {
    /// The textures directory with `checkout` (a `--media-checkout` directory) as a
    /// [`MasterCheckout::Single`], if given.
    #[must_use]
    pub fn with_checkout(textures: &'a Path, checkout: Option<&'a Path>) -> Self {
        Self {
            textures,
            checkout: checkout.map(MasterCheckout::Single),
        }
    }

    /// `<textures>/<atlas>.flipbook.ron`.
    #[must_use]
    pub fn manifest(&self, atlas: &str) -> PathBuf {
        self.textures.join(format!("{atlas}.flipbook.ron"))
    }

    /// The PNG master of `atlas`:
    /// - with [`MasterCheckout::PerCommit`], a cited master is `<dir>/<commit>/<path>`;
    /// - otherwise `<textures>/<atlas>.png` when that file exists;
    /// - else a cited master is `<dir>/<path>` of the [`MasterCheckout::Single`] checkout,
    ///   and an uncited one `<dir>/masters/textures/<atlas>.png` there.
    ///
    /// A master read from a checkout is checked against the record's `atlas_sha256`.
    ///
    /// # Errors
    /// [`MasterError::CheckoutRequired`], [`MasterError::Missing`], [`MasterError::Digest`],
    /// [`MasterError::Citation`], or a record that does not load.
    pub fn master_png(&self, atlas: &str) -> Result<PathBuf, MasterError> {
        let record = self.record(atlas)?;
        let citation = record.as_ref().and_then(|r| r.master.as_ref());
        if let (Some(MasterCheckout::PerCommit(dir)), Some(master)) = (self.checkout, citation) {
            let root = commit_root(dir, atlas, master)?;
            return checked(atlas, &root, master, record.as_ref());
        }
        let in_textures = self.textures.join(format!("{atlas}.png"));
        if in_textures.is_file() {
            return Ok(in_textures);
        }
        match (self.checkout, citation) {
            (Some(MasterCheckout::Single(dir)), Some(master)) => {
                checked(atlas, dir, master, record.as_ref())
            }
            (Some(MasterCheckout::Single(dir)), None) => {
                let uncommitted = MasterReference {
                    commit: "uncommitted".into(),
                    path: master_path_of(atlas),
                };
                checked(atlas, dir, &uncommitted, record.as_ref())
            }
            (_, Some(master)) => Err(MasterError::CheckoutRequired {
                atlas: atlas.to_string(),
                commit: master.commit.clone(),
                path: master.path.clone(),
            }),
            (_, None) => Err(MasterError::Missing {
                atlas: atlas.to_string(),
                commit: "none".into(),
                path: format!("{atlas}.png"),
                file: in_textures,
            }),
        }
    }

    /// `atlas`'s provenance record, if it has one.
    fn record(&self, atlas: &str) -> Result<Option<MediaProvenance>, MasterError> {
        let path = self.textures.join(format!("{atlas}.provenance.ron"));
        if path.is_file() {
            Ok(Some(MediaProvenance::load(&path)?))
        } else {
            Ok(None)
        }
    }
}

/// `<dir>/<commit>/`, refusing a malformed citation.
fn commit_root(dir: &Path, atlas: &str, master: &MasterReference) -> Result<PathBuf, MasterError> {
    resolve(dir, &master.commit).ok_or_else(|| MasterError::Citation {
        atlas: atlas.to_string(),
        reason: format!("commit '{}' is not a path component", master.commit),
    })
}

/// `<root>/<master.path>`, which must exist and hash as `record`'s `atlas_sha256` (when there
/// is a record).
fn checked(
    atlas: &str,
    root: &Path,
    master: &MasterReference,
    record: Option<&MediaProvenance>,
) -> Result<PathBuf, MasterError> {
    let file = resolve(root, &master.path).ok_or_else(|| MasterError::Citation {
        atlas: atlas.to_string(),
        reason: format!(
            "'{}' is not a relative path of normal components",
            master.path
        ),
    })?;
    if !file.is_file() {
        return Err(MasterError::Missing {
            atlas: atlas.to_string(),
            commit: master.commit.clone(),
            path: master.path.clone(),
            file,
        });
    }
    if let Some(record) = record {
        let actual = file_sha256(&file)?;
        if actual != record.atlas_sha256 {
            return Err(MasterError::Digest {
                atlas: atlas.to_string(),
                commit: master.commit.clone(),
                path: master.path.clone(),
                actual,
                recorded: record.atlas_sha256.clone(),
            });
        }
    }
    Ok(file)
}

/// Whether `text` is a full commit: 40 lowercase hex digits.
fn is_commit(text: &str) -> bool {
    text.len() == COMMIT_DIGITS
        && text
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

/// Why `record`'s `master` citation is malformed, or `None` when it is well formed or absent:
/// the commit is 40 lowercase hex digits, the path is [`master_path_of`] the record's name,
/// and an interim placeholder's record cites none.
#[must_use]
pub fn master_problem(record: &MediaProvenance) -> Option<String> {
    let master = record.master.as_ref()?;
    if record.placeholder.is_some() {
        return Some("an interim placeholder's record cites no master (its donor's does)".into());
    }
    if !is_commit(&master.commit) {
        return Some(format!(
            "commit '{}' is not 40 lowercase hex digits",
            master.commit
        ));
    }
    let expected = master_path_of(&record.name);
    (master.path != expected).then(|| format!("path '{}' is not '{expected}'", master.path))
}

/// Moves the freshly baked `<textures>/<atlas>.png` into `<checkout>/masters/textures/`, after
/// checking it against the record's `atlas_sha256` when the atlas has a record; returns the
/// master's new path. The file is copied beside its destination and renamed into place, then
/// the original removed, so a failure leaves the PNG where it was.
///
/// # Errors
/// [`MasterError::Missing`] when the PNG is not in the textures directory,
/// [`MasterError::Digest`] when it differs from its record, [`MasterError::Io`].
pub fn store_master(textures: &Path, checkout: &Path, atlas: &str) -> Result<PathBuf, MasterError> {
    let source = textures.join(format!("{atlas}.png"));
    let relative = master_path_of(atlas);
    if !source.is_file() {
        return Err(MasterError::Missing {
            atlas: atlas.to_string(),
            commit: "none".into(),
            path: format!("{atlas}.png"),
            file: source,
        });
    }
    let record_path = textures.join(format!("{atlas}.provenance.ron"));
    if record_path.is_file() {
        let path = record_path;
        let record = MediaProvenance::load(&path)?;
        let actual = file_sha256(&source)?;
        if actual != record.atlas_sha256 {
            return Err(MasterError::Digest {
                atlas: atlas.to_string(),
                commit: "uncommitted".into(),
                path: relative,
                actual,
                recorded: record.atlas_sha256,
            });
        }
    }
    let io = |path: &Path| {
        let path = path.to_path_buf();
        move |source| MasterError::Io { path, source }
    };
    let target = checkout.join(MASTERS_DIR).join(format!("{atlas}.png"));
    let dir = checkout.join(MASTERS_DIR);
    std::fs::create_dir_all(&dir).map_err(io(&dir))?;
    let partial = dir.join(format!(".{atlas}.png.partial"));
    std::fs::copy(&source, &partial).map_err(io(&partial))?;
    std::fs::rename(&partial, &target).map_err(io(&target))?;
    std::fs::remove_file(&source).map_err(io(&source))?;
    Ok(target)
}

/// What [`pin_masters`] did to one record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PinOutcome {
    /// The record now cites its master at the commit.
    Pinned {
        /// The atlas.
        atlas: String,
        /// The citation written.
        master: MasterReference,
    },
    /// An interim placeholder's record whose donor's record was rewritten: its
    /// `donor_provenance_sha256` now names the rewritten donor record.
    PlaceholderRefreshed {
        /// The placeholder.
        atlas: String,
        /// Its donor.
        donor: String,
    },
}

/// Every record of `textures`, sorted by name.
fn records(textures: &Path) -> Result<Vec<(PathBuf, MediaProvenance)>, MasterError> {
    let io = |source| MasterError::Io {
        path: textures.to_path_buf(),
        source,
    };
    let mut out = Vec::new();
    for entry in std::fs::read_dir(textures).map_err(io)? {
        let path = entry.map_err(io)?.path();
        let is_record = path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.ends_with(".provenance.ron"));
        if is_record {
            let record = MediaProvenance::load(&path)?;
            out.push((path, record));
        }
    }
    out.sort_by(|a, b| a.1.name.cmp(&b.1.name));
    Ok(out)
}

/// `masters pin --commit <commit>`: writes `master: (commit, path)` into every record of
/// `textures` that `wanted` names (all records without a citation when `wanted` is empty) whose
/// master `<checkout>/masters/textures/<atlas>.png` hashes as its `atlas_sha256`. The checkout
/// is taken to hold `commit` (the baker never runs git; `verify-media` checks it). Interim
/// placeholders are never pinned, but a placeholder whose donor's record is rewritten gets that
/// record's new SHA-256 as its `donor_provenance_sha256`.
///
/// # Errors
/// [`MasterError::Commit`] for a malformed commit; [`MasterError::NotFound`] for a wanted name
/// without a pinnable record; [`MasterError::PinRefused`], writing nothing, when any master is
/// missing or differs; [`MasterError::Provenance`] or [`MasterError::Io`].
pub fn pin_masters(
    textures: &Path,
    checkout: &Path,
    commit: &str,
    wanted: &[String],
) -> Result<Vec<PinOutcome>, MasterError> {
    if !is_commit(commit) {
        return Err(MasterError::Commit {
            commit: commit.to_string(),
        });
    }
    let all = records(textures)?;
    let pinnable = |record: &MediaProvenance| record.placeholder.is_none();
    let known: BTreeSet<&str> = all
        .iter()
        .filter(|(_, r)| pinnable(r))
        .map(|(_, r)| r.name.as_str())
        .collect();
    let unknown: Vec<String> = wanted
        .iter()
        .filter(|name| !known.contains(name.as_str()))
        .cloned()
        .collect();
    if !unknown.is_empty() {
        return Err(MasterError::NotFound {
            dir: textures.to_path_buf(),
            names: unknown,
        });
    }
    let targets: Vec<&(PathBuf, MediaProvenance)> = all
        .iter()
        .filter(|(_, r)| {
            pinnable(r)
                && if wanted.is_empty() {
                    r.master.is_none()
                } else {
                    wanted.contains(&r.name)
                }
        })
        .collect();
    let mut failures = Vec::new();
    for (_, record) in &targets {
        let master = MasterReference {
            commit: commit.to_string(),
            path: master_path_of(&record.name),
        };
        if let Err(error) = checked(&record.name, checkout, &master, Some(record)) {
            failures.push(error.to_string());
        }
    }
    if !failures.is_empty() {
        return Err(MasterError::PinRefused {
            commit: commit.to_string(),
            failures,
        });
    }
    let mut outcomes = Vec::new();
    let mut rewritten = BTreeSet::new();
    for (path, record) in targets {
        let master = MasterReference {
            commit: commit.to_string(),
            path: master_path_of(&record.name),
        };
        if record.master.as_ref() == Some(&master) {
            continue;
        }
        let mut pinned = record.clone();
        pinned.master = Some(master.clone());
        pinned.save(path)?;
        rewritten.insert(record.name.clone());
        outcomes.push(PinOutcome::Pinned {
            atlas: record.name.clone(),
            master,
        });
    }
    outcomes.extend(refresh_placeholders(textures, &all, &rewritten)?);
    Ok(outcomes)
}

/// Rewrites `donor_provenance_sha256` of every placeholder record among `all` whose donor is in
/// `rewritten`.
fn refresh_placeholders(
    textures: &Path,
    all: &[(PathBuf, MediaProvenance)],
    rewritten: &BTreeSet<String>,
) -> Result<Vec<PinOutcome>, MasterError> {
    let mut outcomes = Vec::new();
    for (path, record) in all {
        let Some(placeholder) = &record.placeholder else {
            continue;
        };
        if !rewritten.contains(&placeholder.donor) {
            continue;
        }
        let donor_record = provenance_path(textures, &placeholder.donor)?;
        let mut refreshed = record.clone();
        if let Some(p) = refreshed.placeholder.as_mut() {
            p.donor_provenance_sha256 = file_sha256(&donor_record)?;
        }
        refreshed.save(path)?;
        outcomes.push(PinOutcome::PlaceholderRefreshed {
            atlas: record.name.clone(),
            donor: placeholder.donor.clone(),
        });
    }
    Ok(outcomes)
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use crate::provenance::{BakeParameters, PlaceholderRecord};
    use std::collections::BTreeMap;

    const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";

    fn sha(bytes: &[u8]) -> String {
        crate::ledger::sha256_hex(bytes)
    }

    fn record(name: &str, master_bytes: &[u8]) -> MediaProvenance {
        MediaProvenance {
            format_version: crate::provenance::PROVENANCE_FORMAT_VERSION,
            name: name.into(),
            atlas_sha256: sha(master_bytes),
            manifest_sha256: "0".repeat(64),
            master: None,
            bake: BakeParameters {
                frame_size: 8,
                fps: 15,
                max_frames_per_state: 2,
                ffmpeg_version: "ffmpeg version probe".into(),
                framing: crate::framing::BakeFraming::default(),
                reframe: None,
            },
            states: BTreeMap::new(),
            morphs: BTreeMap::new(),
            damaged: BTreeMap::new(),
            placeholder: None,
        }
    }

    struct Dirs {
        _dir: tempfile::TempDir,
        textures: PathBuf,
        checkout: PathBuf,
    }

    fn dirs() -> Dirs {
        let dir = tempfile::tempdir().expect("tempdir");
        let textures = dir.path().join("textures");
        let checkout = dir.path().join("media");
        std::fs::create_dir_all(&textures).expect("textures");
        std::fs::create_dir_all(checkout.join(MASTERS_DIR)).expect("masters");
        Dirs {
            _dir: dir,
            textures,
            checkout,
        }
    }

    fn save(dirs: &Dirs, record: &MediaProvenance) {
        record
            .save(
                &dirs
                    .textures
                    .join(format!("{}.provenance.ron", record.name)),
            )
            .expect("save");
    }

    fn load(dirs: &Dirs, name: &str) -> MediaProvenance {
        MediaProvenance::load(&dirs.textures.join(format!("{name}.provenance.ron"))).expect("load")
    }

    #[test]
    fn the_master_path_is_under_masters_textures() {
        assert_eq!(
            master_path_of("rhino.damaged"),
            "masters/textures/rhino.damaged.png"
        );
    }

    #[test]
    fn a_citation_must_name_a_full_commit_and_its_own_path() {
        let mut r = record("a", b"png");
        assert_eq!(master_problem(&r), None);
        r.master = Some(MasterReference {
            commit: COMMIT.into(),
            path: master_path_of("a"),
        });
        assert_eq!(master_problem(&r), None);
        r.master = Some(MasterReference {
            commit: "ABC".into(),
            path: master_path_of("a"),
        });
        assert!(master_problem(&r).is_some_and(|p| p.contains("40 lowercase hex")));
        r.master = Some(MasterReference {
            commit: COMMIT.into(),
            path: master_path_of("b"),
        });
        assert!(master_problem(&r).is_some_and(|p| p.contains("is not 'masters/textures/a.png'")));
        r.master = Some(MasterReference {
            commit: COMMIT.into(),
            path: master_path_of("a"),
        });
        r.placeholder = Some(PlaceholderRecord {
            donor: "b".into(),
            donor_atlas_sha256: String::new(),
            donor_manifest_sha256: String::new(),
            donor_provenance_sha256: String::new(),
            authority: "Q".into(),
        });
        assert!(master_problem(&r).is_some_and(|p| p.contains("placeholder")));
    }

    #[test]
    fn a_png_in_the_textures_directory_is_the_master_unless_verifying_per_commit() {
        let d = dirs();
        std::fs::write(d.textures.join("a.png"), b"here").expect("png");
        let mut r = record("a", b"here");
        r.master = Some(MasterReference {
            commit: COMMIT.into(),
            path: master_path_of("a"),
        });
        save(&d, &r);
        let local = AtlasStore::from(d.textures.as_path());
        assert_eq!(
            local.master_png("a").expect("found"),
            d.textures.join("a.png")
        );
        let commits = d.checkout.join("commits");
        let per_commit = AtlasStore {
            textures: &d.textures,
            checkout: Some(MasterCheckout::PerCommit(&commits)),
        };
        assert!(matches!(
            per_commit.master_png("a"),
            Err(MasterError::Missing { ref commit, .. }) if commit == COMMIT
        ));
        let at = commits.join(COMMIT).join(MASTERS_DIR);
        std::fs::create_dir_all(&at).expect("dir");
        std::fs::write(at.join("a.png"), b"here").expect("png");
        assert_eq!(per_commit.master_png("a").expect("found"), at.join("a.png"));
        std::fs::write(at.join("a.png"), b"else").expect("png");
        assert!(matches!(
            per_commit.master_png("a"),
            Err(MasterError::Digest { .. })
        ));
    }

    #[test]
    fn a_cited_master_needs_a_checkout_with_the_recorded_digest() {
        let d = dirs();
        let mut r = record("a", b"master");
        r.master = Some(MasterReference {
            commit: COMMIT.into(),
            path: master_path_of("a"),
        });
        save(&d, &r);
        let error = AtlasStore::from(d.textures.as_path())
            .master_png("a")
            .expect_err("no checkout");
        assert!(matches!(error, MasterError::CheckoutRequired { .. }));
        assert!(error.to_string().contains(COMMIT), "{error}");
        assert!(
            error.to_string().contains("masters/textures/a.png"),
            "{error}"
        );
        let store = AtlasStore::with_checkout(&d.textures, Some(&d.checkout));
        assert!(matches!(
            store.master_png("a"),
            Err(MasterError::Missing { .. })
        ));
        let file = d.checkout.join(MASTERS_DIR).join("a.png");
        std::fs::write(&file, b"stale").expect("png");
        let error = store.master_png("a").expect_err("stale");
        assert!(matches!(error, MasterError::Digest { .. }));
        assert!(error.to_string().contains(COMMIT), "{error}");
        std::fs::write(&file, b"master").expect("png");
        assert_eq!(store.master_png("a").expect("found"), file);
    }

    #[test]
    fn an_uncited_master_is_found_in_the_checkout_after_a_bake_moved_it() {
        let d = dirs();
        std::fs::write(d.textures.join("a.png"), b"baked").expect("png");
        save(&d, &record("a", b"baked"));
        let moved = store_master(&d.textures, &d.checkout, "a").expect("moved");
        assert_eq!(moved, d.checkout.join("masters/textures/a.png"));
        assert!(!d.textures.join("a.png").exists());
        assert_eq!(std::fs::read(&moved).expect("read"), b"baked");
        let store = AtlasStore::with_checkout(&d.textures, Some(&d.checkout));
        assert_eq!(store.master_png("a").expect("found"), moved);
        assert!(matches!(
            AtlasStore::from(d.textures.as_path()).master_png("a"),
            Err(MasterError::Missing { .. })
        ));
    }

    #[test]
    fn a_master_that_differs_from_its_record_is_not_moved() {
        let d = dirs();
        std::fs::write(d.textures.join("a.png"), b"other").expect("png");
        save(&d, &record("a", b"baked"));
        assert!(matches!(
            store_master(&d.textures, &d.checkout, "a"),
            Err(MasterError::Digest { .. })
        ));
        assert!(d.textures.join("a.png").is_file());
    }

    #[test]
    fn pinning_is_all_or_nothing_and_refreshes_placeholders() {
        let d = dirs();
        save(&d, &record("a", b"aa"));
        save(&d, &record("b", b"bb"));
        let mut p = record("p", b"aa");
        p.placeholder = Some(PlaceholderRecord {
            donor: "a".into(),
            donor_atlas_sha256: sha(b"aa"),
            donor_manifest_sha256: String::new(),
            donor_provenance_sha256: "stale".into(),
            authority: "Q".into(),
        });
        save(&d, &p);
        let masters = d.checkout.join(MASTERS_DIR);
        std::fs::write(masters.join("a.png"), b"aa").expect("png");
        let before = std::fs::read(d.textures.join("a.provenance.ron")).expect("read");
        let error = pin_masters(&d.textures, &d.checkout, COMMIT, &[]).expect_err("b missing");
        assert!(
            matches!(error, MasterError::PinRefused { ref failures, .. } if failures.len() == 1)
        );
        assert_eq!(
            std::fs::read(d.textures.join("a.provenance.ron")).expect("read"),
            before
        );
        assert!(matches!(
            pin_masters(&d.textures, &d.checkout, "nothex", &[]),
            Err(MasterError::Commit { .. })
        ));
        assert!(matches!(
            pin_masters(&d.textures, &d.checkout, COMMIT, &["p".into()]),
            Err(MasterError::NotFound { .. })
        ));

        let outcomes = pin_masters(&d.textures, &d.checkout, COMMIT, &["a".into()]).expect("pin a");
        assert_eq!(outcomes.len(), 2, "{outcomes:?}");
        assert_eq!(
            load(&d, "a").master,
            Some(MasterReference {
                commit: COMMIT.into(),
                path: "masters/textures/a.png".into(),
            })
        );
        assert_eq!(load(&d, "b").master, None);
        let donor_sha = file_sha256(&d.textures.join("a.provenance.ron")).expect("sha");
        let refreshed = load(&d, "p").placeholder.expect("placeholder");
        assert_eq!(refreshed.donor_provenance_sha256, donor_sha);
        assert_eq!(load(&d, "p").master, None);

        std::fs::write(masters.join("b.png"), b"bb").expect("png");
        let outcomes = pin_masters(&d.textures, &d.checkout, COMMIT, &[]).expect("pin the rest");
        assert_eq!(
            outcomes,
            vec![PinOutcome::Pinned {
                atlas: "b".into(),
                master: MasterReference {
                    commit: COMMIT.into(),
                    path: "masters/textures/b.png".into(),
                },
            }]
        );
    }
    /// WP2b (damaged-media plan): pinning a donor's damaged companion `a.damaged` refreshes the
    /// `donor_provenance_sha256` of a placeholder's companion `p.damaged` that copies it, and
    /// leaves the placeholder companion unpinned; the donor identity's own pin refreshes only
    /// the placeholder identity.
    #[test]
    fn pinning_a_donor_companion_refreshes_the_placeholder_companion() {
        let d = dirs();
        let placeholder = |name: &str, donor: &str| {
            let mut p = record(name, b"aa");
            p.placeholder = Some(PlaceholderRecord {
                donor: donor.into(),
                donor_atlas_sha256: sha(b"aa"),
                donor_manifest_sha256: String::new(),
                donor_provenance_sha256: "stale".into(),
                authority: "Q".into(),
            });
            p
        };
        save(&d, &record("a", b"aa"));
        save(&d, &record("a.damaged", b"dd"));
        save(&d, &placeholder("p", "a"));
        save(&d, &placeholder("p.damaged", "a.damaged"));
        let masters = d.checkout.join(MASTERS_DIR);
        std::fs::write(masters.join("a.damaged.png"), b"dd").expect("png");
        let outcomes =
            pin_masters(&d.textures, &d.checkout, COMMIT, &["a.damaged".into()]).expect("pin");
        assert_eq!(
            outcomes,
            vec![
                PinOutcome::Pinned {
                    atlas: "a.damaged".into(),
                    master: MasterReference {
                        commit: COMMIT.into(),
                        path: "masters/textures/a.damaged.png".into(),
                    },
                },
                PinOutcome::PlaceholderRefreshed {
                    atlas: "p.damaged".into(),
                    donor: "a.damaged".into(),
                },
            ]
        );
        let donor_sha = file_sha256(&d.textures.join("a.damaged.provenance.ron")).expect("sha");
        let refreshed = load(&d, "p.damaged");
        assert_eq!(
            refreshed
                .placeholder
                .expect("placeholder")
                .donor_provenance_sha256,
            donor_sha
        );
        assert_eq!(refreshed.master, None);
        let identity = load(&d, "p").placeholder.expect("placeholder");
        assert_eq!(identity.donor_provenance_sha256, "stale", "untouched");
    }
}
