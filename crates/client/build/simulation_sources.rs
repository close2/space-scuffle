//! The digest of the simulation's code: of the sources of `sim_core` and of every workspace crate
//! it is built from, and of the locked releases of the other crates they use.
//!
//! # Responsibility
//! `build.rs` puts this digest into the client, and the handshake of a network match compares it,
//! so two games whose simulations differ do not start a match they could not finish together.
//! `tests/simulation_sources_tests.rs` includes this file too and tries it on small workspaces.
//!
//! # Invariants
//! - Equal sources give an equal digest on every system and in every directory. It covers names
//!   relative to the workspace, written with `/` and sorted as text, and contents without carriage
//!   returns; no path of this machine, no time and nothing of Git.
//! - What only tests, benches and examples use does not count: neither their directories nor
//!   dev-dependencies. A unit test within `src` does count, because it stands among the code.
//! - Whatever cannot be followed is an error that stops the build, never a silent gap.
//!
//! # Limits
//! Compiler, build profile and the features of a dependency do not count: the simulation computes
//! the same with every one of them (charter §3.1).

use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use lockstep::RulesDigest;
use toml_edit::{DocumentMut, TableLike};

/// The crate that runs a match. The other simulation crates are found as its dependencies.
const ROOT_CRATE: &str = "sim_core";

const LOCK_FILE: &str = "Cargo.lock";

/// Why the simulation's sources cannot be digested.
#[derive(Debug, thiserror::Error)]
pub enum SourceError {
    /// A file or directory cannot be read.
    #[error("cannot read {}: {source}", path.display())]
    Io {
        /// What was read.
        path: PathBuf,
        /// Why not.
        #[source]
        source: io::Error,
    },
    /// A manifest or the lock file is no TOML.
    #[error("cannot parse {}: {source}", path.display())]
    Toml {
        /// What was parsed.
        path: PathBuf,
        /// Why not.
        #[source]
        source: toml_edit::TomlError,
    },
    /// A source's file name is not Unicode, so no other machine could name it alike.
    #[error("the file name of {} is not Unicode", .0.display())]
    FileName(PathBuf),
    /// A dependency is not in the lock file under the name its user gives it.
    #[error("Cargo.lock does not name the dependency {dependency} of {user}")]
    Unlocked {
        /// The crate that uses it.
        user: String,
        /// The entry looked for.
        dependency: String,
    },
}

/// The digest, and what must be watched to know when it changes.
#[derive(Debug)]
pub struct SimulationSources {
    /// The digest of the code.
    pub digest: RulesDigest,
    /// The files and directories it was taken from, beneath the workspace's directory.
    pub inputs: Vec<PathBuf>,
}

/// One `[[package]]` of the lock file.
#[derive(Debug)]
struct Locked {
    name: String,
    version: String,
    /// Registry or repository, or `None` for a crate of this workspace.
    source: Option<String>,
    checksum: String,
    /// What it is built with, each as `name`, `name version` or `name version (source)`.
    dependencies: Vec<String>,
}

impl Locked {
    /// Whether an entry of a dependency list means this package. Cargo leaves out what is not
    /// needed to tell two packages apart.
    fn is_meant_by(&self, entry: &str) -> bool {
        let mut words = entry.split(' ');
        let source = |word: &str| {
            let named = word.trim_start_matches('(').trim_end_matches(')');
            self.source.as_deref() == Some(named)
        };
        words.next() == Some(self.name.as_str())
            && words.next().is_none_or(|version| version == self.version)
            && words.next().is_none_or(source)
    }
}

/// Digests the simulation of the workspace in the directory `workspace`.
///
/// # Errors
/// [`SourceError`] when a file cannot be read or a dependency cannot be followed.
pub fn simulation_sources(workspace: &Path) -> Result<SimulationSources, SourceError> {
    let lock = read_lock(&workspace.join(LOCK_FILE))?;
    let mut inputs = vec![workspace.join(LOCK_FILE)];
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    let mut seen = BTreeSet::new();
    let mut open = vec![(ROOT_CRATE.to_owned(), ROOT_CRATE.to_owned())];
    while let Some((user, entry)) = open.pop() {
        let found = lock
            .iter()
            .enumerate()
            .find(|(_, package)| package.is_meant_by(&entry));
        let Some((index, package)) = found else {
            return Err(SourceError::Unlocked {
                user,
                dependency: entry,
            });
        };
        if !seen.insert(index) {
            continue;
        }
        let used = if let Some(source) = &package.source {
            let release = format!("{LOCK_FILE}/{} {} {source}", package.name, package.version);
            files.push((release, package.checksum.clone().into_bytes()));
            package.dependencies.clone()
        } else {
            let directory = format!("crates/{}", package.name);
            read_crate(workspace, &directory, &mut files, &mut inputs)?;
            let manifest = workspace.join(&directory).join("Cargo.toml");
            let used = used_entries(package, &read_toml(&manifest)?)?;
            inputs.push(manifest);
            used
        };
        open.extend(used.into_iter().map(|entry| (package.name.clone(), entry)));
    }
    files.sort_unstable();
    let parts = files
        .iter()
        .map(|(name, content)| (name.as_str(), content.as_slice()));
    Ok(SimulationSources {
        digest: RulesDigest::of_files(parts),
        inputs,
    })
}

/// Adds the sources of the crate in `directory`, which is relative to `workspace`.
fn read_crate(
    workspace: &Path,
    directory: &str,
    files: &mut Vec<(String, Vec<u8>)>,
    inputs: &mut Vec<PathBuf>,
) -> Result<(), SourceError> {
    let sources = format!("{directory}/src");
    read_directory(workspace, &sources, files)?;
    inputs.push(workspace.join(sources));
    let script = format!("{directory}/build.rs");
    let path = workspace.join(&script);
    if path.exists() {
        files.push((script, read(&path)?));
        inputs.push(path);
    }
    Ok(())
}

/// Adds every file beneath `directory`. A name starting with a dot is an editor's or a system's.
fn read_directory(
    workspace: &Path,
    directory: &str,
    files: &mut Vec<(String, Vec<u8>)>,
) -> Result<(), SourceError> {
    let path = workspace.join(directory);
    let io = |source| SourceError::Io {
        path: path.clone(),
        source,
    };
    for entry in fs::read_dir(&path).map_err(io)? {
        let entry = entry.map_err(io)?;
        let name = entry.file_name();
        let name = name
            .to_str()
            .ok_or_else(|| SourceError::FileName(entry.path()))?;
        if name.starts_with('.') {
            continue;
        }
        let relative = format!("{directory}/{name}");
        if entry.path().is_dir() {
            read_directory(workspace, &relative, files)?;
        } else {
            files.push((relative, read(&entry.path())?));
        }
    }
    Ok(())
}

/// The entries of `package`'s locked dependencies that its code uses. The lock file lists the
/// dev-dependencies of a workspace crate among them; only the manifest tells which those are.
fn used_entries(package: &Locked, manifest: &DocumentMut) -> Result<Vec<String>, SourceError> {
    let mut used = Vec::new();
    for name in used_names(manifest.as_table()) {
        let before = used.len();
        let is_named = |entry: &&String| entry.split(' ').next() == Some(name.as_str());
        used.extend(package.dependencies.iter().filter(is_named).cloned());
        if used.len() == before {
            return Err(SourceError::Unlocked {
                user: package.name.clone(),
                dependency: name,
            });
        }
    }
    Ok(used)
}

/// The names of the normal and build dependencies of a manifest, on every target.
fn used_names(manifest: &dyn TableLike) -> BTreeSet<String> {
    let targets = manifest
        .get("target")
        .and_then(|targets| targets.as_table_like());
    let targets = targets
        .into_iter()
        .flat_map(TableLike::iter)
        .filter_map(|(_, target)| target.as_table_like());
    std::iter::once(manifest)
        .chain(targets)
        .flat_map(|table| {
            ["dependencies", "build-dependencies"]
                .into_iter()
                .filter_map(|kind| table.get(kind)?.as_table_like())
        })
        .flat_map(TableLike::iter)
        .map(|(key, dependency)| {
            let renamed = dependency
                .as_table_like()
                .and_then(|dependency| dependency.get("package")?.as_str());
            renamed.unwrap_or(key).to_owned()
        })
        .collect()
}

fn read_lock(path: &Path) -> Result<Vec<Locked>, SourceError> {
    let lock = read_toml(path)?;
    let packages = lock
        .get("package")
        .and_then(|packages| packages.as_array_of_tables());
    let text = |package: &toml_edit::Table, key| Some(package.get(key)?.as_str()?.to_owned());
    let locked = packages.into_iter().flatten().map(|package| Locked {
        name: text(package, "name").unwrap_or_default(),
        version: text(package, "version").unwrap_or_default(),
        source: text(package, "source"),
        checksum: text(package, "checksum").unwrap_or_default(),
        dependencies: package
            .get("dependencies")
            .and_then(|dependencies| dependencies.as_array())
            .into_iter()
            .flatten()
            .filter_map(|entry| entry.as_str().map(str::to_owned))
            .collect(),
    });
    Ok(locked.collect())
}

fn read_toml(path: &Path) -> Result<DocumentMut, SourceError> {
    let text = fs::read_to_string(path).map_err(|source| SourceError::Io {
        path: path.to_owned(),
        source,
    })?;
    text.parse().map_err(|source| SourceError::Toml {
        path: path.to_owned(),
        source,
    })
}

fn read(path: &Path) -> Result<Vec<u8>, SourceError> {
    fs::read(path).map_err(|source| SourceError::Io {
        path: path.to_owned(),
        source,
    })
}
