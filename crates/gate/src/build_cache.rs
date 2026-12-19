//! The stamp tiers' guard against build caches: `package`, `merge` and `full` build with plain
//! Cargo.
//!
//! # Responsibility
//! Decides whether the Cargo the gate would run is a build-cache wrapper rather than Cargo
//! itself, and refuses the stamp tiers when it is (owner decision Q0252, item 3). The owner
//! adopted the `mbx` build cache for agent builds, clippy and `quick` gates, but the stamp
//! authority stays on plain Cargo until the cache has a clean record: its targets are hard links
//! into a shared store, so one write through a link could corrupt the store and give a false
//! green.
//!
//! # How it fits
//! The gate runs the program in `$CARGO` (`changes.rs`); `cargo gate` itself is `cargo run`,
//! which sets `$CARGO` to the real Cargo, so a cache is used only when the gate binary is run
//! directly with `CARGO=<shim>` (`docs/guides/test-gates.md`). `main.rs` calls [`check_tier`]
//! before it takes the gate lock, so a refused run never waits in the queue.
//!
//! # Invariants
//! - A wrapper is recognised by what it is, not by where it lives: a program named `mbx`, or a
//!   script (a file starting with `#!`), in `$CARGO`, or a `RUSTC_WRAPPER` naming `mbx`. The
//!   Cargo binaries rustup installs are executables, never scripts.
//! - `quick` is never refused; `package`, `full` and `merge` always are under a wrapper.

use std::ffi::OsStr;
use std::io::Read as _;
use std::path::{Path, PathBuf};

use crate::GateError;

/// The variable naming a program Cargo runs in place of `rustc`.
const RUSTC_WRAPPER_VAR: &str = "RUSTC_WRAPPER";

/// The build cache's program name.
const CACHE_PROGRAM: &str = "mbx";

/// Whether a program whose file is named `file_name` and starts with `head` is a wrapper
/// rather than Cargo: the cache program itself, or a script.
#[must_use]
pub fn is_wrapper(file_name: &OsStr, head: &[u8]) -> bool {
    file_name == CACHE_PROGRAM || head.starts_with(b"#!")
}

/// The file `program` runs: itself when it names a path, else the first match on `path_var`.
#[must_use]
pub fn resolve_program(program: &str, path_var: Option<&OsStr>) -> Option<PathBuf> {
    if program.contains(std::path::MAIN_SEPARATOR) {
        return Some(PathBuf::from(program));
    }
    std::env::split_paths(path_var?)
        .map(|dir| dir.join(program))
        .find(|candidate| candidate.is_file())
}

/// The first bytes of `path`, empty when unreadable.
fn head_of(path: &Path) -> Vec<u8> {
    let mut head = [0_u8; 2];
    std::fs::File::open(path)
        .and_then(|mut file| file.read(&mut head))
        .map_or_else(|_| Vec::new(), |read| head[..read].to_vec())
}

/// The wrapper the gate's builds would go through, if any: `cargo` (the program the gate runs)
/// resolved on `path_var`, or `rustc_wrapper`.
#[must_use]
pub fn build_wrapper(
    cargo: &str,
    path_var: Option<&OsStr>,
    rustc_wrapper: Option<&OsStr>,
) -> Option<PathBuf> {
    let resolved = resolve_program(cargo, path_var);
    if let Some(path) =
        resolved.filter(|path| is_wrapper(path.file_name().unwrap_or_default(), &head_of(path)))
    {
        return Some(path);
    }
    rustc_wrapper.map(PathBuf::from).filter(|wrapper| {
        wrapper
            .file_name()
            .is_some_and(|name| name == CACHE_PROGRAM)
    })
}

/// Refuses `tier` (a tier name or `merge`) when this process's Cargo is a build-cache wrapper
/// and the tier writes the stamp authority (`package`, `full`, `merge`).
///
/// # Errors
/// [`GateError::BuildCacheRefused`] naming the tier and the wrapper.
pub fn check_tier(tier: &str) -> Result<(), GateError> {
    if tier == "quick" {
        return Ok(());
    }
    let cargo = crate::changes::cargo_program();
    match build_wrapper(
        &cargo,
        std::env::var_os("PATH").as_deref(),
        std::env::var_os(RUSTC_WRAPPER_VAR).as_deref(),
    ) {
        Some(wrapper) => Err(GateError::BuildCacheRefused {
            tier: tier.to_string(),
            wrapper,
        }),
        None => Ok(()),
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn the_cache_program_and_scripts_are_wrappers_and_executables_are_not() {
        assert!(is_wrapper(OsStr::new("mbx"), b"\x7fELF"));
        assert!(is_wrapper(OsStr::new("cargo"), b"#!/bin/bash"));
        assert!(!is_wrapper(OsStr::new("cargo"), b"\x7fELF"));
        assert!(!is_wrapper(OsStr::new("cargo"), b""));
    }

    #[test]
    fn a_shim_named_cargo_is_found_on_the_path_and_refused() {
        let dir = tempfile::tempdir().expect("invariant: a temporary directory");
        let shim = dir.path().join("cargo");
        std::fs::write(&shim, "#!/bin/bash\nexec mbx \"$@\"\n").expect("invariant: writable");
        let path_var = std::env::join_paths([dir.path()]).expect("invariant: a valid PATH");
        assert_eq!(
            build_wrapper("cargo", Some(&path_var), None),
            Some(shim.clone())
        );
        let shim_text = shim.to_string_lossy().into_owned();
        assert_eq!(build_wrapper(&shim_text, None, None), Some(shim));
        let binary = dir.path().join("real-cargo");
        std::fs::write(&binary, b"\x7fELF....").expect("invariant: writable");
        let binary_text = binary.to_string_lossy().into_owned();
        assert_eq!(build_wrapper(&binary_text, None, None), None);
        assert_eq!(
            build_wrapper(&binary_text, None, Some(OsStr::new("/opt/mbx/bin/mbx"))),
            Some(PathBuf::from("/opt/mbx/bin/mbx"))
        );
        assert_eq!(
            build_wrapper(&binary_text, None, Some(OsStr::new("/usr/bin/sccache"))),
            None
        );
        assert_eq!(
            build_wrapper("cargo", None, None),
            None,
            "no PATH, nothing found"
        );
    }
}
