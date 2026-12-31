//! Behaviour of the selection on the real catalog and workspace, through the public API.
//!
//! # Responsibility
//! Pins the tier semantics of blueprint §3.3 to concrete changes of this repository: a simulation
//! change, an `asset_baker` change, a headless client change, a renderer change, a shader change,
//! a support-file change, a shipped-atlas change, a docs-only change and a workspace-wide change.
//! It also pins which drifts let a green stamp carry over to a new tree (Q0250 (a)): a docs-only
//! drift does; a code, asset, shader, manifest, lockfile, catalog or renamed-into-trigger drift
//! does not; and with no stamp in the history the tier runs as before.
//! Each test names the targets that must and must not be selected, so a catalog edit that
//! silently drops a contract fails here.
//!
//! # How it fits
//! `suite_catalog_tests.rs` (check C22) proves the catalog is consistent with the repository;
//! this file proves it selects what the blueprint promises. Both read the checkout they were
//! built from and start no test themselves.
//!
//! # Invariants
//! - The paths used are real files of the repository; the tests check that before selecting.
//!   The drift tests are the exception: a drift names paths as a diff does, removed ones too.

use gate::{
    capture, find_carry, select, select_change, selects_only_docs_work, BranchCommit, Change,
    ChangeSpec, ClippyScope, CompleteCause, FileVersions, GateError, Git, Inputs, Reason,
    Selection, SourceIndex, Stamp, StampTarget, SuiteCatalog, TargetId, TestClass, Tier, Workspace,
    CARRY_HISTORY_LIMIT, CATALOG_PATH, LOCKFILE_PATH,
};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// The repository root, two levels above this crate.
fn root() -> PathBuf {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    manifest
        .ancestors()
        .nth(2)
        .map_or_else(|| manifest.to_path_buf(), Path::to_path_buf)
}

/// The real catalog, workspace and sources.
struct Repo {
    catalog: SuiteCatalog,
    workspace: Workspace,
    sources: SourceIndex,
}

impl Repo {
    fn load() -> Result<Self, GateError> {
        let root = root();
        let workspace = Workspace::load(&root)?;
        Ok(Self {
            catalog: SuiteCatalog::load(&root)?,
            sources: SourceIndex::build(&root, &workspace)?,
            workspace,
        })
    }

    /// The targets a complete `package` selection holds: every test target but the catalog's
    /// `full_only` ones, which only `full` runs (Q0252 item 4).
    fn package_complete_count(&self) -> usize {
        self.workspace
            .test_targets()
            .filter(|target| !self.catalog.full_only_of(&target.id))
            .count()
    }

    /// The selection of `tier` for `paths`, which must exist in the checkout.
    fn select(&self, tier: Tier, paths: &[&str]) -> Result<Selection, GateError> {
        for path in paths {
            assert!(root().join(path).exists(), "{path} must be a real file");
        }
        let inputs = Inputs {
            catalog: &self.catalog,
            workspace: &self.workspace,
            sources: &self.sources,
            boundary: None,
        };
        let changed = paths.iter().map(ToString::to_string).collect();
        select(tier, inputs, &changed)
    }

    /// The selection of `tier` for `paths`, with both versions of the files in `contents`.
    fn select_change<const N: usize>(
        &self,
        tier: Tier,
        paths: &[&str],
        contents: [(&str, FileVersions); N],
    ) -> Result<Selection, GateError> {
        for path in paths {
            assert!(root().join(path).exists(), "{path} must be a real file");
        }
        let inputs = Inputs {
            catalog: &self.catalog,
            workspace: &self.workspace,
            sources: &self.sources,
            boundary: None,
        };
        let change = Change {
            paths: paths.iter().map(ToString::to_string).collect(),
            contents: contents
                .into_iter()
                .map(|(path, versions)| (path.to_string(), versions))
                .collect(),
        };
        select_change(tier, inputs, &change)
    }
}

/// The target named `crate/name` as written in the catalog.
fn id(text: &str) -> TargetId {
    match text.split_once('/') {
        Some((package, "lib")) => TargetId::lib(package),
        Some((package, name)) => TargetId::test(package, name),
        None => TargetId::lib(text),
    }
}

fn has(selection: &Selection, target: &str) -> bool {
    selection.targets.contains_key(&id(target))
}

fn count(selection: &Selection, class: TestClass) -> usize {
    selection
        .targets
        .values()
        .filter(|s| s.class == class)
        .count()
}

/// The selected targets of `class`.
fn of_class(selection: &Selection, class: TestClass) -> BTreeSet<TargetId> {
    selection
        .targets
        .iter()
        .filter(|(_, s)| s.class == class)
        .map(|(target, _)| target.clone())
        .collect()
}

/// Every GPU binary of the workspace: the test targets of `cargo metadata` that the catalog
/// classes [`TestClass::Gpu`]. Deriving the expectation keeps these tests true when a GPU binary
/// is added; `suite_catalog_tests.rs` (C22) proves the catalog classes every GPU binary.
fn gpu_binaries(repo: &Repo) -> BTreeSet<TargetId> {
    repo.workspace
        .test_targets()
        .filter(|target| repo.catalog.class_of(&target.id) == TestClass::Gpu)
        .map(|target| target.id.clone())
        .collect()
}

/// A floor under [`gpu_binaries`], so an empty or truncated catalog cannot pass vacuously:
/// 25 client GPU binaries and 3 in `client_diagnostics` (28 in all) on 2026-11-20.
const MIN_GPU_BINARIES: usize = 20;

/// Asserts that `selection` runs exactly the workspace's GPU binaries, and that there are enough
/// of them for the check to mean something.
fn assert_every_gpu_binary(repo: &Repo, selection: &Selection) {
    let expected = gpu_binaries(repo);
    assert!(
        expected.len() >= MIN_GPU_BINARIES,
        "only {} GPU binaries in the catalog: {expected:#?}",
        expected.len()
    );
    assert_eq!(
        of_class(selection, TestClass::Gpu),
        expected,
        "{selection:#?}"
    );
}

#[test]
fn a_simulation_change_runs_its_crate_contracts_and_goldens_but_no_client_renderer(
) -> Result<(), GateError> {
    let repo = Repo::load()?;
    let selection = repo.select(Tier::Package, &["crates/sim_core/src/lib.rs"])?;
    assert!(selection.complete.is_none());
    for wanted in [
        "sim_core/lib",
        "sim_core/golden_replay_tests",
        "sim_core/sc2_who_wins_matchup_matrix_tests",
        "sim_fixtures/lib",
        "asset_baker/runtime_catalog_tests",
        "client/skirmish_match_tests",
        "client/battle_result_tests",
        "workspace_checks/charter",
    ] {
        assert!(has(&selection, wanted), "{wanted} must be selected");
    }
    for unwanted in [
        "client/lib",
        "client/gpu_validation_tests",
        "sim_map/lib",
        "client/sync_allocation_count_tests",
    ] {
        assert!(
            !has(&selection, unwanted),
            "{unwanted} must not be selected"
        );
    }
    for command in [
        "golden-replay-release",
        "golden-replay-wasm32-wasip1",
        "check-wasm32-unknown-unknown",
    ] {
        assert!(
            selection.commands.contains_key(command),
            "{command} must run"
        );
    }
    assert_eq!(selection.clippy, ClippyScope::Workspace);
    Ok(())
}

#[test]
fn an_asset_baker_change_runs_its_crate_and_the_client_media_contracts() -> Result<(), GateError> {
    let repo = Repo::load()?;
    let selection = repo.select(Tier::Package, &["crates/asset_baker/src/manifest.rs"])?;
    for wanted in [
        "asset_baker/lib",
        "asset_baker/procedural_tests",
        "client/runtime_media_tests",
        "client/lab_scene_tests",
        "client_diagnostics/palette_fixture_tests",
    ] {
        assert!(has(&selection, wanted), "{wanted} must be selected");
    }
    assert!(!has(&selection, "sim_core/lib"));
    assert!(!has(&selection, "client/lib"));
    assert!(
        selection.commands.is_empty(),
        "no golden replay for media code"
    );
    Ok(())
}

#[test]
fn a_headless_client_change_runs_the_battle_drivers_but_no_gpu_binary() -> Result<(), GateError> {
    let repo = Repo::load()?;
    let selection = repo.select(Tier::Package, &["crates/client/src/input_policy.rs"])?;
    assert!(has(&selection, "client/lib"));
    assert!(has(&selection, "client/battle_input_tests"));
    assert!(
        has(&selection, "client_diagnostics/runtime_capture_tests"),
        "downstream fast"
    );
    assert_eq!(count(&selection, TestClass::Gpu), 0, "{selection:#?}");
    assert_eq!(count(&selection, TestClass::Valgrind), 0);
    Ok(())
}

#[test]
fn a_renderer_change_runs_every_client_gpu_binary_and_the_frame_budget() -> Result<(), GateError> {
    let repo = Repo::load()?;
    let selection = repo.select(Tier::Package, &["crates/client/src/bubble_shader.rs"])?;
    assert!(has(&selection, "client/gpu_validation_tests"));
    assert!(has(&selection, "client/terrain_tests"));
    assert!(
        has(&selection, "client_diagnostics/frame_budget_tests"),
        "by trigger"
    );
    assert!(
        has(&selection, "client/weapon_battle_gpu_tests"),
        "a client GPU binary (WP11's staged battle), by its class"
    );
    assert_every_gpu_binary(&repo, &selection);
    assert!(
        !has(&selection, "client/sync_allocation_count_tests"),
        "the valgrind test is full_only (Q0252 item 4): the package tier leaves it out"
    );
    let full = repo.select(Tier::Full, &["crates/client/src/bubble_shader.rs"])?;
    assert!(
        has(&full, "client/sync_allocation_count_tests"),
        "the bubble material the live synchroniser writes is the valgrind test's subject (plan \
         2026-11-29-render-entity-pool §6.1); the full tier runs it"
    );
    Ok(())
}

#[test]
fn the_full_only_target_leaves_package_and_merge_selections_and_stays_in_full(
) -> Result<(), GateError> {
    let repo = Repo::load()?;
    let valgrind = "client/sync_allocation_count_tests";
    for tier in [Tier::Package, Tier::Merge] {
        let sim = repo.select(tier, &["crates/sim_core/src/lib.rs"])?;
        assert!(
            !has(&sim, valgrind),
            "{tier}: a sim_core change leaves the full-only target out"
        );
        assert!(
            has(&sim, "sim_core/golden_replay_tests"),
            "{tier}: the other sim_core targets still run"
        );
    }
    let full = repo.select(Tier::Full, &[])?;
    assert!(has(&full, valgrind), "full runs it");
    assert_eq!(repo.catalog.full_only_targets(), vec![valgrind.to_string()]);
    Ok(())
}

#[test]
fn a_live_sync_change_runs_valgrind_and_the_skirmish() -> Result<(), GateError> {
    let repo = Repo::load()?;
    let selection = repo.select(Tier::Package, &["crates/client/src/presentation.rs"])?;
    assert!(
        !has(&selection, "client/sync_allocation_count_tests"),
        "full_only (Q0252 item 4): the package tier leaves the valgrind test out"
    );
    assert!(repo
        .catalog
        .full_only_of(&TargetId::test("client", "sync_allocation_count_tests")));
    assert!(has(&selection, "client/skirmish_match_tests"));
    assert!(has(&selection, "client/runtime_battle_tests"));
    assert!(!has(&selection, "client/gpu_validation_tests"));
    Ok(())
}

#[test]
fn a_gpu_support_file_selects_every_target_that_loads_it() -> Result<(), GateError> {
    let repo = Repo::load()?;
    let selection = repo.select(Tier::Package, &["crates/client/tests/support/gpu_run.rs"])?;
    assert!(
        has(&selection, "client/weapon_battle_gpu_tests"),
        "it loads the GPU harness"
    );
    let loaders = repo
        .sources
        .targets_of("crates/client/tests/support/gpu_run.rs");
    assert!(
        loaders.len() >= MIN_GPU_BINARIES,
        "the GPU harness is loaded by {loaders:#?}"
    );
    for target in &loaders {
        assert!(
            selection.targets.contains_key(target),
            "{target:?} loads the harness"
        );
    }
    assert_every_gpu_binary(&repo, &selection);
    let harness = repo.select(
        Tier::Package,
        &["crates/client/tests/support/battle_harness.rs"],
    )?;
    assert!(
        has(&harness, "client/skirmish_match_tests"),
        "a gpu target that loads it"
    );
    assert!(
        has(&harness, "client/weapon_battle_gpu_tests"),
        "another gpu target that loads it"
    );
    assert!(
        !has(&harness, "client/gpu_validation_tests"),
        "a gpu target that does not"
    );
    Ok(())
}

#[test]
fn a_shader_change_runs_the_gpu_binaries_without_any_crate_change() -> Result<(), GateError> {
    let repo = Repo::load()?;
    let selection = repo.select(Tier::Package, &["assets/shaders/bubble_dome.wgsl"])?;
    assert!(selection.changed_crates.is_empty());
    assert!(has(&selection, "client/weapon_battle_gpu_tests"));
    assert_every_gpu_binary(&repo, &selection);
    assert!(has(&selection, "client/headless_tests"));
    assert!(!has(&selection, "client/lib"));
    Ok(())
}

/// A shipped atlas changed alone (a media hand-in): every GPU binary and every client target
/// that boots the production client on the shipped assets runs, with no crate changed. WP-H4a's
/// plated atlases turned three GPU targets red that the `media` rule did not name; one of them,
/// `render_pool_gpu_tests`, reached `main` red.
#[test]
fn a_shipped_atlas_change_runs_every_gpu_binary_and_every_client_atlas_reader(
) -> Result<(), GateError> {
    let repo = Repo::load()?;
    let selection = repo.select(Tier::Package, &["assets/textures/cloak_gunship.png"])?;
    assert!(selection.complete.is_none(), "{selection:#?}");
    assert!(selection.commands.is_empty(), "no golden replay for media");
    for escaped in [
        "client/render_pool_gpu_tests",
        "client/stance_gpu_tests",
        "client/weapon_battle_gpu_tests",
    ] {
        assert!(has(&selection, escaped), "{escaped} measures atlas pixels");
    }
    for reader in [
        "client/smog_golden_tests",
        "client/battle_card_tests",
        "client/sync_steady_state_tests",
        "client/runtime_media_tests",
        "asset_baker/media_tests",
    ] {
        assert!(
            has(&selection, reader),
            "{reader} reads the shipped atlases"
        );
    }
    assert_every_gpu_binary(&repo, &selection);
    let loaders = repo
        .sources
        .targets_of("crates/client/tests/support/battle_harness.rs");
    assert!(
        loaders.len() >= MIN_GPU_BINARIES,
        "the battle harness, which boots the client on the shipped assets, is loaded by \
         {loaders:#?}"
    );
    for target in &loaders {
        assert!(
            selection.targets.contains_key(target),
            "{target:?} boots the client on the shipped atlases"
        );
    }
    assert!(!has(&selection, "sim_core/lib"), "no simulation target");
    Ok(())
}

#[test]
fn a_catalog_change_runs_the_simulation_and_the_goldens() -> Result<(), GateError> {
    let repo = Repo::load()?;
    let selection = repo.select(Tier::Package, &["assets/catalog/units.ron"])?;
    assert!(has(&selection, "sim_core/full_match_tests"));
    assert!(has(&selection, "sim_fixtures/fixture_tests"));
    assert!(has(&selection, "client/battle_card_tests"));
    assert!(selection.commands.contains_key("golden-replay-release"));
    Ok(())
}

#[test]
fn docs_only_runs_the_charter_checks_alone() -> Result<(), GateError> {
    let repo = Repo::load()?;
    let selection = repo.select(
        Tier::Package,
        &["docs/plans/2026-11-04-tiered-test-gates.md", "AGENTS.md"],
    )?;
    assert!(selection.docs_only);
    assert_eq!(selection.clippy, ClippyScope::Skip);
    let crates: BTreeSet<String> = selection.crates();
    assert_eq!(crates, BTreeSet::from(["workspace_checks".to_string()]));
    Ok(())
}

#[test]
fn a_workspace_input_selects_the_complete_suite() -> Result<(), GateError> {
    let repo = Repo::load()?;
    let selection = repo.select(Tier::Package, &["Cargo.toml"])?;
    assert!(matches!(
        selection.complete,
        Some(CompleteCause::Global { .. })
    ));
    assert_eq!(selection.targets.len(), repo.package_complete_count());
    Ok(())
}

#[test]
fn the_sim_fixtures_contract_selects_its_callers_without_a_list() -> Result<(), GateError> {
    let repo = Repo::load()?;
    let selection = repo.select(Tier::Package, &["crates/sim_fixtures/src/lib.rs"])?;
    assert!(selection.complete.is_none());
    let callers = Reason::Callers("sim_fixtures".to_string());
    for wanted in [
        "sim_core/golden_replay_tests",
        "client/lib",
        "asset_baker/veo_tests",
    ] {
        let reasons = selection.targets.get(&id(wanted)).map(|s| &s.reasons);
        assert!(
            reasons.is_some_and(|r| r.contains(&callers)),
            "{wanted} must be selected as a caller: {reasons:?}"
        );
    }
    assert!(!has(&selection, "client/gpu_validation_tests"));
    Ok(())
}

#[test]
fn quick_keeps_only_the_changed_crates_fast_targets() -> Result<(), GateError> {
    let repo = Repo::load()?;
    let selection = repo.select(Tier::Quick, &["crates/sim_core/src/lib.rs"])?;
    assert!(has(&selection, "sim_core/lib"));
    assert!(
        !has(&selection, "sim_core/sc2_who_wins_matchup_matrix_tests"),
        "slow"
    );
    assert!(
        !has(&selection, "client/skirmish_match_tests"),
        "downstream"
    );
    assert!(selection.commands.is_empty());
    assert_eq!(
        selection.clippy,
        ClippyScope::Packages(BTreeSet::from(["sim_core".to_string()]))
    );
    Ok(())
}

#[test]
fn quick_runs_the_slow_client_targets_whose_sources_a_change_touches() -> Result<(), GateError> {
    let repo = Repo::load()?;
    let slow = |paths: &[&str]| -> Result<BTreeSet<TargetId>, GateError> {
        let selection = repo.select(Tier::Quick, paths)?;
        assert_eq!(count(&selection, TestClass::Gpu), 0, "{paths:?}");
        Ok(of_class(&selection, TestClass::Slow))
    };
    let ids = |names: &[&str]| names.iter().map(|name| id(name)).collect::<BTreeSet<_>>();
    // 73348efca changed this file and turned `local_player_tests` red on main, unseen.
    assert_eq!(
        slow(&["crates/client/src/battle_hud/match_notices.rs"])?,
        ids(&[
            "client/lib",
            "client/battle_hud_tests",
            "client/battle_result_tests",
            "client/local_player_tests",
        ])
    );
    // The words of a network match: not the 7 minutes of `net_session_tests`.
    assert_eq!(
        slow(&["crates/client/src/skirmish/network/view.rs"])?,
        ids(&[
            "client/lib",
            "client/skirmish_network_tests",
            "client/skirmish_setup_tests",
        ])
    );
    let wiring = slow(&["crates/client/src/skirmish/network/link.rs"])?;
    assert!(
        wiring.contains(&id("client/net_session_tests")),
        "{wiring:?}"
    );
    // A test's own file.
    let test = slow(&["crates/client/tests/net_session_tests.rs"])?;
    assert_eq!(test, ids(&["client/net_session_tests"]));
    assert_eq!(slow(&["crates/sim_core/src/lib.rs"])?, BTreeSet::new());
    Ok(())
}

/// The real text of `path` in this checkout.
fn real_text(path: &str) -> Result<String, GateError> {
    let full = root().join(path);
    std::fs::read_to_string(&full).map_err(|source| GateError::Io { path: full, source })
}

/// `text` with `from` (which must occur exactly once) replaced by `to`.
fn edited(text: &str, from: &str, to: &str) -> String {
    assert_eq!(text.matches(from).count(), 1, "{from:?} must occur once");
    text.replacen(from, to, 1)
}

/// The catalog's selection when its base version was `before` and its version now is the
/// real file.
fn catalog_edit(repo: &Repo, before: Option<String>) -> Result<Selection, GateError> {
    let after = Some(real_text(CATALOG_PATH)?);
    repo.select_change(
        Tier::Package,
        &[CATALOG_PATH],
        [(CATALOG_PATH, FileVersions { before, after })],
    )
}

/// The crates of the selected targets.
fn crates(selection: &Selection) -> BTreeSet<String> {
    selection.crates()
}

/// The crates a catalog edit selects whatever it changes: the gate's own and the charter checks.
fn gate_and_checks() -> BTreeSet<String> {
    BTreeSet::from(["gate".to_string(), "workspace_checks".to_string()])
}

#[test]
fn a_new_downstream_reference_in_the_catalog_selects_that_target_not_the_complete_suite(
) -> Result<(), GateError> {
    let repo = Repo::load()?;
    let before = edited(
        &real_text(CATALOG_PATH)?,
        "            // The client proof of cast admission (`would_accept_cast_order`, `cast_states`).\n            \"client/battle_cast_tests\",\n",
        "",
    );
    let selection = catalog_edit(&repo, Some(before))?;
    assert!(selection.complete.is_none(), "{:?}", selection.complete);
    let reasons = &selection.targets[&id("client/battle_cast_tests")].reasons;
    assert!(reasons.contains(&Reason::Catalog(
        "downstream `sim_core` gained it".to_string()
    )));
    let mut expected = gate_and_checks();
    expected.insert("client".to_string());
    assert_eq!(crates(&selection), expected);
    assert!(!has(&selection, "client/lib"));
    assert!(has(&selection, "gate/suite_catalog_tests"));
    Ok(())
}

#[test]
fn a_comment_only_catalog_edit_selects_only_the_gate_crate_and_the_charter_checks(
) -> Result<(), GateError> {
    let repo = Repo::load()?;
    let before = edited(
        &real_text(CATALOG_PATH)?,
        "        // The effect blocks (plan 2026-11-09-effect-visualization WP4): one child, eight shots.\n",
        "",
    );
    let selection = catalog_edit(&repo, Some(before))?;
    assert!(selection.complete.is_none());
    assert_eq!(crates(&selection), gate_and_checks());
    assert!(selection.commands.is_empty());
    Ok(())
}

#[test]
fn a_test_threads_change_selects_only_that_target_and_the_gate_crate() -> Result<(), GateError> {
    let repo = Repo::load()?;
    let before = edited(
        &real_text(CATALOG_PATH)?,
        "\"client/editor_app_tests\": (class: Gpu, test_threads: Some(2), shard: Some(1)),",
        "\"client/editor_app_tests\": (class: Gpu, test_threads: Some(3), shard: Some(1)),",
    );
    let selection = catalog_edit(&repo, Some(before))?;
    assert!(selection.complete.is_none());
    let client: Vec<&TargetId> = selection
        .targets
        .keys()
        .filter(|id| id.package == "client")
        .collect();
    assert_eq!(client, [&id("client/editor_app_tests")]);
    let path = &selection.paths[0];
    assert!(
        path.covered_by
            .iter()
            .any(|line| line.contains("client/editor_app_tests")
                && line.contains("test_threads 3")
                && line.contains("test_threads 2")),
        "{path:?}"
    );
    Ok(())
}

#[test]
fn a_rule_edit_selects_the_old_and_new_rule_targets() -> Result<(), GateError> {
    let repo = Repo::load()?;
    let before = edited(
        &real_text(CATALOG_PATH)?,
        "                \"client/battle_result_window_tests\",\n",
        "",
    );
    let selection = catalog_edit(&repo, Some(before))?;
    assert!(selection.complete.is_none());
    for wanted in [
        "client/battle_hud_window_tests",
        "client/battle_result_window_tests",
        "client/concealment_gpu_tests",
    ] {
        assert!(has(&selection, wanted), "{wanted} must be selected");
    }
    assert!(!has(&selection, "client/lib"));
    Ok(())
}

#[test]
fn a_global_or_docs_catalog_edit_selects_the_complete_suite() -> Result<(), GateError> {
    let repo = Repo::load()?;
    let text = real_text(CATALOG_PATH)?;
    for before in [
        edited(&text, "        \".gitignore\",\n", ""),
        edited(&text, "        \"rust-toolchain*\",\n", ""),
    ] {
        let selection = catalog_edit(&repo, Some(before))?;
        assert!(
            matches!(&selection.complete, Some(CompleteCause::Content { why, .. }) if why.contains("scope")),
            "{:?}",
            selection.complete
        );
        assert_eq!(selection.targets.len(), repo.package_complete_count());
    }
    Ok(())
}

#[test]
fn an_unreadable_base_catalog_selects_the_complete_suite() -> Result<(), GateError> {
    let repo = Repo::load()?;
    for before in [None, Some("SuiteCatalog(".to_string())] {
        let selection = catalog_edit(&repo, before)?;
        assert!(
            matches!(&selection.complete, Some(CompleteCause::Content { why, .. }) if why == "base catalog unreadable"),
            "{:?}",
            selection.complete
        );
    }
    Ok(())
}

#[test]
fn a_ci_workflow_change_runs_the_charter_checks_only() -> Result<(), GateError> {
    let repo = Repo::load()?;
    let selection = repo.select(Tier::Package, &[".github/workflows/ci.yml"])?;
    assert!(selection.complete.is_none());
    assert_eq!(
        crates(&selection),
        BTreeSet::from(["workspace_checks".to_string()])
    );
    assert!(selection.commands.is_empty());
    Ok(())
}

#[test]
fn a_gate_source_change_still_selects_the_complete_suite() -> Result<(), GateError> {
    let repo = Repo::load()?;
    let selection = repo.select(Tier::Package, &["crates/gate/src/select.rs"])?;
    assert!(matches!(
        selection.complete,
        Some(CompleteCause::Global { .. })
    ));
    Ok(())
}

#[test]
fn a_gate_test_change_selects_only_the_gate_crate() -> Result<(), GateError> {
    let repo = Repo::load()?;
    let selection = repo.select(Tier::Package, &["crates/gate/tests/selection_tests.rs"])?;
    assert!(selection.complete.is_none());
    assert_eq!(crates(&selection), gate_and_checks());
    Ok(())
}

#[test]
fn the_path_only_form_still_selects_the_complete_suite_for_the_catalog_and_the_lockfile(
) -> Result<(), GateError> {
    let repo = Repo::load()?;
    for path in [CATALOG_PATH, LOCKFILE_PATH, "crates/sim_core/Cargo.toml"] {
        let selection = repo.select(Tier::Package, &[path])?;
        assert!(selection.complete.is_some(), "{path}");
        assert_eq!(selection.targets.len(), repo.package_complete_count());
    }
    Ok(())
}

/// The real `Cargo.lock` and `crates/sim_core/Cargo.toml`, and their versions without the
/// dev-dependency `proptest` of `sim_core`.
struct ProptestEdit {
    lock: String,
    lock_before: String,
    manifest: String,
    manifest_before: String,
}

const SIM_CORE_MANIFEST: &str = "crates/sim_core/Cargo.toml";

impl ProptestEdit {
    fn new() -> Result<Self, GateError> {
        let lock = real_text(LOCKFILE_PATH)?;
        let lock_before = edited(
            &lock,
            "name = \"sim_core\"\nversion = \"0.1.0\"\ndependencies = [\n \"proptest\",\n",
            "name = \"sim_core\"\nversion = \"0.1.0\"\ndependencies = [\n",
        );
        let manifest = real_text(SIM_CORE_MANIFEST)?;
        let manifest_before = edited(&manifest, "proptest.workspace = true\n", "");
        Ok(Self {
            lock,
            lock_before,
            manifest,
            manifest_before,
        })
    }

    fn lock_versions(&self) -> FileVersions {
        FileVersions {
            before: Some(self.lock_before.clone()),
            after: Some(self.lock.clone()),
        }
    }

    fn manifest_versions(&self) -> FileVersions {
        FileVersions {
            before: Some(self.manifest_before.clone()),
            after: Some(self.manifest.clone()),
        }
    }
}

/// The complete-suite cause's text, or a note that the selection is narrower.
fn cause(selection: &Selection) -> String {
    selection
        .complete
        .as_ref()
        .map_or_else(|| "narrower".to_string(), ToString::to_string)
}

#[test]
fn a_dev_dependency_only_change_selects_the_member_crate_not_the_complete_suite(
) -> Result<(), GateError> {
    let repo = Repo::load()?;
    let edit = ProptestEdit::new()?;
    let selection = repo.select_change(
        Tier::Package,
        &[LOCKFILE_PATH, SIM_CORE_MANIFEST],
        [
            (LOCKFILE_PATH, edit.lock_versions()),
            (SIM_CORE_MANIFEST, edit.manifest_versions()),
        ],
    )?;
    assert!(selection.complete.is_none(), "{}", cause(&selection));
    assert!(has(&selection, "sim_core/lib"));
    assert!(has(
        &selection,
        "sim_core/sc2_who_wins_matchup_matrix_tests"
    ));
    assert!(selection.commands.contains_key("golden-replay-release"));
    assert_eq!(
        crates(&selection),
        BTreeSet::from(["sim_core".to_string(), "workspace_checks".to_string()])
    );
    Ok(())
}

#[test]
fn a_dev_only_change_selects_no_downstream_contract() -> Result<(), GateError> {
    let repo = Repo::load()?;
    let edit = ProptestEdit::new()?;
    let selection = repo.select_change(
        Tier::Package,
        &[SIM_CORE_MANIFEST],
        [(SIM_CORE_MANIFEST, edit.manifest_versions())],
    )?;
    assert!(selection.complete.is_none(), "{}", cause(&selection));
    for unwanted in [
        "sim_fixtures/lib",
        "client/skirmish_match_tests",
        "asset_baker/runtime_catalog_tests",
    ] {
        assert!(!has(&selection, unwanted), "{unwanted} is downstream");
    }
    assert!(selection.changed_crates.contains("sim_core"));
    Ok(())
}

#[test]
fn a_runtime_dependency_change_selects_the_complete_suite() -> Result<(), GateError> {
    let repo = Repo::load()?;
    let manifest = real_text(SIM_CORE_MANIFEST)?;
    let before = edited(&manifest, "ron.workspace = true\n", "");
    let selection = repo.select_change(
        Tier::Package,
        &[SIM_CORE_MANIFEST],
        [(
            SIM_CORE_MANIFEST,
            FileVersions {
                before: Some(before),
                after: Some(manifest),
            },
        )],
    )?;
    assert_eq!(
        cause(&selection),
        "crates/sim_core/Cargo.toml: [dependencies] changed"
    );
    assert_eq!(selection.targets.len(), repo.package_complete_count());
    Ok(())
}

#[test]
fn an_external_version_change_selects_the_complete_suite() -> Result<(), GateError> {
    let repo = Repo::load()?;
    let lock = real_text(LOCKFILE_PATH)?;
    let before = edited(
        &lock,
        "name = \"toml_edit\"\nversion = \"0.22.27\"\n",
        "name = \"toml_edit\"\nversion = \"0.22.26\"\n",
    );
    let selection = repo.select_change(
        Tier::Package,
        &[LOCKFILE_PATH],
        [(
            LOCKFILE_PATH,
            FileVersions {
                before: Some(before),
                after: Some(lock),
            },
        )],
    )?;
    assert!(
        cause(&selection).starts_with("Cargo.lock: external package toml_edit 0.22.2"),
        "{}",
        cause(&selection)
    );
    Ok(())
}

#[test]
fn a_member_lock_change_without_a_dev_only_manifest_change_selects_the_complete_suite(
) -> Result<(), GateError> {
    let repo = Repo::load()?;
    let edit = ProptestEdit::new()?;
    let selection = repo.select_change(
        Tier::Package,
        &[LOCKFILE_PATH],
        [(LOCKFILE_PATH, edit.lock_versions())],
    )?;
    assert_eq!(
        cause(&selection),
        "Cargo.lock: sim_core dependencies changed without a dev-only manifest change"
    );
    Ok(())
}

/// Whether a drift of `paths` (with both versions of the files in `contents`) between a stamped
/// tree and `HEAD` lets that tree's green stamp carry over (Q0250 (a)). The paths need not
/// exist: a rename's old path is gone from the checkout.
fn drift_carries<const N: usize>(
    repo: &Repo,
    paths: &[&str],
    contents: [(&str, FileVersions); N],
) -> Result<bool, GateError> {
    let inputs = Inputs {
        catalog: &repo.catalog,
        workspace: &repo.workspace,
        sources: &repo.sources,
        boundary: None,
    };
    let change = Change {
        paths: paths.iter().map(ToString::to_string).collect(),
        contents: contents
            .into_iter()
            .map(|(path, versions)| (path.to_string(), versions))
            .collect(),
    };
    let selection = select_change(Tier::Package, inputs, &change)?;
    Ok(selects_only_docs_work(&selection))
}

#[test]
fn a_docs_only_drift_carries_a_green_stamp_over() -> Result<(), GateError> {
    let repo = Repo::load()?;
    assert!(drift_carries(
        &repo,
        &[
            "docs/plans/2026-11-04-tiered-test-gates.md",
            "docs/questions/open/9999-new-question.md",
            "AGENTS.md",
            "crates/gate/README.md",
        ],
        [],
    )?);
    Ok(())
}

#[test]
fn a_code_asset_shader_or_manifest_drift_does_not_carry() -> Result<(), GateError> {
    let repo = Repo::load()?;
    for path in [
        "crates/sim_core/src/lib.rs",
        "crates/gate/tests/selection_tests.rs",
        "assets/shaders/bubble_dome.wgsl",
        "assets/catalog/units.ron",
        ".github/workflows/ci.yml",
        "Cargo.toml",
        LOCKFILE_PATH,
        "crates/sim_core/Cargo.toml",
        "an/unmatched/path.bin",
        "docs/plans/README.md",
        "docs/evidence/veo/ledger.jsonl",
    ] {
        assert!(
            !drift_carries(&repo, &["docs/a.md", path], [])?,
            "{path} must keep a stamp from carrying"
        );
    }
    Ok(())
}

#[test]
fn a_suite_catalog_drift_never_carries_even_a_comment() -> Result<(), GateError> {
    let repo = Repo::load()?;
    let after = real_text(CATALOG_PATH)?;
    let before = edited(&after, "// Every tier runs the charter checks.\n", "");
    let versions = FileVersions {
        before: Some(before),
        after: Some(after),
    };
    assert!(!drift_carries(
        &repo,
        &["docs/a.md", CATALOG_PATH],
        [(CATALOG_PATH, versions)]
    )?);
    Ok(())
}

/// Runs `git args` in `dir`, committing unsigned as a fixed author.
fn git(dir: &Path, args: &[&str]) -> Result<String, GateError> {
    let mut full = vec![
        "-c",
        "user.name=gate",
        "-c",
        "user.email=gate@example.invalid",
        "-c",
        "commit.gpgsign=false",
    ];
    full.extend_from_slice(args);
    capture("git", &full, dir)
}

#[test]
fn a_rename_of_a_doc_into_a_trigger_path_does_not_carry() -> Result<(), GateError> {
    let repo = Repo::load()?;
    let temp = tempfile::tempdir().map_err(|source| GateError::Io {
        path: PathBuf::from("tempdir"),
        source,
    })?;
    let dir = temp.path();
    let write = |path: &str, text: &str| -> Result<(), GateError> {
        let full = dir.join(path);
        let parent = full.parent().unwrap_or(dir).to_path_buf();
        std::fs::create_dir_all(&parent).map_err(|source| GateError::Io {
            path: parent,
            source,
        })?;
        std::fs::write(&full, text).map_err(|source| GateError::Io { path: full, source })
    };
    git(dir, &["init", "--quiet"])?;
    write("docs/notes.md", "fn main() {}\n")?;
    git(dir, &["add", "."])?;
    git(dir, &["commit", "--quiet", "-m", "stamped"])?;
    let shaders = dir.join("assets/shaders");
    std::fs::create_dir_all(&shaders).map_err(|source| GateError::Io {
        path: shaders,
        source,
    })?;
    git(
        dir,
        &["mv", "docs/notes.md", "assets/shaders/bubble_dome.wgsl"],
    )?;
    git(dir, &["commit", "--quiet", "-m", "rename"])?;
    let history = Git::discover(dir)?;
    let drift = history.changed_paths(&ChangeSpec::Between("HEAD^".into(), "HEAD".into()))?;
    assert_eq!(
        drift,
        BTreeSet::from([
            "assets/shaders/bubble_dome.wgsl".to_string(),
            "docs/notes.md".to_string()
        ]),
        "a rename is judged at both of its paths"
    );
    let paths: Vec<&str> = drift.iter().map(String::as_str).collect();
    assert!(!drift_carries(&repo, &paths, [])?);
    Ok(())
}

/// A green stamp of `tier` for `tree`.
fn green_stamp(tier: Tier, tree: &str) -> Stamp {
    Stamp {
        tier,
        tree: tree.to_string(),
        commit: format!("commit-of-{tree}"),
        base: None,
        host: "vm".to_string(),
        finished_unix_s: 0,
        targets: vec![StampTarget {
            target: "workspace_checks/charter".to_string(),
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
        gpu_lanes: None,
        boundary_skipped: Vec::new(),
        test_wall_ms: None,
        overlapped_flakes: Vec::new(),
        resumed_targets: Vec::new(),
        resumed_steps: Vec::new(),
    }
}

#[test]
fn with_no_stamp_in_the_history_the_tier_runs_as_before() -> Result<(), GateError> {
    let history: Vec<BranchCommit> = (0..CARRY_HISTORY_LIMIT)
        .map(|n| BranchCommit {
            commit: format!("c{n}"),
            tree: format!("t{n}"),
        })
        .collect();
    let mut judged = 0;
    let carry = find_carry(
        &history,
        "t0",
        Tier::Merge,
        |_, _| Ok(None),
        |_| {
            judged += 1;
            Ok(Some(BTreeSet::new()))
        },
    )?;
    assert_eq!(carry, None);
    assert_eq!(judged, 0, "no drift is computed without a stamp");
    let stamps = tempfile::tempdir().map_err(|source| GateError::Io {
        path: PathBuf::from("tempdir"),
        source,
    })?;
    let path = green_stamp(Tier::Package, "t7").write(stamps.path())?;
    let carry = find_carry(
        &history,
        "t0",
        Tier::Merge,
        |tree, tier| {
            Ok(Stamp::read(stamps.path(), tree, tier)?
                .map(|stamp| (stamps.path().join(Stamp::file_name(tree, tier)), stamp)))
        },
        |_| Ok(Some(BTreeSet::from(["docs/a.md".to_string()]))),
    )?;
    assert_eq!(
        carry.map(|carry| (carry.path, carry.from.commit)),
        Some((path, "c7".to_string()))
    );
    Ok(())
}
