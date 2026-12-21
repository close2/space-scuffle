//! Changed paths, tree hashes and history, read from Git.
//!
//! # Responsibility
//! Wraps the few Git questions the gate asks: the repository root, the merge base with `main`,
//! the paths a change touches (committed, uncommitted and untracked), whether the working tree is
//! clean, the tree hash that names what was tested, the commits of a branch, and a file's text
//! at a revision ([`Git::show`]) for the files the selection judges by content.
//!
//! # How it fits
//! The selection consumes the changed paths as plain strings; stamps are keyed by the tree hash;
//! the `merge` tier walks a branch's commits. Every call is a `git` process in the repository
//! root; nothing is cached, so the answers always describe the current checkout.
//!
//! # Invariants
//! - Paths are relative to the repository root with `/` separators, as Git prints them.
//! - Renames count as a deletion and an addition (`--no-renames`), so both paths are judged.
//! - A failing Git command is an error, never an empty change set.

use crate::select::FileVersions;
use crate::GateError;
use std::collections::{BTreeMap, BTreeSet};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// The Cargo executable: `$CARGO` when running under Cargo, else `cargo` from `PATH`.
#[must_use]
pub fn cargo_program() -> String {
    std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_string())
}

/// Runs `program args` in `dir` and returns its standard output.
///
/// # Errors
/// [`GateError::Spawn`] if it cannot start; [`GateError::CommandFailed`] if it exits unsuccessfully.
pub fn capture(program: &str, args: &[&str], dir: &Path) -> Result<String, GateError> {
    let output = Command::new(program)
        .args(args)
        .current_dir(dir)
        .output()
        .map_err(|source| GateError::Spawn {
            program: program.to_string(),
            source,
        })?;
    if !output.status.success() {
        return Err(GateError::CommandFailed {
            command: format!("{program} {}", args.join(" ")),
            status: output.status,
            stderr: String::from_utf8_lossy(&output.stderr).trim().to_string(),
        });
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Which changes to judge.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChangeSpec {
    /// Everything that differs from this revision: commits, uncommitted edits, untracked files.
    Since(String),
    /// Only what differs between two revisions (`a..b`), as for a past merge.
    Between(String, String),
}

impl ChangeSpec {
    /// Parses `a..b` as [`ChangeSpec::Between`] and anything else as [`ChangeSpec::Since`].
    #[must_use]
    pub fn parse(text: &str) -> Self {
        match text.split_once("..") {
            Some((from, to)) if !from.is_empty() && !to.is_empty() => {
                Self::Between(from.to_string(), to.to_string())
            }
            _ => Self::Since(text.to_string()),
        }
    }
}

/// A Git repository, addressed by its root directory.
#[derive(Clone, Debug)]
pub struct Git {
    /// The repository's top-level directory.
    root: PathBuf,
}

impl Git {
    /// The repository containing `dir`.
    ///
    /// # Errors
    /// As [`capture`], when `dir` is not inside a Git working tree.
    pub fn discover(dir: &Path) -> Result<Self, GateError> {
        let top = capture("git", &["rev-parse", "--show-toplevel"], dir)?;
        Ok(Self {
            root: PathBuf::from(top.trim()),
        })
    }

    /// The repository's root directory.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Runs `git args` in the root and returns its output.
    fn git(&self, args: &[&str]) -> Result<String, GateError> {
        capture("git", args, &self.root)
    }

    /// Non-empty output lines, as a sorted set.
    fn lines(text: &str) -> BTreeSet<String> {
        text.lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(str::to_string)
            .collect()
    }

    /// The full commit hash `rev` names.
    ///
    /// # Errors
    /// As [`capture`], when `rev` names no commit.
    pub fn commit(&self, rev: &str) -> Result<String, GateError> {
        let spec = format!("{rev}^{{commit}}");
        Ok(self
            .git(&["rev-parse", "--verify", &spec])?
            .trim()
            .to_string())
    }

    /// The tree hash of commit `rev`.
    ///
    /// # Errors
    /// As [`capture`], when `rev` names no commit.
    pub fn tree(&self, rev: &str) -> Result<String, GateError> {
        let spec = format!("{rev}^{{tree}}");
        Ok(self
            .git(&["rev-parse", "--verify", &spec])?
            .trim()
            .to_string())
    }

    /// The best common ancestor of `a` and `b`.
    ///
    /// # Errors
    /// As [`capture`], when either names no commit or they share no history.
    pub fn merge_base(&self, a: &str, b: &str) -> Result<String, GateError> {
        Ok(self.git(&["merge-base", a, b])?.trim().to_string())
    }

    /// Whether the working tree has no staged, unstaged or untracked (unignored) change.
    ///
    /// # Errors
    /// As [`capture`].
    pub fn is_clean(&self) -> Result<bool, GateError> {
        Ok(self
            .git(&["status", "--porcelain", "--untracked-files=normal"])?
            .trim()
            .is_empty())
    }

    /// The paths `spec` covers, sorted and without duplicates.
    ///
    /// # Errors
    /// As [`capture`], when a revision is unknown.
    pub fn changed_paths(&self, spec: &ChangeSpec) -> Result<BTreeSet<String>, GateError> {
        match spec {
            ChangeSpec::Since(base) => {
                let mut paths =
                    Self::lines(&self.git(&["diff", "--name-only", "--no-renames", base])?);
                paths.extend(Self::lines(&self.git(&[
                    "ls-files",
                    "--others",
                    "--exclude-standard",
                ])?));
                Ok(paths)
            }
            ChangeSpec::Between(from, to) => Ok(Self::lines(&self.git(&[
                "diff",
                "--name-only",
                "--no-renames",
                from,
                to,
            ])?)),
        }
    }

    /// The text of `path` at revision `rev`, or `None` when `rev` has no such file.
    ///
    /// # Errors
    /// As [`capture`], when `rev` names no commit or Git fails.
    pub fn show(&self, rev: &str, path: &str) -> Result<Option<String>, GateError> {
        let listed = self.git(&["ls-tree", "--name-only", rev, "--", path])?;
        if listed.trim().is_empty() {
            return Ok(None);
        }
        Ok(Some(self.git(&["show", &format!("{rev}:{path}")])?))
    }

    /// The two versions of `path` that `spec` compares: `base:path` and the working-tree file
    /// for [`ChangeSpec::Since`], `a:path` and `b:path` for [`ChangeSpec::Between`].
    ///
    /// # Errors
    /// As [`Git::show`]; [`GateError::Io`] when the working-tree file exists but cannot be read.
    pub fn versions(&self, spec: &ChangeSpec, path: &str) -> Result<FileVersions, GateError> {
        match spec {
            ChangeSpec::Since(base) => {
                let full = self.root.join(path);
                let after = match std::fs::read_to_string(&full) {
                    Ok(text) => Some(text),
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
                    Err(source) => return Err(GateError::Io { path: full, source }),
                };
                Ok(FileVersions {
                    before: self.show(base, path)?,
                    after,
                })
            }
            ChangeSpec::Between(from, to) => Ok(FileVersions {
                before: self.show(from, path)?,
                after: self.show(to, path)?,
            }),
        }
    }

    /// Every `.rs` file under the directory `prefix` (relative to the root, no trailing `/`) at
    /// revision `rev`, with its text: one `git ls-tree -r` and one `git cat-file --batch`
    /// process (plan 2026-12-19-gate-boundary-and-sim-split §4.1). Text that is not UTF-8 is
    /// read lossily.
    ///
    /// # Errors
    /// As [`capture`] when `rev` names no commit; [`GateError::Spawn`] or
    /// [`GateError::CommandFailed`] when `git cat-file` cannot run or fails, and
    /// [`GateError::GitOutput`] when it prints a malformed batch.
    pub fn files_at(&self, rev: &str, prefix: &str) -> Result<BTreeMap<String, String>, GateError> {
        let listing = self.git(&["ls-tree", "-r", rev, "--", &format!("{prefix}/")])?;
        let mut blobs = Vec::new();
        for line in listing.lines() {
            let Some((meta, path)) = line.split_once('\t') else {
                continue;
            };
            let mut fields = meta.split_whitespace();
            let (Some(_mode), Some(kind), Some(object)) =
                (fields.next(), fields.next(), fields.next())
            else {
                continue;
            };
            if kind == "blob" && is_rust_file(path) {
                blobs.push((path.to_string(), object.to_string()));
            }
        }
        if blobs.is_empty() {
            return Ok(BTreeMap::new());
        }
        let request: String = blobs
            .iter()
            .flat_map(|(_, object)| [object.as_str(), "\n"])
            .collect();
        let output = self.git_with_input(&["cat-file", "--batch"], request.as_bytes())?;
        let texts = parse_batch(&output, blobs.len()).ok_or_else(|| GateError::GitOutput {
            command: "git cat-file --batch".to_string(),
            what: format!("a malformed batch for the blobs of {rev}:{prefix}"),
        })?;
        Ok(blobs.into_iter().map(|(path, _)| path).zip(texts).collect())
    }

    /// Every `.rs` file under the directory `prefix` in the working tree (tracked or untracked
    /// and not ignored), with its text; a tracked file deleted from the working tree is absent.
    ///
    /// # Errors
    /// As [`capture`]; [`GateError::Io`] when a listed file exists but cannot be read.
    pub fn files_in_working_tree(
        &self,
        prefix: &str,
    ) -> Result<BTreeMap<String, String>, GateError> {
        let listed = self.git(&[
            "ls-files",
            "--cached",
            "--others",
            "--exclude-standard",
            "--",
            &format!("{prefix}/"),
        ])?;
        let mut files = BTreeMap::new();
        for path in Self::lines(&listed)
            .into_iter()
            .filter(|path| is_rust_file(path))
        {
            let full = self.root.join(&path);
            match std::fs::read(&full) {
                Ok(bytes) => {
                    files.insert(path, String::from_utf8_lossy(&bytes).into_owned());
                }
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(source) => return Err(GateError::Io { path: full, source }),
            }
        }
        Ok(files)
    }

    /// Runs `git args` in the root with `input` on its standard input and returns its raw
    /// standard output.
    fn git_with_input(&self, args: &[&str], input: &[u8]) -> Result<Vec<u8>, GateError> {
        let spawn_error = |source| GateError::Spawn {
            program: "git".to_string(),
            source,
        };
        let mut child = Command::new("git")
            .args(args)
            .current_dir(&self.root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(spawn_error)?;
        // Git reads the whole request before it answers, and the request is a few kilobytes of
        // object names, so writing it all before reading the output cannot deadlock.
        if let Some(mut stdin) = child.stdin.take() {
            stdin.write_all(input).map_err(spawn_error)?;
        }
        let output = child.wait_with_output().map_err(spawn_error)?;
        if !output.status.success() {
            return Err(GateError::CommandFailed {
                command: format!("git {}", args.join(" ")),
                status: output.status,
                stderr: String::from_utf8_lossy(&output.stderr).trim().to_string(),
            });
        }
        Ok(output.stdout)
    }

    /// Every tracked path, sorted.
    ///
    /// # Errors
    /// As [`capture`].
    pub fn tracked_files(&self) -> Result<BTreeSet<String>, GateError> {
        Ok(Self::lines(&self.git(&["ls-files"])?))
    }

    /// The `limit` newest commits reachable from `head` through any parent (first parents and
    /// merged branches), newest first, as `(commit, tree)` hash pairs.
    ///
    /// # Errors
    /// As [`capture`], when `head` names no commit.
    pub fn history_with_trees(
        &self,
        head: &str,
        limit: usize,
    ) -> Result<Vec<(String, String)>, GateError> {
        let count = format!("--max-count={limit}");
        let text = self.git(&["log", &count, "--format=%H %T", head])?;
        Ok(text
            .lines()
            .filter_map(|line| line.trim().split_once(' '))
            .map(|(commit, tree)| (commit.to_string(), tree.to_string()))
            .collect())
    }

    /// The commits reachable from `head` but not from `exclude`, newest first.
    ///
    /// # Errors
    /// As [`capture`], when a revision is unknown.
    pub fn commits_between(&self, exclude: &str, head: &str) -> Result<Vec<String>, GateError> {
        let range = format!("{exclude}..{head}");
        Ok(self
            .git(&["rev-list", &range])?
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(str::to_string)
            .collect())
    }

    /// The first-parent history of `head` back to `exclude` (or the `limit` newest commits when
    /// `exclude` is `None`), newest first, as `(hash, subject)`. On `main` these are its merges
    /// and direct commits: the changes the red rule (blueprint §3.5) can suspect.
    ///
    /// # Errors
    /// As [`capture`], when a revision is unknown.
    pub fn first_parent_history(
        &self,
        exclude: Option<&str>,
        head: &str,
        limit: usize,
    ) -> Result<Vec<(String, String)>, GateError> {
        let range = exclude.map_or_else(|| head.to_string(), |base| format!("{base}..{head}"));
        let count = format!("--max-count={limit}");
        let text = self.git(&["log", "--first-parent", &count, "--format=%H%x09%s", &range])?;
        Ok(text
            .lines()
            .filter_map(|line| line.split_once('\t'))
            .map(|(hash, subject)| (hash.to_string(), subject.to_string()))
            .collect())
    }

    /// Whether commit `ancestor` is reachable from `descendant` (a commit is its own ancestor).
    ///
    /// # Errors
    /// As [`capture`], for an unknown revision; a commit that is simply not an ancestor is
    /// `Ok(false)`.
    pub fn is_ancestor(&self, ancestor: &str, descendant: &str) -> Result<bool, GateError> {
        match self.git(&["merge-base", "--is-ancestor", ancestor, descendant]) {
            Ok(_) => Ok(true),
            Err(GateError::CommandFailed { status, .. }) if status.code() == Some(1) => Ok(false),
            Err(error) => Err(error),
        }
    }
}

/// Whether `path` names a Rust source file (`.rs`; Rust has no other spelling).
fn is_rust_file(path: &str) -> bool {
    Path::new(path)
        .extension()
        .is_some_and(|extension| extension == "rs")
}

/// The texts of `count` blobs in `git cat-file --batch` output (`<object> blob <size>\n<bytes>\n`
/// per blob), or `None` when the output does not have that shape (a missing object included).
fn parse_batch(output: &[u8], count: usize) -> Option<Vec<String>> {
    let mut texts = Vec::with_capacity(count);
    let mut rest = output;
    for _ in 0..count {
        let end = rest.iter().position(|byte| *byte == b'\n')?;
        let header = std::str::from_utf8(&rest[..end]).ok()?;
        let mut fields = header.split(' ');
        let (_object, kind, size) = (fields.next()?, fields.next()?, fields.next()?);
        if kind != "blob" {
            return None;
        }
        let size: usize = size.parse().ok()?;
        let body = rest.get(end + 1..end + 1 + size)?;
        texts.push(String::from_utf8_lossy(body).into_owned());
        rest = rest.get(end + 2 + size..)?;
    }
    Some(texts)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_range_is_between_and_anything_else_is_since() {
        assert_eq!(
            ChangeSpec::parse("abc^1..abc"),
            ChangeSpec::Between("abc^1".to_string(), "abc".to_string())
        );
        assert_eq!(
            ChangeSpec::parse("main"),
            ChangeSpec::Since("main".to_string())
        );
        assert_eq!(
            ChangeSpec::parse("..x"),
            ChangeSpec::Since("..x".to_string())
        );
    }

    #[test]
    fn first_parent_history_and_ancestry_follow_the_commits() -> Result<(), GateError> {
        let dir = tempfile::tempdir().map_err(|source| GateError::Io {
            path: "tempdir".into(),
            source,
        })?;
        let root = dir.path();
        let git = |args: &[&str]| capture("git", args, root);
        git(&["init", "--quiet"])?;
        for subject in ["one", "two", "three"] {
            git(&[
                "-c",
                "user.name=gate",
                "-c",
                "user.email=gate@example.invalid",
                "-c",
                "commit.gpgsign=false",
                "commit",
                "--quiet",
                "--allow-empty",
                "-m",
                subject,
            ])?;
        }
        let repo = Git::discover(root)?;
        let first = repo.commit("HEAD~2")?;
        let subjects = |history: Vec<(String, String)>| -> Vec<String> {
            history.into_iter().map(|(_, subject)| subject).collect()
        };
        assert_eq!(
            subjects(repo.first_parent_history(None, "HEAD", 2)?),
            ["three", "two"]
        );
        assert_eq!(
            subjects(repo.first_parent_history(Some(&first), "HEAD", 10)?),
            ["three", "two"]
        );
        assert!(repo.is_ancestor(&first, "HEAD")?);
        assert!(!repo.is_ancestor("HEAD", &first)?);
        assert!(repo.is_ancestor("no-such-ref", "HEAD").is_err());
        Ok(())
    }

    #[test]
    fn show_and_versions_read_both_sides_of_a_change() -> Result<(), GateError> {
        let dir = tempfile::tempdir().map_err(|source| GateError::Io {
            path: "tempdir".into(),
            source,
        })?;
        let root = dir.path();
        let git = |args: &[&str]| capture("git", args, root);
        let write = |name: &str, text: &str| {
            std::fs::write(root.join(name), text).map_err(|source| GateError::Io {
                path: root.join(name),
                source,
            })
        };
        let commit = |subject: &str| {
            git(&["add", "-A"])?;
            git(&[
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
            ])
        };
        git(&["init", "--quiet"])?;
        write("a.txt", "one\n")?;
        commit("one")?;
        write("a.txt", "two\n")?;
        write("b.txt", "new\n")?;
        commit("two")?;
        write("a.txt", "three\n")?;
        let repo = Git::discover(root)?;
        assert_eq!(repo.show("HEAD~1", "a.txt")?.as_deref(), Some("one\n"));
        assert_eq!(repo.show("HEAD~1", "b.txt")?, None);
        assert!(repo.show("no-such-ref", "a.txt").is_err());
        let since = repo.versions(&ChangeSpec::Since("HEAD~1".into()), "a.txt")?;
        assert_eq!(since.before.as_deref(), Some("one\n"));
        assert_eq!(since.after.as_deref(), Some("three\n"));
        let between = ChangeSpec::Between("HEAD~1".into(), "HEAD".into());
        let added = repo.versions(&between, "b.txt")?;
        assert_eq!(
            (added.before, added.after.as_deref()),
            (None, Some("new\n"))
        );
        let gone = repo.versions(&ChangeSpec::Since("HEAD".into()), "missing.txt")?;
        assert_eq!((gone.before, gone.after), (None, None));
        Ok(())
    }

    #[test]
    fn files_at_and_in_the_working_tree_read_every_rust_file_under_a_prefix(
    ) -> Result<(), GateError> {
        let dir = tempfile::tempdir().map_err(|source| GateError::Io {
            path: "tempdir".into(),
            source,
        })?;
        let root = dir.path();
        let git = |args: &[&str]| capture("git", args, root);
        let write = |name: &str, text: &str| {
            let path = root.join(name);
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).map_err(|source| GateError::Io {
                    path: parent.to_path_buf(),
                    source,
                })?;
            }
            std::fs::write(&path, text).map_err(|source| GateError::Io { path, source })
        };
        git(&["init", "--quiet"])?;
        write("crates/a/src/lib.rs", "pub fn f() {}\n")?;
        write("crates/a/src/deep/m.rs", "// ünïcode\n")?;
        write("crates/a/src/data.txt", "not rust\n")?;
        write("crates/ab/src/lib.rs", "other crate\n")?;
        git(&["add", "-A"])?;
        git(&[
            "-c",
            "user.name=gate",
            "-c",
            "user.email=gate@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "--quiet",
            "-m",
            "one",
        ])?;
        let repo = Git::discover(root)?;
        let at = repo.files_at("HEAD", "crates/a/src")?;
        assert_eq!(
            at.keys().map(String::as_str).collect::<Vec<_>>(),
            ["crates/a/src/deep/m.rs", "crates/a/src/lib.rs"]
        );
        assert_eq!(at["crates/a/src/deep/m.rs"], "// ünïcode\n");
        assert!(repo.files_at("HEAD", "crates/none/src")?.is_empty());
        assert!(repo.files_at("no-such-ref", "crates/a/src").is_err());
        std::fs::remove_file(root.join("crates/a/src/lib.rs")).map_err(|source| GateError::Io {
            path: "lib.rs".into(),
            source,
        })?;
        write("crates/a/src/new.rs", "pub struct N;\n")?;
        let work = repo.files_in_working_tree("crates/a/src")?;
        assert_eq!(
            work.keys().map(String::as_str).collect::<Vec<_>>(),
            ["crates/a/src/deep/m.rs", "crates/a/src/new.rs"]
        );
        Ok(())
    }

    #[test]
    fn a_malformed_batch_is_none() {
        assert_eq!(
            parse_batch(b"abc blob 3\nxyz\n", 1),
            Some(vec!["xyz".to_string()])
        );
        assert_eq!(parse_batch(b"abc missing\n", 1), None);
        assert_eq!(parse_batch(b"abc blob 9\nxyz\n", 1), None);
        assert_eq!(parse_batch(b"abc tree 3\nxyz\n", 1), None);
    }

    #[test]
    fn a_failing_command_is_an_error_not_empty_output() {
        let result = capture(
            "git",
            &["rev-parse", "--verify", "no-such-ref^{commit}"],
            Path::new("/"),
        );
        assert!(result.is_err());
    }
}
