//! `cargo gate full` as a delta run on a green `package` stamp of the same tree, through the real
//! binary.
//!
//! # Responsibility
//! Proves what the delta `full` run promises (Q0252 item 4, `docs/guides/test-gates.md` "Test a
//! tree once") on a real Git repository, a real Cargo workspace and real test executables:
//! - on a tree with a green `package` stamp, `full` runs only the catalog's `full_only` targets
//!   and, when they pass, writes a `full` stamp that names the package stamp it stood on;
//! - a red `full_only` target makes the delta run red and writes no `full` stamp;
//! - a `package` stamp of another tree is no base: `full` runs the complete suite;
//! - a `full` stamp, once written, lets the next `full` pass at once as before.
//!
//! # How it fits
//! The pure parts (which stamp is a base, how a selection narrows) are unit-tested in
//! `src/stamp.rs` and `src/select.rs`; this file checks that the runner joins them. Each test
//! executable counts its runs in a file, so the test sees exactly what the gate ran.
//!
//! # Invariants
//! - Nothing here touches the user's `~/scratch`: stamps, logs, the gate lock and the target
//!   directory live in a temporary directory.

#![allow(clippy::expect_used, clippy::panic)]

use gate::{Git, Stamp, StampTarget, TestClass, Tier, HELD_VAR, LOCK_PATH_VAR};
use std::path::Path;

/// A test that counts its runs in `$DELTA_DIR/<crate>.runs` and fails while
/// `$DELTA_DIR/<crate>.fail` exists.
const COUNTING_TEST: &str = r#"//! Counts its runs.

#[test]
fn counts() {
    let dir = std::path::PathBuf::from(std::env::var("DELTA_DIR").expect("set by the test"));
    let file = dir.join(format!("{}.runs", env!("CARGO_CRATE_NAME")));
    let runs = std::fs::read_to_string(&file).map_or(0, |text| text.len()) + 1;
    std::fs::write(&file, "x".repeat(runs)).expect("writable");
    let fail = dir.join(format!("{}.fail", env!("CARGO_CRATE_NAME")));
    assert!(!fail.exists(), "told to fail");
}
"#;

/// A Git repository with one crate whose test `steady` is an ordinary target and whose test
/// `heavy` the catalog marks `full_only`, committed cleanly.
fn delta_repository(root: &Path) {
    let write = |path: &str, text: &str| {
        let full = root.join(path);
        std::fs::create_dir_all(full.parent().expect("invariant: a file has a parent"))
            .expect("invariant: writable");
        std::fs::write(full, text).expect("invariant: writable");
    };
    let run = |program: &str, args: &[&str]| {
        let status = std::process::Command::new(program)
            .args(args)
            .current_dir(root)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .expect("invariant: git and cargo exist");
        assert!(status.success(), "{program} {args:?} failed");
    };
    std::fs::create_dir_all(root).expect("invariant: writable");
    run("git", &["init", "--quiet"]);
    write(
        "Cargo.toml",
        "[workspace]\nmembers = [\"crates/delta\"]\nresolver = \"2\"\n",
    );
    write(
        "crates/delta/Cargo.toml",
        "[package]\nname = \"delta\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    );
    write("crates/delta/src/lib.rs", "//! Nothing to test.\n");
    write("crates/delta/tests/steady.rs", COUNTING_TEST);
    write("crates/delta/tests/heavy.rs", COUNTING_TEST);
    write(
        "crates/gate/suites.ron",
        "SuiteCatalog(global: [], docs: [], targets: {\"delta/heavy\": (class: Slow, full_only: true)})\n",
    );
    write(".gitignore", "/target\n");
    run("cargo", &["generate-lockfile", "--offline"]);
    run("git", &["add", "-A"]);
    run(
        "git",
        &[
            "-c",
            "user.name=gate",
            "-c",
            "user.email=gate@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "--quiet",
            "-m",
            "delta",
        ],
    );
}

/// Runs `gate full` in `work` with a private gate lock, stamp, log and target directory under
/// `dir`; returns whether it was green and what it printed.
fn full_gate(dir: &Path, work: &Path) -> (bool, String) {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_gate"))
        .args(["full", "--jobs", "1", "--memory-ceiling-gib", "1000"])
        .arg("--stamp-dir")
        .arg(dir.join("stamps"))
        .arg("--log-dir")
        .arg(dir.join("logs"))
        .current_dir(work)
        .env(LOCK_PATH_VAR, dir.join("gate.lock"))
        .env_remove(HELD_VAR)
        .env_remove("SPACE_SCUFFLE_GATE_JOBS")
        .env_remove("SPACE_SCUFFLE_GATE_SHARD")
        .env("CARGO_TARGET_DIR", dir.join("target"))
        .env("DELTA_DIR", dir)
        .output()
        .expect("invariant: the gate binary was built");
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    (output.status.success(), text)
}

/// How often the test executable `name` ran.
fn runs(dir: &Path, name: &str) -> usize {
    std::fs::read_to_string(dir.join(format!("{name}.runs"))).map_or(0, |text| text.len())
}

/// A green `package` stamp of `tree` that passed `delta/steady`, as a package run that left out
/// the `full_only` target writes it.
fn package_stamp(tree: &str) -> Stamp {
    Stamp {
        tier: Tier::Package,
        tree: tree.to_string(),
        commit: "0000000000000000000000000000000000000000".into(),
        base: None,
        host: "test".into(),
        finished_unix_s: 1,
        targets: vec![StampTarget {
            target: "delta/steady".into(),
            class: TestClass::Fast,
            wall_ms: 1,
            cpu_ms: None,
            passed: true,
            peak_anon_mib: None,
        }],
        commands: Vec::new(),
        flakes: Vec::new(),
        retries: Vec::new(),
        reused: None,
        slice_peak_anon_mib: None,
        jobs: None,
        test_wall_ms: None,
        overlapped_flakes: Vec::new(),
        resumed_targets: Vec::new(),
        resumed_steps: Vec::new(),
        gpu_lanes: None,
        boundary_skipped: Vec::new(),
    }
}

/// The tree hash of `HEAD` in `work`.
fn head_tree(work: &Path) -> String {
    Git::discover(work)
        .and_then(|git| git.tree("HEAD"))
        .expect("invariant: the repository was just made")
}

/// The real binary: a red `full_only` target makes the delta run red and unstamped; once it
/// passes, the delta run runs it alone and stamps `full`, naming the package stamp; the next
/// `full` reuses that stamp whole.
#[test]
fn full_on_a_package_stamped_tree_runs_only_the_full_only_targets() {
    let dir = tempfile::tempdir().expect("invariant: a temporary directory can be made");
    let work = dir.path().join("work");
    delta_repository(&work);
    let tree = head_tree(&work);
    let stamps = dir.path().join("stamps");
    let package = package_stamp(&tree)
        .write(&stamps)
        .expect("invariant: the stamp directory is writable");

    let fail = dir.path().join("heavy.fail");
    std::fs::write(&fail, "").expect("invariant: writable");
    let (green, text) = full_gate(dir.path(), &work);
    assert!(!green, "a red full_only target is red:\n{text}");
    assert!(text.contains("this delta run runs only"), "{text}");
    assert_eq!(
        runs(dir.path(), "steady"),
        0,
        "the package stamp vouches for it"
    );
    assert!(runs(dir.path(), "heavy") >= 1, "{text}");
    assert_eq!(
        Stamp::read(&stamps, &tree, Tier::Full).expect("invariant: readable"),
        None,
        "a red delta run writes no full stamp"
    );

    std::fs::remove_file(&fail).expect("invariant: the marker exists");
    let heavy_before = runs(dir.path(), "heavy");
    let (green, text) = full_gate(dir.path(), &work);
    assert!(green, "the full_only target passes:\n{text}");
    assert_eq!(runs(dir.path(), "steady"), 0);
    assert_eq!(runs(dir.path(), "heavy"), heavy_before + 1);
    let full = Stamp::read(&stamps, &tree, Tier::Full)
        .expect("invariant: readable")
        .expect("a green delta run stamps the tree");
    assert!(full.is_green());
    let names: Vec<&str> = full.targets.iter().map(|t| t.target.as_str()).collect();
    assert_eq!(names, ["delta/heavy"]);
    assert_eq!(
        full.reused.as_deref(),
        package.file_name().and_then(|name| name.to_str()),
        "the full stamp names the package stamp it stood on"
    );

    let (green, text) = full_gate(dir.path(), &work);
    assert!(green, "{text}");
    assert!(
        text.contains("reusing it, nothing is built or run"),
        "{text}"
    );
    assert_eq!(runs(dir.path(), "heavy"), heavy_before + 1);
}

/// The real binary: a package stamp of another tree is no base, so `full` runs every target.
#[test]
fn a_package_stamp_of_another_tree_leaves_full_running_the_complete_suite() {
    let dir = tempfile::tempdir().expect("invariant: a temporary directory can be made");
    let work = dir.path().join("work");
    delta_repository(&work);
    let stamps = dir.path().join("stamps");
    package_stamp("0123456789abcdef0123456789abcdef01234567")
        .write(&stamps)
        .expect("invariant: the stamp directory is writable");

    let (green, text) = full_gate(dir.path(), &work);
    assert!(green, "{text}");
    assert!(!text.contains("this delta run runs only"), "{text}");
    assert_eq!(
        (runs(dir.path(), "steady"), runs(dir.path(), "heavy")),
        (1, 1),
        "the complete suite ran"
    );
    let full = Stamp::read(&stamps, &head_tree(&work), Tier::Full)
        .expect("invariant: readable")
        .expect("a green full run stamps the tree");
    assert_eq!(full.reused, None);
}
