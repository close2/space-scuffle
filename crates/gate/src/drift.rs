//! Docs-only drift: a green stamp of a nearby tree carries over to a tree that differs from it
//! only in files that select nothing beyond a docs-only change (Q0250 (a)).
//!
//! # Responsibility
//! Decides, as pure functions, whether a `merge` or `full` run may stand on the green stamp of
//! another tree S found in the history of `HEAD`: [`selects_only_docs_work`] judges the
//! selection of the drift between S and `HEAD`, and [`find_carry`] walks the candidate commits,
//! newest first, looking up stamps before it computes any drift (the cheap check first).
//!
//! # How it fits
//! The runner (`runner.rs`) tries the exact reuse of [`crate::Stamp::reusable`] first. When no
//! stamp names the tree of `HEAD`, it lists at most [`CARRY_HISTORY_LIMIT`] commits of `HEAD`'s
//! history (first parents and merged branches), asks [`find_carry`] for a carried stamp, and
//! then runs only the drift's docs-only selection (fmt and the catalog's `always` targets) and
//! writes its own stamp for the new tree, naming the carried one in [`crate::Stamp::reused`].
//! `--no-reuse` disables it with the exact reuse.
//!
//! # Invariants
//! - The drift is judged by the catalog's own selection ([`crate::select_change`] at the
//!   `package` tier): it carries only when that selection is exactly what a docs-only change
//!   selects, so a path that selects any more (a crate file, a trigger, a rule, `Cargo.lock`, a
//!   manifest, `assets/`, a shader, an unmatched path) keeps the stamp from carrying.
//! - A drift that touches the suite catalog never carries: the stamp was selected by another
//!   catalog.
//! - Renames arrive as a deletion and an addition (`--no-renames`), so a rename into a trigger
//!   path is judged at its new path.
//! - Only a green stamp of a tier [`crate::accepted_tiers`] accepts for the running tier carries.

use crate::catalog::CATALOG_PATH;
use crate::merge::BranchCommit;
use crate::select::{ClippyScope, Reason, Selection};
use crate::stamp::{accepted_tiers, Stamp};
use crate::tier::Tier;
use crate::GateError;
use std::collections::BTreeSet;
use std::path::PathBuf;

/// How many commits of `HEAD`'s history the runner offers [`find_carry`].
pub const CARRY_HISTORY_LIMIT: usize = 200;

/// A green stamp of an earlier tree that a run carries over to the tree of `HEAD`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Carry {
    /// The carried stamp's file.
    pub path: PathBuf,
    /// The carried stamp.
    pub stamp: Stamp,
    /// The commit whose tree the stamp names.
    pub from: BranchCommit,
    /// Every path that differs between that tree and `HEAD`'s, sorted.
    pub drift: BTreeSet<String>,
}

impl Carry {
    /// The lines the tier prints: which stamp it carries over, from which commit, and the
    /// drift's files.
    #[must_use]
    pub fn message(&self, tier: Tier) -> String {
        let mut text = format!(
            "cargo gate {tier}: carrying over the green {} stamp {} (commit {}, tree {}): the \
             tree differs from it only in {} docs-only file(s), so only fmt and the charter \
             checks run (Q0250 (a); --no-reuse tests in full)",
            self.stamp.tier,
            self.path.display(),
            self.from.commit,
            self.from.tree,
            self.drift.len()
        );
        for path in &self.drift {
            text.push_str("\n  drift: ");
            text.push_str(path);
        }
        text
    }
}

/// Whether `selection`, the `package` selection of a drift, is no more than a docs-only change
/// selects: it touches at least one path, none of them the suite catalog; it needs no complete
/// suite, no clippy and no catalog command; and every target it selects is one the catalog's
/// `always` list names (a rule may name such a target again, as the charter documents' rule
/// does, without adding work).
#[must_use]
pub fn selects_only_docs_work(selection: &Selection) -> bool {
    !selection.paths.is_empty()
        && selection
            .paths
            .iter()
            .all(|entry| entry.path != CATALOG_PATH)
        && selection.docs_only
        && selection.complete.is_none()
        && selection.clippy == ClippyScope::Skip
        && selection.commands.is_empty()
        && selection
            .targets
            .values()
            .all(|selected| selected.reasons.contains(&Reason::Always))
}

/// The first commit of `candidates` (newest first) whose tree has a green stamp `tier` accepts
/// and whose drift to `HEAD` carries.
///
/// `head_tree` is skipped: the exact reuse already judged it. `find(tree, tier)` returns the
/// stamp file and stamp of that tree and tier, if one exists; `judge(commit)` returns the
/// drift's paths when the drift from `commit` to `HEAD` selects only docs work, else `None`.
/// `judge` runs only for a commit with a green accepted stamp, once per tree.
///
/// # Errors
/// Whatever `find` or `judge` returns.
pub fn find_carry(
    candidates: &[BranchCommit],
    head_tree: &str,
    tier: Tier,
    mut find: impl FnMut(&str, Tier) -> Result<Option<(PathBuf, Stamp)>, GateError>,
    mut judge: impl FnMut(&BranchCommit) -> Result<Option<BTreeSet<String>>, GateError>,
) -> Result<Option<Carry>, GateError> {
    let accepted = accepted_tiers(tier);
    let mut judged: BTreeSet<&str> = BTreeSet::new();
    for candidate in candidates {
        if candidate.tree == head_tree || judged.contains(candidate.tree.as_str()) {
            continue;
        }
        let mut green = None;
        for accepted_tier in accepted {
            if let Some((path, stamp)) = find(&candidate.tree, *accepted_tier)? {
                if stamp.tree == candidate.tree && stamp.tier == *accepted_tier && stamp.is_green()
                {
                    green = Some((path, stamp));
                    break;
                }
            }
        }
        let Some((path, stamp)) = green else {
            continue;
        };
        judged.insert(candidate.tree.as_str());
        if let Some(drift) = judge(candidate)? {
            return Ok(Some(Carry {
                path,
                stamp,
                from: candidate.clone(),
                drift,
            }));
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::TestClass;
    use crate::select::{PathMatch, Selected};
    use crate::stamp::StampTarget;
    use crate::workspace::TargetId;
    use std::collections::BTreeMap;

    fn commit(name: &str) -> BranchCommit {
        BranchCommit {
            commit: format!("c-{name}"),
            tree: format!("t-{name}"),
        }
    }

    fn stamp(tier: Tier, tree: &str, passed: bool) -> Stamp {
        Stamp {
            tier,
            tree: tree.to_string(),
            commit: String::new(),
            base: None,
            host: String::new(),
            finished_unix_s: 0,
            targets: vec![StampTarget {
                target: "workspace_checks/charter".into(),
                class: TestClass::Fast,
                wall_ms: 1,
                cpu_ms: None,
                passed,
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

    /// A stamp store holding `stamps`.
    fn store(
        stamps: Vec<Stamp>,
    ) -> impl FnMut(&str, Tier) -> Result<Option<(PathBuf, Stamp)>, GateError> {
        move |tree, tier| {
            Ok(stamps
                .iter()
                .find(|s| s.tree == tree && s.tier == tier)
                .map(|s| (PathBuf::from(Stamp::file_name(tree, tier)), s.clone())))
        }
    }

    fn docs_drift() -> BTreeSet<String> {
        BTreeSet::from(["docs/a.md".to_string()])
    }

    #[test]
    fn the_newest_stamped_commit_with_a_docs_only_drift_carries() -> Result<(), GateError> {
        let candidates = [commit("head"), commit("b"), commit("c")];
        let mut judged = Vec::new();
        let carry = find_carry(
            &candidates,
            "t-head",
            Tier::Merge,
            store(vec![stamp(Tier::Package, "t-c", true)]),
            |c| {
                judged.push(c.commit.clone());
                Ok(Some(docs_drift()))
            },
        )?;
        assert_eq!(
            judged,
            vec!["c-c".to_string()],
            "only a stamped tree is judged"
        );
        let carry = carry.ok_or_else(|| GateError::Catalog("no carry".into()))?;
        assert_eq!(carry.from, commit("c"));
        assert_eq!(carry.stamp.tier, Tier::Package);
        let message = carry.message(Tier::Merge);
        assert!(message.contains("t-c.package.ron") && message.contains("drift: docs/a.md"));
        Ok(())
    }

    #[test]
    fn a_code_drift_falls_through_to_an_older_stamp_or_to_none() -> Result<(), GateError> {
        let candidates = [commit("b"), commit("c")];
        let stamps = vec![
            stamp(Tier::Full, "t-b", true),
            stamp(Tier::Full, "t-c", true),
        ];
        let carry = find_carry(
            &candidates,
            "t-head",
            Tier::Full,
            store(stamps.clone()),
            |c| Ok((c.tree == "t-c").then(docs_drift)),
        )?;
        assert_eq!(carry.map(|c| c.from), Some(commit("c")));
        let none = find_carry(&candidates, "t-head", Tier::Full, store(stamps), |_| {
            Ok(None)
        })?;
        assert_eq!(none, None);
        Ok(())
    }

    #[test]
    fn no_stamp_a_red_stamp_or_an_unaccepted_tier_never_carries() -> Result<(), GateError> {
        let candidates = [commit("b")];
        let always = |_: &BranchCommit| Ok(Some(docs_drift()));
        assert_eq!(
            find_carry(&candidates, "t-head", Tier::Merge, store(vec![]), always)?,
            None
        );
        let red = vec![stamp(Tier::Package, "t-b", false)];
        assert_eq!(
            find_carry(&candidates, "t-head", Tier::Merge, store(red), always)?,
            None
        );
        let merge_only = vec![stamp(Tier::Merge, "t-b", true)];
        assert_eq!(
            find_carry(
                &candidates,
                "t-head",
                Tier::Full,
                store(merge_only.clone()),
                always
            )?,
            None,
            "full does not stand on a merge stamp"
        );
        for tier in [Tier::Quick, Tier::Package] {
            assert_eq!(
                find_carry(
                    &candidates,
                    "t-head",
                    tier,
                    store(merge_only.clone()),
                    always
                )?,
                None
            );
        }
        Ok(())
    }

    fn selection(paths: &[&str], docs_only: bool) -> Selection {
        let mut targets = BTreeMap::new();
        targets.insert(
            TargetId::lib("workspace_checks"),
            Selected {
                class: TestClass::Fast,
                reasons: BTreeSet::from([Reason::Always]),
            },
        );
        Selection {
            tier: Tier::Package,
            paths: paths
                .iter()
                .map(|p| PathMatch {
                    path: (*p).to_string(),
                    covered_by: Vec::new(),
                })
                .collect(),
            complete: None,
            docs_only,
            changed_crates: BTreeSet::new(),
            targets,
            commands: BTreeMap::new(),
            clippy: if docs_only {
                ClippyScope::Skip
            } else {
                ClippyScope::Workspace
            },
            boundary: None,
            boundary_skipped: BTreeMap::new(),
        }
    }

    #[test]
    fn only_a_selection_of_docs_work_alone_carries() {
        assert!(selects_only_docs_work(&selection(&["docs/a.md"], true)));
        assert!(!selects_only_docs_work(&selection(&[], true)), "no drift");
        assert!(!selects_only_docs_work(&selection(&["ci.yml"], false)));
        assert!(!selects_only_docs_work(&selection(&[CATALOG_PATH], true)));
        let mut again = selection(&["AGENTS.md"], true);
        for selected in again.targets.values_mut() {
            selected
                .reasons
                .insert(Reason::Rule("charter documents".into()));
        }
        assert!(
            selects_only_docs_work(&again),
            "a rule naming an `always` target again"
        );
        let mut rule = selection(&["docs/a.md"], true);
        rule.targets.insert(
            TargetId::lib("client_diagnostics"),
            Selected {
                class: TestClass::Fast,
                reasons: BTreeSet::from([Reason::Rule("r".into())]),
            },
        );
        assert!(!selects_only_docs_work(&rule), "a rule adds work");
        let mut command = selection(&["docs/a.md"], true);
        command
            .commands
            .insert("golden".into(), BTreeSet::from([Reason::Always]));
        assert!(!selects_only_docs_work(&command));
    }
}
