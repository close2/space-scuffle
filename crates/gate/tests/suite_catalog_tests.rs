//! Charter check C22: `crates/gate/suites.ron` describes this repository.
//!
//! # Responsibility
//! Holds the suite catalog to the workspace (blueprint §5.4): every target it names exists and
//! every class group has a member; every file that runs GPU children or valgrind is classed
//! `gpu` or `valgrind`, and every `gpu` target really uses the harness; every downstream contract
//! points into a reverse dependency; the `sim_fixtures` contract is the computed `@callers`, and
//! the computation equals an independent scan of the targets whose code calls `sim_fixtures::`; every glob matches a tracked file; every tracked path is covered
//! by some entry; `full` selects every test target `cargo metadata` lists; and the shards of CI's
//! matrix (`.github/workflows/ci.yml`) together select each of them exactly once, under a
//! per-target memory limit that leaves the runner room; and a `boundary` section guards exactly
//! the simulation crates, prunes only existing crates and names an existing digest target and
//! file (plan 2026-12-19-gate-boundary-and-sim-split D-6).
//!
//! # How it fits
//! The selection trusts the catalog; this test is why it may. A new GPU test file, a renamed
//! target or a new top-level directory fails here, in the same `cargo test` run that would
//! otherwise silently select too little or the complete suite.
//!
//! # Invariants
//! - Every test reports all of its findings at once, one per line.
//! - The repository is the checkout this test was built from (`CARGO_MANIFEST_DIR`).

use gate::{
    build_invocations, invokes_valgrind, mentions_path_root, select, shard_selection,
    uses_gpu_harness, CompleteCause, GateError, Git, Inputs, Shard, SourceIndex, SuiteCatalog,
    TargetId, TargetRef, TestClass, Tier, Workspace, CALLERS, CATALOG_PATH,
};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// The repository root, two levels above this crate.
fn root() -> PathBuf {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    manifest
        .ancestors()
        .nth(2)
        .map_or_else(|| manifest.to_path_buf(), Path::to_path_buf)
}

/// The repository's catalog, workspace, sources and tracked files.
struct Repo {
    root: PathBuf,
    catalog: SuiteCatalog,
    workspace: Workspace,
    sources: SourceIndex,
    tracked: BTreeSet<String>,
}

impl Repo {
    fn load() -> Result<Self, GateError> {
        let root = root();
        let workspace = Workspace::load(&root)?;
        let sources = SourceIndex::build(&root, &workspace)?;
        let tracked = Git::discover(&root)?.tracked_files()?;
        Ok(Self {
            catalog: SuiteCatalog::load(&root)?,
            workspace,
            sources,
            tracked,
            root,
        })
    }

    fn inputs(&self) -> Inputs<'_> {
        Inputs {
            catalog: &self.catalog,
            workspace: &self.workspace,
            sources: &self.sources,
            boundary: None,
        }
    }

    /// Every reference the catalog makes, with where it makes it.
    fn references(&self) -> Vec<(String, TargetRef)> {
        let mut out: Vec<(String, TargetRef)> = Vec::new();
        out.extend(
            self.catalog
                .always
                .iter()
                .map(|r| ("always".to_string(), r.clone())),
        );
        out.extend(
            self.catalog
                .targets
                .keys()
                .map(|id| ("targets".to_string(), TargetRef::Target(id.clone()))),
        );
        for rule in &self.catalog.rules {
            let place = format!("rule `{}`", rule.name);
            out.extend(rule.targets.iter().map(|r| (place.clone(), r.clone())));
        }
        for (krate, list) in &self.catalog.downstream {
            let place = format!("downstream `{krate}`");
            out.extend(
                list.iter()
                    .filter(|r| **r != TargetRef::Callers)
                    .map(|r| (place.clone(), r.clone())),
            );
        }
        out
    }
}

/// Whether `path` is a Rust source file.
fn is_rust(path: &str) -> bool {
    Path::new(path).extension().is_some_and(|ext| ext == "rs")
}

/// Fails with every finding, or passes when there are none.
fn assert_clean(what: &str, findings: &[String]) {
    assert!(
        findings.is_empty(),
        "C22 {what}: {} finding(s)\n{}",
        findings.len(),
        findings.join("\n")
    );
}

#[test]
fn every_named_target_and_crate_exists_and_every_class_group_has_a_member() -> Result<(), GateError>
{
    let repo = Repo::load()?;
    let mut findings = Vec::new();
    for (place, reference) in repo.references() {
        match repo.catalog.resolve(&reference, &repo.workspace) {
            Ok(ids) if ids.is_empty() => {
                findings.push(format!(
                    "{place}: `{reference}` names a class with no member"
                ));
            }
            Ok(_) => {}
            Err(error) => findings.push(format!("{place}: {error}")),
        }
    }
    let crates = repo.catalog.rules.iter().flat_map(|rule| {
        rule.crates
            .iter()
            .map(move |krate| (format!("rule `{}`", rule.name), krate))
    });
    for (place, krate) in crates {
        if repo.workspace.package(krate).is_none() {
            findings.push(format!("{place}: `{krate}` is not a workspace crate"));
        }
    }
    assert_clean("names", &findings);
    Ok(())
}

#[test]
fn every_gpu_and_valgrind_file_is_classed_and_every_gpu_target_uses_the_harness(
) -> Result<(), GateError> {
    let repo = Repo::load()?;
    let mut findings = Vec::new();
    let mut harness_users: BTreeSet<TargetId> = BTreeSet::new();
    for file in repo.sources.all_files().iter().filter(|f| is_rust(f)) {
        let full = repo.root.join(file);
        let text = std::fs::read_to_string(&full).map_err(|source| GateError::Io {
            path: full.clone(),
            source,
        })?;
        let gpu = uses_gpu_harness(&text);
        let valgrind = invokes_valgrind(&text);
        for target in repo.sources.targets_of(file) {
            let class = repo.catalog.class_of(&target);
            if gpu {
                harness_users.insert(target.clone());
            }
            if gpu && class != TestClass::Gpu {
                findings.push(format!(
                    "{file} runs GPU children, so `{target}` must be classed Gpu, not {class}"
                ));
            }
            if valgrind && class != TestClass::Valgrind {
                findings.push(format!(
                    "{file} starts valgrind, so `{target}` must be classed Valgrind, not {class}"
                ));
            }
        }
    }
    for (target, entry) in &repo.catalog.targets {
        if entry.class == TestClass::Gpu && !harness_users.contains(target) {
            findings.push(format!(
                "`{target}` is classed Gpu, but none of its files uses the GPU harness"
            ));
        }
    }
    assert_clean("classes", &findings);
    Ok(())
}

#[test]
fn downstream_contracts_point_into_reverse_dependencies() -> Result<(), GateError> {
    let repo = Repo::load()?;
    let mut findings = Vec::new();
    for (krate, list) in &repo.catalog.downstream {
        if repo.workspace.package(krate).is_none() {
            findings.push(format!("downstream key `{krate}` is not a workspace crate"));
            continue;
        }
        let reverse = repo.workspace.reverse_dependencies(krate);
        let mut packages: BTreeSet<String> = BTreeSet::new();
        for reference in list {
            match reference {
                TargetRef::Callers => packages.extend(
                    repo.sources
                        .callers_of(krate)
                        .into_iter()
                        .map(|id| id.package),
                ),
                other => packages.extend(other.package().map(ToString::to_string)),
            }
        }
        for package in packages {
            if !reverse.contains(&package) {
                findings.push(format!(
                    "downstream `{krate}`: `{package}` does not depend on it"
                ));
            }
        }
    }
    assert_clean("downstream", &findings);
    Ok(())
}

#[test]
fn the_sim_fixtures_contract_is_computed_from_its_callers() -> Result<(), GateError> {
    let repo = Repo::load()?;
    assert_eq!(
        repo.catalog.downstream.get("sim_fixtures"),
        Some(&vec![TargetRef::Callers]),
        "downstream `sim_fixtures` must be [\"{CALLERS}\"]"
    );
    // The oracle: an independent scan of every target's files, not the index's own pass.
    let mut scanned = BTreeSet::new();
    for target in repo.workspace.test_targets() {
        if target.id.package == "sim_fixtures" {
            continue;
        }
        for file in repo.sources.files_of(&target.id) {
            let full = repo.root.join(&file);
            let text = std::fs::read_to_string(&full).unwrap_or_default();
            if is_rust(&file) && mentions_path_root(&text, "sim_fixtures") {
                scanned.insert(target.id.clone());
            }
        }
    }
    let computed = repo.sources.callers_of("sim_fixtures");
    let mut findings: Vec<String> = scanned
        .difference(&computed)
        .map(|id| format!("`{id}` calls sim_fixtures:: but `callers_of` omits it"))
        .collect();
    findings.extend(
        computed
            .difference(&scanned)
            .map(|id| format!("`callers_of` lists `{id}`, which does not call sim_fixtures::")),
    );
    assert_clean("sim_fixtures contract", &findings);
    assert!(
        scanned.len() >= 50,
        "about 80 targets call sim_fixtures, found {}",
        scanned.len()
    );
    Ok(())
}

#[test]
fn callers_is_accepted_only_as_a_downstream_value() -> Result<(), GateError> {
    let repo = Repo::load()?;
    let full = repo.root.join(CATALOG_PATH);
    let text = std::fs::read_to_string(&full).map_err(|source| GateError::Io {
        path: full.clone(),
        source,
    })?;
    let path = Path::new(CATALOG_PATH);
    let in_always = text.replacen(
        "\"workspace_checks/@fast\",\n    ],",
        "\"workspace_checks/@fast\",\n        \"@callers\",\n    ],",
        1,
    );
    assert_ne!(in_always, text, "the `always` list must be found");
    assert!(matches!(
        SuiteCatalog::parse(&in_always, path),
        Err(GateError::Catalog(_))
    ));
    let in_rule = text.replacen("targets: [\"client/@gpu\"]", "targets: [\"@callers\"]", 1);
    assert_ne!(in_rule, text, "a rule's targets must be found");
    assert!(matches!(
        SuiteCatalog::parse(&in_rule, path),
        Err(GateError::Catalog(_))
    ));
    for (krate, list) in &repo.catalog.downstream {
        if list.contains(&TargetRef::Callers) {
            assert_eq!(
                krate, "sim_fixtures",
                "`@callers` is not offered for `{krate}`: every client target names it"
            );
        }
    }
    Ok(())
}

#[test]
fn every_glob_matches_a_tracked_file() -> Result<(), GateError> {
    let repo = Repo::load()?;
    let catalog = &repo.catalog;
    let mut globs: Vec<(String, &gate::Glob)> = Vec::new();
    globs.extend(catalog.global.iter().map(|g| ("global".to_string(), g)));
    globs.extend(catalog.docs.iter().map(|g| ("docs".to_string(), g)));
    for (id, entry) in &catalog.targets {
        globs.extend(
            entry
                .triggers
                .iter()
                .map(|g| (format!("triggers of {id}"), g)),
        );
    }
    for rule in &catalog.rules {
        globs.extend(
            rule.paths
                .iter()
                .map(|g| (format!("rule `{}`", rule.name), g)),
        );
    }
    for command in &catalog.commands {
        globs.extend(
            command
                .paths
                .iter()
                .map(|g| (format!("command `{}`", command.name), g)),
        );
    }
    let findings: Vec<String> = globs
        .into_iter()
        .filter(|(_, glob)| !repo.tracked.iter().any(|path| glob.matches(path)))
        .map(|(place, glob)| format!("{place}: `{glob}` matches no tracked file"))
        .collect();
    assert_clean("globs", &findings);
    Ok(())
}

#[test]
fn every_tracked_path_is_covered_by_a_catalog_entry() -> Result<(), GateError> {
    let repo = Repo::load()?;
    let mut findings = Vec::new();
    for path in &repo.tracked {
        let selection = select(
            Tier::Package,
            repo.inputs(),
            &BTreeSet::from([path.clone()]),
        )?;
        if let Some(CompleteCause::Unmatched { .. }) = selection.complete {
            findings.push(format!(
                "{path}: no catalog entry covers it, so a change to it selects the complete suite"
            ));
        }
    }
    assert_clean("coverage", &findings);
    Ok(())
}

#[test]
fn full_selects_every_test_target_cargo_lists() -> Result<(), GateError> {
    let repo = Repo::load()?;
    let full = select(Tier::Full, repo.inputs(), &BTreeSet::new())?;
    let listed: BTreeSet<TargetId> = repo
        .workspace
        .test_targets()
        .map(|t| t.id.clone())
        .collect();
    let selected: BTreeSet<TargetId> = full.targets.keys().cloned().collect();
    assert_eq!(selected, listed);
    assert!(
        listed.len() >= 150,
        "the workspace has about 150 test targets, found {}",
        listed.len()
    );
    assert_eq!(full.commands.len(), repo.catalog.commands.len());
    let builds = build_invocations(&selected, full.complete.is_some());
    assert_eq!(builds.len(), 1);
    assert!(builds[0].contains(&"--workspace".to_string()));
    Ok(())
}

/// The shards of the `shard:` matrix line of the CI workflow `text`, such as
/// `shard: ["1/4", "2/4", "3/4", "4/4"]`.
fn ci_matrix_shards(text: &str) -> Result<Vec<Shard>, GateError> {
    let line = text
        .lines()
        .map(str::trim)
        .find_map(|line| line.strip_prefix("shard: ["))
        .ok_or_else(|| GateError::Catalog("ci.yml has no `shard: [...]` matrix".to_string()))?;
    line.trim_end_matches(']')
        .split(',')
        .map(|item| Shard::parse(item.trim().trim_matches('"')))
        .collect()
}

#[test]
fn the_ci_shards_run_every_test_target_exactly_once() -> Result<(), GateError> {
    let repo = Repo::load()?;
    let workflow = repo.root.join(".github/workflows/ci.yml");
    let text = std::fs::read_to_string(&workflow).map_err(|source| GateError::Io {
        path: workflow.clone(),
        source,
    })?;
    let shards = ci_matrix_shards(&text)?;
    let count = u32::try_from(shards.len()).unwrap_or(u32::MAX);
    let indices: Vec<u32> = shards.iter().map(|shard| shard.index()).collect();
    assert_eq!(
        indices,
        (1..=count).collect::<Vec<_>>(),
        "the matrix lists 1/n to n/n"
    );
    assert!(shards.iter().all(|shard| shard.count() == count));
    // The workflow's own lint step runs in the last shard, as the gate's clippy step does.
    let lint_condition = format!("if: matrix.shard == '{count}/{count}'");
    assert!(
        text.lines().any(|line| line.trim() == lint_condition),
        "ci.yml lints in the last shard: `{lint_condition}`"
    );
    let full = select(Tier::Full, repo.inputs(), &BTreeSet::new())?;
    let mut runs: BTreeMap<TargetId, Vec<u32>> = BTreeMap::new();
    for shard in &shards {
        let part = shard_selection(full.clone(), &repo.catalog, *shard)?;
        assert!(!part.targets.is_empty(), "shard {shard} runs nothing");
        assert_eq!(
            part.commands.is_empty(),
            !shard.is_last(),
            "only the last shard runs the catalog commands"
        );
        for id in part.targets.keys() {
            runs.entry(id.clone()).or_default().push(shard.index());
        }
    }
    let findings: Vec<String> = full
        .targets
        .keys()
        .filter_map(|id| match runs.get(id).map(Vec::as_slice) {
            Some([_]) => None,
            Some(many) => Some(format!("{id} runs in shards {many:?}")),
            None => Some(format!("{id} runs in no shard")),
        })
        .collect();
    assert_clean("CI shards", &findings);
    assert_eq!(runs.len(), full.targets.len());
    Ok(())
}

/// The memory of CI's runner class in GiB, as GitHub documents it (`ci.yml`, step "Runner memory
/// and CPUs").
const CI_RUNNER_GIB: f64 = 16.0;

/// What the per-target limit leaves below [`CI_RUNNER_GIB`], in GiB: the runner's own processes
/// (about 1.3 GiB in the job logs) and what a tree can add between two of the gate's one-second
/// scans. The limit counts shared memory, so a lavapipe child's Xvfb images are inside it.
const CI_LIMIT_HEADROOM_GIB: f64 = 3.0;

/// The value of `name: <value>` in the CI workflow `text`, if a line sets it.
fn workflow_env(text: &str, name: &str) -> Option<String> {
    text.lines()
        .map(str::trim)
        .find_map(|line| line.strip_prefix(name)?.strip_prefix(':'))
        .map(|value| value.trim().trim_matches('"').to_string())
}

/// A test executable past the runner's memory takes the whole CI job down, its logs with it
/// (runs 46247520093, 46255211561, 46293107059 and 46296316345: `battle_hud_window_tests`, "The
/// runner has received a shutdown signal"). The full gate on CI therefore runs with a per-target
/// limit far enough below the runner that the gate kills the tree and names it first.
#[test]
fn ci_runs_the_full_gate_with_a_per_target_memory_limit_below_the_runner() -> Result<(), GateError>
{
    let workflow = root().join(".github/workflows/ci.yml");
    let text = std::fs::read_to_string(&workflow).map_err(|source| GateError::Io {
        path: workflow.clone(),
        source,
    })?;
    let value = workflow_env(&text, gate::TARGET_MEMORY_VAR).ok_or_else(|| {
        GateError::Catalog(format!(
            "ci.yml sets no {} for `cargo gate full`",
            gate::TARGET_MEMORY_VAR
        ))
    })?;
    let limit: f64 = value.parse().map_err(|_| {
        GateError::Catalog(format!(
            "{}: `{value}` is not a number",
            gate::TARGET_MEMORY_VAR
        ))
    })?;
    assert!(
        limit > 0.0 && limit <= CI_RUNNER_GIB - CI_LIMIT_HEADROOM_GIB,
        "the per-target limit {limit} GiB must leave {CI_LIMIT_HEADROOM_GIB} GiB of the \
         {CI_RUNNER_GIB} GiB runner"
    );
    assert_eq!(
        workflow_env(
            "        SPACE_SCUFFLE_GATE_TARGET_MEMORY_GIB: \"10\"\n",
            gate::TARGET_MEMORY_VAR
        ),
        Some("10".to_string())
    );
    Ok(())
}

/// The `exclusive: true` entries of catalog `text` whose line, or the comment lines right above
/// it, name no evidence: a `docs/evidence/` file, a `.log` or a `lanes.tsv`.
fn exclusive_without_evidence(text: &str) -> Vec<String> {
    let lines: Vec<&str> = text.lines().collect();
    let names_evidence = |line: &str| {
        line.split_once("//").is_some_and(|(_, comment)| {
            comment.contains("docs/evidence/")
                || comment.contains(".log")
                || comment.contains("lanes.tsv")
        })
    };
    let mut findings = Vec::new();
    for (index, line) in lines.iter().enumerate() {
        if !line
            .split("//")
            .next()
            .unwrap_or("")
            .contains("exclusive: true")
        {
            continue;
        }
        let mut comments_above = lines[..index]
            .iter()
            .rev()
            .take_while(|above| above.trim_start().starts_with("//"));
        if !names_evidence(line) && !comments_above.any(|above| names_evidence(above)) {
            findings.push(format!("line {}: {}", index + 1, line.trim()));
        }
    }
    findings
}

#[test]
fn every_exclusive_target_names_its_evidence_in_a_comment() -> Result<(), GateError> {
    let repo = Repo::load()?;
    let full = repo.root.join(CATALOG_PATH);
    let text = std::fs::read_to_string(&full).map_err(|source| GateError::Io {
        path: full.clone(),
        source,
    })?;
    assert_clean("exclusive evidence", &exclusive_without_evidence(&text));
    let bare = "    \"a/x_tests\": (class: Slow, exclusive: true),\n";
    assert_eq!(
        exclusive_without_evidence(bare).len(),
        1,
        "the check finds a bare mark"
    );
    let cited = "    // Fails under load: docs/evidence/2026-11-12-gate-lanes.md.\n    \"a/x_tests\": (class: Slow, exclusive: true),\n";
    assert_eq!(exclusive_without_evidence(cited), Vec::<String>::new());
    Ok(())
}

/// The crates `pub const SIMULATION_CRATES` lists in `crates/workspace_checks/src/checks.rs`,
/// read as text: the gate depends on no workspace crate (charter §5).
fn simulation_crates(root: &Path) -> Result<BTreeSet<String>, GateError> {
    let path = root.join("crates/workspace_checks/src/checks.rs");
    let text = std::fs::read_to_string(&path).map_err(|source| GateError::Io {
        path: path.clone(),
        source,
    })?;
    let line = text
        .lines()
        .find(|line| line.starts_with("pub const SIMULATION_CRATES"))
        .ok_or_else(|| {
            GateError::Catalog(format!("{} has no SIMULATION_CRATES", path.display()))
        })?;
    let list = line
        .split_once('=')
        .map(|(_, list)| list)
        .ok_or_else(|| GateError::Catalog(format!("malformed SIMULATION_CRATES: {line}")))?;
    Ok(list
        .split('"')
        .skip(1)
        .step_by(2)
        .map(str::to_string)
        .collect())
}

/// The findings of plan 2026-12-19-gate-boundary-and-sim-split D-6 for a `boundary` section:
/// `guarded` is exactly the simulation crates, every `pruned` crate exists, and the digest target
/// and file exist.
fn boundary_findings(
    spec: &gate::BoundarySpec,
    workspace: &Workspace,
    simulation: &BTreeSet<String>,
    tracked: &BTreeSet<String>,
) -> Vec<String> {
    let mut findings = Vec::new();
    let guarded: BTreeSet<String> = spec.guarded.iter().cloned().collect();
    if guarded != *simulation || guarded.len() != spec.guarded.len() {
        findings.push(format!(
            "boundary: guarded {:?} is not SIMULATION_CRATES {simulation:?}",
            spec.guarded
        ));
    }
    for krate in &spec.pruned {
        if workspace.package(krate).is_none() {
            findings.push(format!(
                "boundary: pruned crate `{krate}` is not a workspace crate"
            ));
        }
    }
    if !workspace
        .test_targets()
        .any(|target| target.id == spec.digest_target)
    {
        findings.push(format!(
            "boundary: digest target {} is not a workspace test target",
            spec.digest_target
        ));
    }
    if !tracked.contains(&spec.digest_file) {
        findings.push(format!(
            "boundary: digest file {} is not a tracked file",
            spec.digest_file
        ));
    }
    findings
}

#[test]
fn the_boundary_section_names_the_simulation_crates_and_an_existing_digest() -> Result<(), GateError>
{
    let repo = Repo::load()?;
    let simulation = simulation_crates(&repo.root)?;
    assert_eq!(
        simulation.len(),
        3,
        "SIMULATION_CRATES parsed as {simulation:?}"
    );
    // The section is `None` until WP-B3 enables the skip; the check then holds it to D-6.
    let findings = repo
        .catalog
        .boundary
        .as_ref()
        .map_or_else(Vec::new, |spec| {
            boundary_findings(spec, &repo.workspace, &simulation, &repo.tracked)
        });
    assert_clean("boundary section", &findings);

    // The same check on fixture sections, against this repository.
    let parse = |section: &str| {
        let text = format!("SuiteCatalog(global: [], docs: [], boundary: Some(({section})))");
        SuiteCatalog::parse(&text, Path::new("fixture.ron"))
    };
    let good = parse(
        r#"guarded: ["sim_types", "sim_map", "sim_core"], pruned: ["client", "asset_baker"],
           digest_target: "sim_core/lib", digest_file: "crates/sim_core/Cargo.toml""#,
    )?;
    let spec = good
        .boundary
        .ok_or_else(|| GateError::Catalog("the fixture section was dropped".to_string()))?;
    assert_eq!(
        boundary_findings(&spec, &repo.workspace, &simulation, &repo.tracked),
        Vec::<String>::new()
    );
    let bad = parse(
        r#"guarded: ["sim_types", "sim_core"], pruned: ["client", "no_such_crate"],
           digest_target: "sim_core/no_such_tests", digest_file: "crates/sim_core/none.ron""#,
    )?;
    let spec = bad
        .boundary
        .ok_or_else(|| GateError::Catalog("the fixture section was dropped".to_string()))?;
    let findings = boundary_findings(&spec, &repo.workspace, &simulation, &repo.tracked);
    assert_eq!(findings.len(), 4, "{findings:#?}");
    Ok(())
}
