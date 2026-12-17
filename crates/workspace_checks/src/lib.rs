//! Executable checks of the engineering charter (`AGENTS.md`).
//!
//! # Responsibility
//! This crate turns statements the charter makes about the code into checks that fail the
//! build. It owns the shared machinery (finding the repository, listing Rust sources, blanking
//! comments and literals, reading `cargo metadata`) and one function per check. The checks
//! themselves run as `crates/workspace_checks/tests/charter.rs`, one `#[test]` per check ID.
//!
//! # How it fits
//! The crate is a development tool (`publish = false`). Its library depends on no other
//! workspace crate, so it reads the simulation and client crates as text, the dependency graph
//! through Cargo, and the list of tracked files through Git. Its test target alone depends on
//! `sim_types`, for the one constant check C17 compares `DESIGN.md` with.
//! `cargo test --workspace`, the gate every agent runs and CI's `check-and-test` job runs, executes
//! its tests; no extra CI step is needed. Check IDs (`C2`, `C3`, ...) are the ones used in the
//! Phase 9 blueprint (`docs/plans/2026-11-03-phase-9-structure-and-docs.md`) and in the charter.
//!
//! # Invariants
//! - Every check collects **all** violations and reports each as `path:line: message`, with
//!   `path` relative to the repository root and written with `/` separators on every host.
//! - Every check is a pure function of the files under the root it is given, so each one is
//!   tested against planted violations in a temporary tree (positive controls) as well as run on
//!   the real repository.
//! - Traversal is deterministic (sorted by path) and never follows symbolic links; the client's
//!   `assets` link would otherwise pull the whole media tree into every scan.

mod charter_claims;
mod checks;
mod conventions;
mod decor_boundary;
mod design_doc;
mod docs;
mod gpu;
mod graph;
mod identities;
mod markdown;
mod metadata;
mod production_rules;
mod readme;
mod rng_draws;
mod smog_math;
mod source;

pub use charter_claims::{
    charter_paths_exist, ci_runs_the_gate, test_subjects, CI_WORKFLOW, GUIDES_DIR,
    PROPERTY_TESTED_CRATES, TEST_GATES_GUIDE, UNTRACKED_PATHS,
};

pub use checks::{float_ratchet, FLOAT_RATCHET_MESSAGE};
pub use checks::{
    module_docs, no_mutable_statics, no_work_markers, simulation_clippy_config,
    typed_library_errors, FloatAllowance, LIBRARY_CRATES, SIMULATION_CRATES,
};
pub use conventions::{
    function_length_limit, performance_rationale_format, LENGTH_THRESHOLD_SETTING,
    RATIONALE_LABELS, RATIONALE_MARKER, RATIONALE_WINDOW,
};
pub use decor_boundary::{
    simulation_never_names_decorations, DECOR_FREE_CRATES, DECOR_WORDS,
};
pub use design_doc::{design_doc, DESIGN_DOC, SUBSYSTEM_STATUSES};
pub use docs::{
    notebook_references, plan_id, plan_index, tracked_files, EVIDENCE_RETENTION_LINE,
    LEGACY_PLAN_IDS, PLAN_STATUSES,
};
pub use gpu::{
    in_process_render_devices, HEADLESS_CHECK_WINDOW, HEADLESS_WINDOW, RENDER_DEVICE_MARKERS,
};
pub use graph::charter_graph;
pub use identities::{
    folded, no_catalog_identities_in_code, slug_fields, FORMER_IDENTITY_VARIANTS, IDENTITY_CATALOGS,
};
pub use metadata::{cargo_metadata, engine_free_simulation, FORBIDDEN_SIMULATION_DEPENDENCIES};
pub use production_rules::{
    expect_messages_state_invariants, no_discarded_results_in_simulation, no_embedded_assets,
    INVARIANT_PREFIX,
};
pub use readme::{
    readme, PAGE_CONSTANT, README, SHOWCASE_FILES_SOURCE, SHOWCASE_SITE_KEY, SHOWCASE_WORKFLOW,
    TEASER_CONSTANT,
};
pub use rng_draws::{
    seeded_draws_name_a_fixed_width, DRAW_CHECKED_CRATES, DRAW_METHODS, PLATFORM_WIDTH_TYPES,
};
pub use smog_math::{
    host_math_in_smog, HOST_MATH_ENTRY_POINTS, HOST_MATH_METHODS, SMOG_DIR, SMOG_MATH_FILE,
};
pub use source::{blank_comments_and_literals, code_text, rust_files, strip_test_items, Scope};

use std::fmt;
use std::path::{Path, PathBuf};

/// Errors that stop a check from reading what it has to judge.
///
/// A check that cannot read its input fails with one of these instead of reporting no findings,
/// so an unreadable tree can never pass as a clean one.
#[derive(Debug, thiserror::Error)]
pub enum CheckError {
    /// A file or directory could not be read.
    #[error("cannot read {path}: {source}")]
    Io {
        /// The path that failed, as given to the filesystem.
        path: PathBuf,
        /// The underlying operating-system error.
        #[source]
        source: std::io::Error,
    },
    /// The `cargo metadata` process could not be started.
    #[error("cannot run `{program} metadata`: {source}")]
    MetadataSpawn {
        /// The Cargo executable that was invoked.
        program: String,
        /// The underlying operating-system error.
        #[source]
        source: std::io::Error,
    },
    /// `cargo metadata` ran but exited unsuccessfully.
    #[error("`cargo metadata` failed with {status}: {stderr}")]
    MetadataFailed {
        /// The exit status Cargo reported.
        status: std::process::ExitStatus,
        /// Cargo's standard error, which names the cause.
        stderr: String,
    },
    /// `cargo metadata` printed something that is not JSON.
    #[error("`cargo metadata` printed invalid JSON: {0}")]
    MetadataJson(#[from] serde_json::Error),
    /// The metadata JSON lacks a field this crate relies on.
    #[error("`cargo metadata` output lacks {0}")]
    MetadataShape(&'static str),
    /// The `git ls-files` process could not be started.
    #[error("cannot run `git ls-files`: {0}")]
    GitSpawn(#[source] std::io::Error),
    /// `git ls-files` ran but exited unsuccessfully.
    #[error("`git ls-files` failed with {status}: {stderr}")]
    GitFailed {
        /// The exit status Git reported.
        status: std::process::ExitStatus,
        /// Git's standard error, which names the cause.
        stderr: String,
    },
}

/// One violation of a charter rule, located in the repository.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Finding {
    /// File the violation is in, relative to the repository root.
    pub path: PathBuf,
    /// One-based line number of the violation; `1` when the whole file is at fault.
    pub line: usize,
    /// What is wrong and which charter rule it breaks.
    pub message: String,
}

impl Finding {
    /// Builds a finding for `path` (absolute or relative) under `root`.
    ///
    /// `path` is stored relative to `root` when it lies inside it, so reports read the same on
    /// every machine and every checkout.
    #[must_use]
    pub fn new(root: &Path, path: &Path, line: usize, message: impl Into<String>) -> Self {
        let relative = path.strip_prefix(root).unwrap_or(path).to_path_buf();
        Self {
            path: relative,
            line,
            message: message.into(),
        }
    }
}

impl fmt::Display for Finding {
    /// Formats as `path:line: message`, with `/` separators on every host.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}:{}: {}",
            slash_path(&self.path),
            self.line,
            self.message
        )
    }
}

/// Renders `path` with `/` separators, whatever the host uses.
#[must_use]
pub fn slash_path(path: &Path) -> String {
    path.components()
        .map(|component| component.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}

/// Renders every finding on its own line, in path and line order, for a failing test.
#[must_use]
pub fn render(findings: &[Finding]) -> String {
    let mut sorted = findings.to_vec();
    sorted.sort();
    sorted
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("\n")
}

/// Repository root: two directories above this crate's manifest (`crates/workspace_checks`).
///
/// Derived from `CARGO_MANIFEST_DIR` at compile time, so the checks always judge the checkout
/// they were built from, wherever the test binary runs.
#[must_use]
pub fn repo_root() -> PathBuf {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    manifest
        .ancestors()
        .nth(2)
        .map_or_else(|| manifest.to_path_buf(), Path::to_path_buf)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finding_display_is_path_line_message_with_slashes() {
        let root = Path::new("/repo");
        let finding = Finding::new(root, &root.join("crates").join("a.rs"), 7, "bad");
        assert_eq!(finding.to_string(), "crates/a.rs:7: bad");
    }

    #[test]
    fn render_sorts_by_path_then_line() {
        let root = Path::new("/r");
        let findings = vec![
            Finding::new(root, Path::new("/r/b.rs"), 1, "x"),
            Finding::new(root, Path::new("/r/a.rs"), 9, "y"),
            Finding::new(root, Path::new("/r/a.rs"), 2, "z"),
        ];
        assert_eq!(render(&findings), "a.rs:2: z\na.rs:9: y\nb.rs:1: x");
    }

    #[test]
    fn repo_root_holds_the_workspace_manifest_and_charter() {
        let root = repo_root();
        assert!(root.join("Cargo.toml").is_file());
        assert!(root.join("AGENTS.md").is_file());
    }
}
