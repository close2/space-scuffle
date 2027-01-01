//! Whether two machines would play the same game: the digests and the build label they compare.
//!
//! # Responsibility
//! [`identity`] is what a network match's handshake sends: the [`build_label`] of the program and
//! [`rules_digest`] over everything outside the program that decides a match. [`map_digest`] does
//! the same for one map. The files of the rules are [`rules_files`]: the catalog files the
//! simulation loads ([`RuntimeCatalogs::FILE_NAMES`]), the start loadouts, and the computer
//! opponents' levels and scripts. [`report`] writes all of it out for people and for the packager.
//!
//! # Invariants
//! - Presentation files do not count: two players may differ in looks, sounds and decorations.
//! - A digest is taken over names relative to the assets root, written with `/`, and over contents
//!   without carriage returns, so equal content gives one digest on every system.
//! - A file the simulation comes to read must appear here. A catalog file does so through the
//!   loader's own list; `tests/content_identity_tests.rs` fails for any other new file.

use std::io;
use std::path::{Path, PathBuf};

use lockstep::{Identity, Label, RulesDigest, Slug};
use opponent::SCRIPTS_DIRECTORY;
use sim_core::catalog::RuntimeCatalogs;
use sim_core::checksum::CHECKSUM_SCHEMA_VERSION;

use crate::skirmish::content::{LOADOUTS_FILE, MAPS_DIRECTORY, MAP_SUFFIX};

/// Directory of the rule catalogs, relative to the assets root.
const CATALOG_DIRECTORY: &str = "catalog";

/// Why the content cannot be digested.
#[derive(Debug, thiserror::Error)]
pub enum ContentError {
    /// A file or directory cannot be read.
    #[error("cannot read {}: {source}", crate::user_folders::shown(path))]
    Io {
        /// What was read.
        path: PathBuf,
        /// Why not.
        #[source]
        source: io::Error,
    },
    /// A script's file name is not Unicode, so no other machine could name it alike.
    #[error("the file name of {} is not Unicode", crate::user_folders::shown(.0))]
    FileName(PathBuf),
}

/// The files that decide the rules of a match, relative to `assets_root`, written with `/`, in
/// the order [`rules_digest`] reads them.
///
/// # Errors
/// [`ContentError`] when the opponents' directory cannot be listed.
pub fn rules_files(assets_root: &Path) -> Result<Vec<String>, ContentError> {
    let mut files: Vec<String> = RuntimeCatalogs::FILE_NAMES
        .iter()
        .map(|name| format!("{CATALOG_DIRECTORY}/{name}"))
        .collect();
    files.push(LOADOUTS_FILE.to_owned());
    files.extend(opponent_files(assets_root)?);
    Ok(files)
}

/// The levels file and every script, `*.ron` under the opponents' directory, sorted by name.
fn opponent_files(assets_root: &Path) -> Result<Vec<String>, ContentError> {
    let directory = assets_root.join(SCRIPTS_DIRECTORY);
    let io = |source| ContentError::Io {
        path: directory.clone(),
        source,
    };
    let mut files = Vec::new();
    for entry in std::fs::read_dir(&directory).map_err(io)? {
        let name = entry.map_err(io)?.file_name();
        let name = name
            .to_str()
            .ok_or_else(|| ContentError::FileName(directory.join(&name)))?;
        // A name starting with a dot is an editor's or a system's, not a script.
        let script = Path::new(name)
            .extension()
            .is_some_and(|ending| ending == "ron");
        if script && !name.starts_with('.') {
            files.push(format!("{SCRIPTS_DIRECTORY}/{name}"));
        }
    }
    files.sort_unstable();
    Ok(files)
}

/// The digest of `files`, each relative to `assets_root`.
fn digest(assets_root: &Path, files: &[String]) -> Result<RulesDigest, ContentError> {
    let contents = files
        .iter()
        .map(|file| {
            let path = assets_root.join(file);
            std::fs::read(&path).map_err(|source| ContentError::Io { path, source })
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(RulesDigest::of_files(files.iter().zip(&contents).map(
        |(name, content)| (name.as_str(), content.as_slice()),
    )))
}

/// The digest of the rules beneath `assets_root`: of every file of [`rules_files`].
///
/// # Errors
/// [`ContentError`] when one of them cannot be read.
pub fn rules_digest(assets_root: &Path) -> Result<RulesDigest, ContentError> {
    digest(assets_root, &rules_files(assets_root)?)
}

/// The map file of the map called `map`, relative to the assets root.
#[must_use]
pub fn map_file(map: &Slug) -> PathBuf {
    Path::new(MAPS_DIRECTORY).join(format!("{map}{MAP_SUFFIX}"))
}

/// The name under which the map file at `path` is offered to a peer, or `None` when its file name
/// is no map's or holds what a [`Slug`] may not.
#[must_use]
pub fn map_slug(path: &Path) -> Option<Slug> {
    let name = path.file_name()?.to_str()?.strip_suffix(MAP_SUFFIX)?;
    Slug::new(name).ok()
}

/// The digest of the map called `map`: of its map file alone. Its decorations are presentation.
///
/// # Errors
/// [`ContentError::Io`] when there is no such map.
pub fn map_digest(assets_root: &Path, map: &Slug) -> Result<RulesDigest, ContentError> {
    let file = format!("{MAPS_DIRECTORY}/{map}{MAP_SUFFIX}");
    digest(assets_root, &[file])
}

/// The program's version, that of its checksum schema and the digest of the simulation's code, as
/// the handshake compares them.
///
/// The digest is taken when the client is built (`build/simulation_sources.rs`). Programs that
/// differ only in the client share a label unless their version differs.
///
/// # Panics
/// Never for a version a label can hold, which every build of this workspace has.
#[must_use]
pub fn build_label() -> Label {
    let text = format!(
        "{} schema {CHECKSUM_SCHEMA_VERSION} simulation {}",
        env!("CARGO_PKG_VERSION"),
        env!("SIMULATION_DIGEST")
    );
    #[allow(
        clippy::expect_used,
        reason = "the text is built from the crate version, a number and 16 digits"
    )]
    Label::new(&text).expect("invariant: a version and two numbers make a short plain text")
}

/// What this machine plays with: its build and the rules beneath `assets_root`.
///
/// # Errors
/// [`ContentError`] when a file of the rules cannot be read.
pub fn identity(assets_root: &Path) -> Result<Identity, ContentError> {
    Ok(Identity {
        build: build_label(),
        rules: rules_digest(assets_root)?,
    })
}

/// What this machine compares with another one before a match, as text: one line for the build,
/// one for the rules and one for each map beneath `assets_root`, sorted.
///
/// Two computers can play each other when their texts are equal, whatever their systems; where a
/// line differs, it names what does.
///
/// # Errors
/// [`ContentError`] when a file of the rules or a map cannot be read.
pub fn report(assets_root: &Path) -> Result<String, ContentError> {
    let own = identity(assets_root)?;
    let directory = assets_root.join(MAPS_DIRECTORY);
    let io = |source| ContentError::Io {
        path: directory.clone(),
        source,
    };
    let mut maps = Vec::new();
    for entry in std::fs::read_dir(&directory).map_err(io)? {
        maps.extend(map_slug(Path::new(&entry.map_err(io)?.file_name())));
    }
    maps.sort_unstable();
    let mut lines = vec![
        format!("identity build {}", own.build),
        format!("identity rules {:016x}", own.rules.0),
    ];
    for map in maps {
        let digest = map_digest(assets_root, &map)?;
        lines.push(format!("identity map {map} {:016x}", digest.0));
    }
    Ok(lines.join("\n"))
}
