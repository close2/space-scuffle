//! Check C26: the simulation crates never refer to map decorations (plan
//! `docs/plans/2026-12-16-map-look.md` D-9, T-6).
//!
//! # Responsibility
//! A map's decorations (terrain decals and doodad sprites) live in a sidecar,
//! `<stem>.decor.ron`, that only `asset_baker` and `client` read, so no map byte, replay or
//! checksum depends on them. Check C2 already keeps the simulation crates free of engine
//! dependencies; this check keeps the decoration data itself out: no Rust file of
//! [`DECOR_FREE_CRATES`], tests and comments included, contains a word that holds one of
//! [`DECOR_WORDS`], in any case (`decor`, `DecorFile`, `doodads`, `DOODAD_CATALOG_FILE`).
//!
//! # How it fits
//! `tests/charter.rs` runs [`simulation_never_names_decorations`] on the repository; the unit
//! tests below run it on planted trees. It reads text, like check C5.
//!
//! # Invariants
//! - The whole file is read, comments and literals included: a comment that says the
//!   simulation reads a sidecar is as wrong as code that does.
//! - Matching is on word tokens (letters, digits and `_`) folded to lowercase, so `decorum`
//!   would be reported too; no such word is needed in these crates.

use crate::source::{line_of, word_tokens};
use crate::{rust_files, CheckError, Finding, Scope};
use std::fs;
use std::path::Path;

/// The crates that must not refer to decorations: the simulation boundary of charter §3.1.
pub const DECOR_FREE_CRATES: [&str; 3] = ["sim_types", "sim_map", "sim_core"];

/// Lowercase fragments whose presence in a word reports it.
pub const DECOR_WORDS: [&str; 2] = ["decor", "doodad"];

/// Check C26: no Rust file of [`DECOR_FREE_CRATES`] contains a word holding one of
/// [`DECOR_WORDS`].
///
/// # Errors
/// [`CheckError::Io`] if a directory or file cannot be read.
pub fn simulation_never_names_decorations(root: &Path) -> Result<Vec<Finding>, CheckError> {
    let crates_dir = root.join("crates");
    let mut findings = Vec::new();
    for path in rust_files(root, Scope::All)? {
        if !DECOR_FREE_CRATES
            .iter()
            .any(|krate| path.starts_with(crates_dir.join(krate)))
        {
            continue;
        }
        let text = fs::read_to_string(&path).map_err(|source| CheckError::Io {
            path: path.clone(),
            source,
        })?;
        let chars: Vec<char> = text.chars().collect();
        for (start, token) in word_tokens(&chars) {
            let lower = token.to_ascii_lowercase();
            if let Some(word) = DECOR_WORDS.iter().find(|w| lower.contains(*w)) {
                findings.push(Finding::new(
                    root,
                    &path,
                    line_of(&chars, start),
                    format!(
                        "`{token}` names map decorations (`{word}`); they live in a sidecar the \
                         simulation never reads (plan 2026-12-16-map-look D-9, check C26)"
                    ),
                ));
            }
        }
    }
    Ok(findings)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::error::Error;

    fn plant(root: &Path, files: &[(&str, &str)]) -> Result<(), std::io::Error> {
        for (relative, text) in files {
            let path = root.join(relative);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::write(path, text)?;
        }
        Ok(())
    }

    #[test]
    fn decoration_words_in_the_simulation_are_reported_anywhere() -> Result<(), Box<dyn Error>> {
        let dir = tempfile::tempdir()?;
        plant(
            dir.path(),
            &[
                (
                    "crates/sim_map/src/lib.rs",
                    "//! The map.\nuse x::DecorFile;\n",
                ),
                (
                    "crates/sim_core/tests/t.rs",
                    "// reads the doodads catalog\nfn f() {}\n",
                ),
                (
                    "crates/sim_types/src/lib.rs",
                    "//! Types.\nfn decorum() {}\n",
                ),
            ],
        )?;
        let findings = simulation_never_names_decorations(dir.path())?;
        let lines: Vec<String> = findings.iter().map(ToString::to_string).collect();
        assert_eq!(lines.len(), 3, "{lines:#?}");
        assert!(lines.iter().any(|l| l.contains("sim_map/src/lib.rs:2")));
        assert!(lines.iter().any(|l| l.contains("sim_core/tests/t.rs:1")));
        Ok(())
    }

    #[test]
    fn other_crates_may_name_decorations() -> Result<(), Box<dyn Error>> {
        let dir = tempfile::tempdir()?;
        plant(
            dir.path(),
            &[
                (
                    "crates/client/src/doodads.rs",
                    "//! Doodads.\nstruct DecorFile;\n",
                ),
                ("crates/sim_map/src/lib.rs", "//! The map, with cliffs.\n"),
            ],
        )?;
        let findings = simulation_never_names_decorations(dir.path())?;
        assert_eq!(findings.len(), 0, "{findings:?}");
        Ok(())
    }
}
