//! The boundary-stable skip through the real gate binary (plan
//! `docs/plans/2026-12-19-gate-boundary-and-sim-split.md` §7.1, T-B1 to T-B6).
//!
//! # Responsibility
//! Proves on real Git repositories that `cargo gate explain` and `cargo gate package` prune a
//! client-side target only when a simulation change keeps the boundary, and that nothing pruned
//! escapes `full`:
//! - T-B1: a body-only change of the guarded crate prunes the client crate's downstream target
//!   and selects the digest target;
//! - T-B2: a signature change prunes nothing and names the crate whose API changed;
//! - T-B3: a changed digest file prunes nothing (F-5);
//! - T-B4: `--no-boundary`, or `SPACE_SCUFFLE_GATE_NO_BOUNDARY=1`, prunes nothing (F-1);
//! - T-B5: a `package` run of T-B1's change records the pruned target in its stamp without
//!   running it, and a following `full` on the same tree runs it (R-7);
//! - T-B6: on a scratch clone of this repository with the section enabled in the clone only, a
//!   body-only `sim_core` change prunes exactly the client-side targets that only a simulation
//!   contract selected and keeps every other target.
//!
//! # How it fits
//! The verdict and the pruning are unit-tested on synthetic sources in `src/boundary.rs` and
//! `src/select.rs`; this file checks that the runner reads both versions from Git, judges them
//! and records the result. The fixture workspace (`sim_a`, and `client_b` depending on it) is
//! written into a temporary directory by [`fixture_repository`], as `delta_full_tests.rs` writes
//! its own, so the test owns every byte of it.
//!
//! # Invariants
//! - Nothing here touches the user's `~/scratch`: stamps, logs, the gate lock and the target
//!   directory live in a temporary directory.
//! - The boundary section is enabled only in the fixtures and the scratch clone, never in this
//!   repository's catalog (it stays `None` until WP-B3).

#![allow(clippy::expect_used, clippy::panic)]

use gate::{Stamp, Tier, HELD_VAR, LOCK_PATH_VAR};
use std::collections::BTreeSet;
use std::path::Path;
use std::process::{Command, Stdio};

/// A test that counts its runs in `$BOUNDARY_DIR/<crate>.runs`.
const COUNTING_TEST: &str = r#"//! Counts its runs.

#[test]
fn counts() {
    let dir = std::path::PathBuf::from(std::env::var("BOUNDARY_DIR").expect("set by the test"));
    let file = dir.join(format!("{}.runs", env!("CARGO_CRATE_NAME")));
    let runs = std::fs::read_to_string(&file).map_or(0, |text| text.len()) + 1;
    std::fs::write(&file, "x".repeat(runs)).expect("writable");
}
"#;

/// The fixture catalog: `sim_a` guarded, `client_b` pruned, `client_b/headless_tests` selected
/// only by `sim_a`'s downstream contract.
const CATALOG: &str = r#"SuiteCatalog(
    global: ["Cargo.toml", "Cargo.lock", ".gitignore"],
    docs: ["docs/**"],
    downstream: {"sim_a": ["client_b/headless_tests"]},
    boundary: Some((
        guarded: ["sim_a"],
        pruned: ["client_b"],
        digest_target: "sim_a/digest_tests",
        digest_file: "crates/sim_a/tests/fixtures/digest.ron",
    )),
)
"#;

/// The guarded crate's library at the base.
const SIM_LIB: &str = "//! The fixture simulation.\n\n/// A value the client reads.\npub fn value() -> u32 {\n    1\n}\n";

/// Runs `program args` in `dir`; panics with its output when it fails.
fn run(dir: &Path, program: &str, args: &[&str]) -> String {
    let output = Command::new(program)
        .args(args)
        .current_dir(dir)
        .stdin(Stdio::null())
        .output()
        .expect("invariant: git and cargo exist");
    assert!(
        output.status.success(),
        "{program} {args:?} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).into_owned()
}

/// Writes `text` to `path` under `root`, creating its directories.
fn write(root: &Path, path: &str, text: &str) {
    let full = root.join(path);
    std::fs::create_dir_all(full.parent().expect("invariant: a file has a parent"))
        .expect("invariant: writable");
    std::fs::write(full, text).expect("invariant: writable");
}

/// Commits everything in `root` with `subject`.
fn commit(root: &Path, subject: &str) {
    run(root, "git", &["add", "-A"]);
    run(
        root,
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
            subject,
        ],
    );
}

/// The fixture workspace, committed on `main`: `sim_a` (with the digest test and file) and
/// `client_b`, which depends on it.
fn fixture_repository(root: &Path) {
    std::fs::create_dir_all(root).expect("invariant: writable");
    run(root, "git", &["init", "--quiet", "--initial-branch=main"]);
    write(
        root,
        "Cargo.toml",
        "[workspace]\nmembers = [\"crates/sim_a\", \"crates/client_b\"]\nresolver = \"2\"\n",
    );
    write(
        root,
        "crates/sim_a/Cargo.toml",
        "[package]\nname = \"sim_a\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    );
    write(root, "crates/sim_a/src/lib.rs", SIM_LIB);
    write(root, "crates/sim_a/tests/digest_tests.rs", COUNTING_TEST);
    write(
        root,
        "crates/sim_a/tests/fixtures/digest.ron",
        "(digest: 1)\n",
    );
    write(
        root,
        "crates/client_b/Cargo.toml",
        "[package]\nname = \"client_b\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n\
         [dependencies]\nsim_a = { path = \"../sim_a\" }\n",
    );
    write(
        root,
        "crates/client_b/src/lib.rs",
        "//! The fixture client.\n\n/// The value, shown.\npub fn shown() -> u32 {\n    sim_a::value()\n}\n",
    );
    write(
        root,
        "crates/client_b/tests/headless_tests.rs",
        COUNTING_TEST,
    );
    write(root, "crates/gate/suites.ron", CATALOG);
    write(root, ".gitignore", "/target\n");
    run(root, "cargo", &["generate-lockfile", "--offline"]);
    commit(root, "fixture");
}

/// A gate command in `work` with a private lock, stamp, log and target directory under `dir`;
/// returns whether it was green and what it printed.
fn gate(dir: &Path, work: &Path, args: &[&str], env: &[(&str, &str)]) -> (bool, String) {
    let mut command = Command::new(env!("CARGO_BIN_EXE_gate"));
    command
        .args(args)
        .current_dir(work)
        .env(LOCK_PATH_VAR, dir.join("gate.lock"))
        .env_remove(HELD_VAR)
        .env_remove("SPACE_SCUFFLE_GATE_JOBS")
        .env_remove("SPACE_SCUFFLE_GATE_SHARD")
        .env_remove("SPACE_SCUFFLE_GATE_NO_BOUNDARY")
        .env("CARGO_TARGET_DIR", dir.join("target"))
        .env("BOUNDARY_DIR", dir);
    for (name, value) in env {
        command.env(name, value);
    }
    let output = command
        .output()
        .expect("invariant: the gate binary was built");
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    (output.status.success(), text)
}

/// `cargo gate explain main --tier package` in `work`.
fn explain(dir: &Path, work: &Path, extra: &[&str], env: &[(&str, &str)]) -> String {
    let mut args = vec!["explain", "main", "--tier", "package"];
    args.extend_from_slice(extra);
    let (green, text) = gate(dir, work, &args, env);
    assert!(green, "explain failed:\n{text}");
    text
}

/// The fixture on a branch `work` with `edit` applied and committed.
fn changed_fixture(edit: impl FnOnce(&Path)) -> (tempfile::TempDir, std::path::PathBuf) {
    let dir = tempfile::tempdir().expect("invariant: a temporary directory");
    let work = dir.path().join("repo");
    fixture_repository(&work);
    run(&work, "git", &["checkout", "--quiet", "-b", "work"]);
    edit(&work);
    commit(&work, "change");
    (dir, work)
}

/// A body-only change of `sim_a::value`.
fn body_only(work: &Path) {
    write(
        work,
        "crates/sim_a/src/lib.rs",
        &SIM_LIB.replace("    1\n", "    2\n"),
    );
}

#[test]
fn t_b1_a_body_only_change_prunes_the_downstream_target_and_runs_the_digest() {
    let (dir, work) = changed_fixture(body_only);
    let text = explain(dir.path(), &work, &[], &[]);
    assert!(text.contains("Boundary: stable"), "{text}");
    assert!(
        text.contains(
            "Pruned by the boundary (1):\n  client_b/headless_tests  downstream of sim_a"
        ),
        "{text}"
    );
    let digest = text
        .lines()
        .find(|line| line.trim_start().starts_with("sim_a/digest_tests"))
        .unwrap_or_default();
    assert!(digest.contains("boundary digest"), "{text}");
}

#[test]
fn t_b2_a_signature_change_prunes_nothing_and_names_the_crate() {
    // `explain` builds nothing, so the client need not compile against the new signature.
    let (dir, work) = changed_fixture(|work| {
        write(
            work,
            "crates/sim_a/src/lib.rs",
            &SIM_LIB.replace("-> u32", "-> u64"),
        );
    });
    let text = explain(dir.path(), &work, &[], &[]);
    assert!(text.contains("cause F-4: API of sim_a changed"), "{text}");
    assert!(!text.contains("Pruned by the boundary"), "{text}");

    let (dir, work) = changed_fixture(|work| {
        write(
            work,
            "crates/sim_a/src/lib.rs",
            &format!("{SIM_LIB}\n/// New.\npub fn added() {{}}\n"),
        );
    });
    let text = explain(dir.path(), &work, &[], &[]);
    assert!(text.contains("cause F-4: API of sim_a changed"), "{text}");
    assert!(text.contains("client_b/headless_tests"), "{text}");
    assert!(!text.contains("Pruned by the boundary"), "{text}");
}

#[test]
fn t_b3_a_changed_digest_file_prunes_nothing() {
    let (dir, work) = changed_fixture(|work| {
        body_only(work);
        write(
            work,
            "crates/sim_a/tests/fixtures/digest.ron",
            "(digest: 2)\n",
        );
    });
    let text = explain(dir.path(), &work, &[], &[]);
    assert!(text.contains("cause F-5: digest file changed"), "{text}");
    assert!(!text.contains("Pruned by the boundary"), "{text}");
}

#[test]
fn t_b4_no_boundary_prunes_nothing() {
    let (dir, work) = changed_fixture(body_only);
    for (extra, env) in [
        (&["--no-boundary"][..], &[][..]),
        (&[][..], &[("SPACE_SCUFFLE_GATE_NO_BOUNDARY", "1")][..]),
    ] {
        let text = explain(dir.path(), &work, extra, env);
        assert!(text.contains("cause F-1: --no-boundary"), "{text}");
        assert!(!text.contains("Pruned by the boundary"), "{text}");
        assert!(text.contains("client_b/headless_tests"), "{text}");
    }
}

/// How often the test executable of crate `name` ran.
fn runs(dir: &Path, name: &str) -> usize {
    std::fs::read_to_string(dir.join(format!("{name}.runs"))).map_or(0, |text| text.len())
}

#[test]
fn t_b5_a_full_after_a_pruned_package_runs_the_pruned_target() {
    let (dir, work) = changed_fixture(body_only);
    let common = ["--jobs", "1", "--memory-ceiling-gib", "1000", "--stamp-dir"];
    let stamps = dir.path().join("stamps");
    let logs = dir.path().join("logs");
    let tier_args = |tier: &'static str| -> Vec<String> {
        let mut args: Vec<String> = std::iter::once(tier)
            .chain(common)
            .map(str::to_string)
            .collect();
        args.push(stamps.display().to_string());
        args.push("--log-dir".to_string());
        args.push(logs.join(tier).display().to_string());
        args
    };
    let package = tier_args("package");
    let package: Vec<&str> = package.iter().map(String::as_str).collect();
    let (green, text) = gate(dir.path(), &work, &package, &[]);
    assert!(green, "package must pass:\n{text}");
    assert_eq!(runs(dir.path(), "headless_tests"), 0, "pruned:\n{text}");
    assert_eq!(runs(dir.path(), "digest_tests"), 1, "{text}");

    let tree = run(&work, "git", &["rev-parse", "HEAD^{tree}"]);
    let stamp = Stamp::read(&stamps, tree.trim(), Tier::Package)
        .expect("invariant: the stamp directory is readable")
        .expect("package wrote its stamp");
    assert_eq!(stamp.boundary_skipped, ["client_b/headless_tests"]);

    let full = tier_args("full");
    let full: Vec<&str> = full.iter().map(String::as_str).collect();
    let (green, text) = gate(dir.path(), &work, &full, &[]);
    assert!(green, "full must pass:\n{text}");
    assert_eq!(
        runs(dir.path(), "headless_tests"),
        1,
        "full must run the target package pruned:\n{text}"
    );
}

/// The repository this test was built from.
fn repository_root() -> std::path::PathBuf {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    manifest
        .ancestors()
        .nth(2)
        .map_or_else(|| manifest.to_path_buf(), Path::to_path_buf)
}

/// The targets an `explain` report lists under "Targets (n):", with their reasons.
fn listed_targets(text: &str) -> Vec<(String, String)> {
    let Some(start) = text.find("\nTargets (") else {
        return Vec::new();
    };
    text[start..]
        .lines()
        .skip(2)
        .take_while(|line| line.starts_with("  "))
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            let name = fields.next()?.to_string();
            let _class = fields.next()?;
            Some((name, fields.collect::<Vec<_>>().join(" ")))
        })
        .collect()
}

/// The targets an `explain` report lists under "Pruned by the boundary".
fn pruned_targets(text: &str) -> BTreeSet<String> {
    let Some(start) = text.find("Pruned by the boundary (") else {
        return BTreeSet::new();
    };
    text[start..]
        .lines()
        .skip(1)
        .take_while(|line| line.starts_with("  "))
        .filter_map(|line| line.split_whitespace().next().map(str::to_string))
        .collect()
}

#[test]
fn t_b6_on_this_repository_a_body_only_sim_core_change_prunes_only_contract_targets() {
    let dir = tempfile::tempdir().expect("invariant: a temporary directory");
    let clone = dir.path().join("clone");
    let source = repository_root();
    let head = run(&source, "git", &["rev-parse", "HEAD"]);
    run(
        dir.path(),
        "git",
        &[
            "clone",
            "--quiet",
            "--shared",
            "--no-checkout",
            &source.display().to_string(),
            "clone",
        ],
    );
    // Only the workspace's manifests and crates: what `cargo metadata` and the source index read.
    run(
        &clone,
        "git",
        &[
            "sparse-checkout",
            "set",
            "--no-cone",
            "/*",
            "!/*/",
            "/crates/",
        ],
    );
    run(
        &clone,
        "git",
        &["checkout", "--quiet", "-b", "main", head.trim()],
    );
    let catalog_path = clone.join("crates/gate/suites.ron");
    let catalog = std::fs::read_to_string(&catalog_path).expect("invariant: the catalog exists");
    assert!(
        catalog.contains("    boundary: None,\n"),
        "the repository's section is off"
    );
    // The digest test does not exist before WP-B2; an existing target and file stand in.
    let enabled = catalog.replace(
        "    boundary: None,\n",
        "    boundary: Some((guarded: [\"sim_types\", \"sim_map\", \"sim_core\"],\n\
         pruned: [\"client\", \"asset_baker\", \"client_diagnostics\"],\n\
         digest_target: \"sim_core/golden_replay_tests\",\n\
         digest_file: \"crates/sim_core/Cargo.toml\")),\n",
    );
    std::fs::write(&catalog_path, enabled).expect("invariant: writable");
    commit(&clone, "enable the boundary section in the clone only");
    run(&clone, "git", &["checkout", "--quiet", "-b", "work"]);
    let lib = clone.join("crates/sim_core/src/lib.rs");
    let text = std::fs::read_to_string(&lib).expect("invariant: sim_core has a lib.rs");
    std::fs::write(
        &lib,
        format!("{text}\n// A body-only change: a private function.\n#[allow(dead_code)]\nfn boundary_probe() -> u8 {{\n    1\n}}\n"),
    )
    .expect("invariant: writable");
    commit(&clone, "body-only sim_core change");

    let plain = explain(dir.path(), &clone, &["--no-boundary"], &[]);
    let judged = explain(dir.path(), &clone, &[], &[]);
    assert!(judged.contains("Boundary: stable"), "{judged}");
    let pruned_crates = ["client", "asset_baker", "client_diagnostics"];
    let expected: BTreeSet<String> = listed_targets(&plain)
        .into_iter()
        .filter(|(name, reasons)| {
            let package = name.split('/').next().unwrap_or_default();
            pruned_crates.contains(&package)
                && reasons
                    .split("; ")
                    .all(|reason| reason.starts_with("downstream of sim_"))
        })
        .map(|(name, _)| name)
        .collect();
    assert!(
        !expected.is_empty(),
        "sim_core's contracts select client-side targets:\n{plain}"
    );
    assert_eq!(pruned_targets(&judged), expected, "{judged}");
    let kept: BTreeSet<String> = listed_targets(&judged)
        .into_iter()
        .map(|(name, _)| name)
        .collect();
    for (name, _) in listed_targets(&plain) {
        assert!(
            kept.contains(&name) || expected.contains(&name),
            "{name} was neither kept nor pruned by reason:\n{judged}"
        );
    }
    assert!(kept.contains("sim_core/golden_replay_tests"), "{judged}");
}
