//! What tells two simulations apart: a change of their code or of a locked crate they use, and
//! nothing about the machine that builds them.
//!
//! # Responsibility
//! The proof of `build/simulation_sources.rs`, on a small workspace written by each test, and that
//! the client carries the digest of the sources it was built from.

use std::fs;
use std::path::Path;

use client::content_identity::build_label;
use lockstep::RulesDigest;
use tempfile::TempDir;

#[path = "../build/simulation_sources.rs"]
mod simulation_sources;

use simulation_sources::{simulation_sources, SourceError};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

const LOCK: &str = r#"version = 4

[[package]]
name = "deep"
version = "0.3.0"
source = "registry+https://example.org/index"
checksum = "d1"

[[package]]
name = "maths"
version = "1.0.0"
source = "registry+https://example.org/index"
checksum = "a1"
dependencies = [
 "deep",
]

[[package]]
name = "maths"
version = "2.0.0"
source = "registry+https://example.org/index"
checksum = "a2"

[[package]]
name = "painter"
version = "5.0.0"
source = "registry+https://example.org/index"
checksum = "p1"

[[package]]
name = "prober"
version = "7.0.0"
source = "registry+https://example.org/index"
checksum = "t1"

[[package]]
name = "sim_core"
version = "0.1.0"
dependencies = [
 "prober",
 "sim_types",
]

[[package]]
name = "sim_types"
version = "0.1.0"
dependencies = [
 "maths 1.0.0",
 "prober",
]
"#;

/// A workspace of two simulation crates and a client, as Cargo lays it out.
const FILES: [(&str, &str); 8] = [
    ("Cargo.lock", LOCK),
    (
        "crates/sim_core/Cargo.toml",
        "[dependencies]\nsim_types.workspace = true\n\n[dev-dependencies]\nprober = \"7\"\n",
    ),
    ("crates/sim_core/src/lib.rs", "pub mod world;\n"),
    (
        "crates/sim_core/src/world/mod.rs",
        "pub fn step() {\n    move_all();\n}\n",
    ),
    ("crates/sim_core/tests/world.rs", "fn test() {}\n"),
    (
        "crates/sim_types/Cargo.toml",
        "[target.'cfg(all())'.dependencies]\nmaths = \"1\"\n\n[dev-dependencies]\nprober = \"7\"\n",
    ),
    ("crates/sim_types/src/lib.rs", "pub struct Tick(u64);\n"),
    ("crates/client/src/lib.rs", "pub fn draw() {}\n"),
];

fn write(root: &Path, file: &str, content: &str) -> TestResult {
    let path = root.join(file);
    fs::create_dir_all(path.parent().ok_or("a file has a directory")?)?;
    fs::write(path, content)?;
    Ok(())
}

/// The small workspace, with every file's content passed through `change`.
fn workspace(change: impl Fn(&str, &str) -> String) -> TestResult<TempDir> {
    let root = tempfile::tempdir()?;
    for (file, content) in FILES {
        write(root.path(), file, &change(file, content))?;
    }
    Ok(root)
}

fn unchanged(_: &str, content: &str) -> String {
    content.to_owned()
}

fn digest(root: &TempDir) -> Result<RulesDigest, SourceError> {
    Ok(simulation_sources(root.path())?.digest)
}

/// The digest of the workspace in whose `file` the text `old` is replaced by `new`.
fn digest_with(file: &str, old: &str, new: &str) -> TestResult<RulesDigest> {
    let root = workspace(|name, content| {
        if name == file {
            content.replace(old, new)
        } else {
            content.to_owned()
        }
    })?;
    assert_ne!(
        fs::read_to_string(root.path().join(file))?,
        FILES
            .iter()
            .find(|(name, _)| *name == file)
            .ok_or("a file")?
            .1,
        "{file} must differ"
    );
    Ok(digest(&root)?)
}

#[test]
fn equal_sources_agree_wherever_they_lie_and_however_their_lines_end() -> TestResult {
    let here = digest(&workspace(unchanged)?)?;
    assert_eq!(digest(&workspace(unchanged)?)?, here);
    let windows = workspace(|_, content| content.replace('\n', "\r\n"))?;
    assert_eq!(digest(&windows)?, here);
    Ok(())
}

#[test]
fn a_change_of_the_simulation_is_seen() -> TestResult {
    let base = digest(&workspace(unchanged)?)?;
    let core = "crates/sim_core/src/world/mod.rs";
    assert_ne!(digest_with(core, "move_all", "move_none")?, base);
    let types = "crates/sim_types/src/lib.rs";
    assert_ne!(digest_with(types, "u64", "u32")?, base);
    for file in ["src/world/extra.rs", "build.rs"] {
        let root = workspace(unchanged)?;
        write(root.path(), &format!("crates/sim_core/{file}"), "")?;
        assert_ne!(digest(&root)?, base, "{file}");
    }
    let moved = workspace(unchanged)?;
    let source = moved.path().join("crates/sim_core/src");
    fs::rename(source.join("world/mod.rs"), source.join("world.rs"))?;
    assert_ne!(digest(&moved)?, base);
    Ok(())
}

#[test]
fn a_locked_crate_counts_when_the_simulation_uses_it() -> TestResult {
    let base = digest(&workspace(unchanged)?)?;
    let lock = |old, new| digest_with("Cargo.lock", old, new);
    assert_ne!(lock("\"a1\"", "\"a9\"")?, base, "used directly");
    assert_ne!(lock("0.3.0", "0.3.1")?, base, "used by a used crate");
    assert_eq!(lock("\"a2\"", "\"a9\"")?, base, "another release");
    assert_eq!(lock("5.0.0", "5.0.1")?, base, "used by the client");
    assert_eq!(lock("7.0.0", "7.0.1")?, base, "used by tests");
    Ok(())
}

#[test]
fn what_is_not_the_simulation_does_not_keep_players_apart() -> TestResult {
    let base = digest(&workspace(unchanged)?)?;
    let client = "crates/client/src/lib.rs";
    assert_eq!(digest_with(client, "draw", "paint")?, base);
    let test = "crates/sim_core/tests/world.rs";
    assert_eq!(digest_with(test, "test", "check")?, base);
    let root = workspace(unchanged)?;
    write(root.path(), "crates/sim_core/src/.lib.rs.swp", "x")?;
    write(root.path(), "docs/guide.md", "x")?;
    assert_eq!(digest(&root)?, base);
    Ok(())
}

#[test]
fn a_dependency_that_cannot_be_followed_is_an_error() -> TestResult {
    let root = workspace(|_, content| content.replace("maths = \"1\"", "sums = \"1\""))?;
    assert!(matches!(
        digest(&root),
        Err(SourceError::Unlocked { user, dependency }) if user == "sim_types" && dependency == "sums"
    ));
    fs::remove_file(root.path().join("Cargo.lock"))?;
    assert!(matches!(digest(&root), Err(SourceError::Io { .. })));
    Ok(())
}

#[test]
fn the_client_carries_the_digest_of_the_three_simulation_crates() -> TestResult {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let sources = simulation_sources(&root)?;
    let digest = format!("{:016x}", sources.digest.0);
    assert!(build_label().as_str().ends_with(&digest));
    for name in ["sim_types", "sim_map", "sim_core"] {
        let directory = root.join("crates").join(name).join("src");
        assert!(sources.inputs.contains(&directory), "{name}");
    }
    assert!(sources.inputs.iter().all(|input| input.exists()));
    Ok(())
}
