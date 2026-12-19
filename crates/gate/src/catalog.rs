//! The suite catalog `crates/gate/suites.ron`: classes, path rules and downstream contracts.
//!
//! # Responsibility
//! Parses the catalog file into typed data: the globs that select the complete suite (`global`)
//! or nothing beyond the cheap checks (`docs`), the targets run in every tier (`always`), the
//! targets that are not `fast` with their class and trigger paths (`targets`), the path rules
//! (`rules`), the downstream contracts per crate (`downstream`) and the extra commands such as
//! the golden replays (`commands`). Blueprint §4 defines the shape.
//!
//! # How it fits
//! The selection (`select.rs`) reads only this typed form. Names of targets stay unresolved
//! [`TargetRef`]s here; they are resolved against `cargo metadata` when a selection is made, and
//! the catalog test (`tests/suite_catalog_tests.rs`, check C22) proves every one resolves.
//!
//! # Invariants
//! - A target the catalog does not list is [`TestClass::Fast`].
//! - Keys of `targets` name single targets, never a `@class` group.
//! - Unknown fields are rejected, so a misspelt key cannot silently select nothing.
//! - A `test_threads` cap is at least 1, and so is a `timeout_s` limit and a `shard` number.

use crate::glob::Glob;
use crate::sources::SourceIndex;
use crate::workspace::{TargetId, TargetKind, Workspace};
use crate::GateError;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;
use std::path::Path;

/// Where the catalog lives, relative to the repository root.
pub const CATALOG_PATH: &str = "crates/gate/suites.ron";

/// How expensive a test target is to run, which decides the tiers it runs in (blueprint §3.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum TestClass {
    /// Under about 20 s on an idle machine, no GPU, no valgrind. The default.
    Fast,
    /// Headless but long: whole battles, whole matrices, ffmpeg.
    Slow,
    /// Launches GPU children through `crates/client/tests/support/gpu_run.rs`.
    Gpu,
    /// Counts allocations under valgrind.
    Valgrind,
}

impl TestClass {
    /// Every class.
    pub const ALL: [Self; 4] = [Self::Fast, Self::Slow, Self::Gpu, Self::Valgrind];

    /// The class's lower-case name, as written after `@` in a [`TargetRef`].
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Fast => "fast",
            Self::Slow => "slow",
            Self::Gpu => "gpu",
            Self::Valgrind => "valgrind",
        }
    }

    /// Whether a crate change runs this class unconditionally (`fast`, `slow`), rather than only
    /// on a trigger (`gpu`, `valgrind`).
    #[must_use]
    pub fn runs_on_crate_change(self) -> bool {
        matches!(self, Self::Fast | Self::Slow)
    }
}

impl fmt::Display for TestClass {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// The text of [`TargetRef::Callers`] in the catalog.
pub const CALLERS: &str = "@callers";

/// A name for one target, for every target of one class in one crate, or (as a downstream
/// value only) for every target that calls the contract's crate.
///
/// Written `crate/lib`, `crate/bin/<name>`, `crate/<integration test>`, `crate/@<class>` or
/// `@callers`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TargetRef {
    /// Exactly one target.
    Target(TargetId),
    /// Every target of `class` in `package`.
    Class {
        /// The workspace crate.
        package: String,
        /// The class all named targets have.
        class: TestClass,
    },
    /// Every target outside the downstream key's crate whose own files (support files
    /// included) name `<key>::` in code, computed from the sources
    /// ([`crate::SourceIndex::callers_of`]). Valid only as a `downstream` value.
    Callers,
}

impl TargetRef {
    /// Parses a reference as written in the catalog.
    ///
    /// # Errors
    /// [`GateError::Catalog`] when the text has no `/`, an empty part, or an unknown class.
    pub fn parse(text: &str) -> Result<Self, GateError> {
        let bad = |why: &str| GateError::Catalog(format!("target reference `{text}` {why}"));
        if text == CALLERS {
            return Err(bad("is valid only as a `downstream` value"));
        }
        let (package, rest) = text
            .split_once('/')
            .ok_or_else(|| bad("must be `crate/target`"))?;
        if package.is_empty() || rest.is_empty() {
            return Err(bad("has an empty part"));
        }
        if let Some(class) = rest.strip_prefix('@') {
            let class = TestClass::ALL
                .into_iter()
                .find(|known| known.name() == class)
                .ok_or_else(|| bad("names no class (fast, slow, gpu, valgrind)"))?;
            return Ok(Self::Class {
                package: package.to_string(),
                class,
            });
        }
        let kind = if rest == "lib" {
            TargetKind::Lib
        } else if let Some(bin) = rest.strip_prefix("bin/") {
            TargetKind::Bin(bin.to_string())
        } else {
            TargetKind::Test(rest.to_string())
        };
        if matches!(&kind, TargetKind::Bin(n) | TargetKind::Test(n) if n.is_empty() || n.contains('/'))
        {
            return Err(bad("names no single target"));
        }
        Ok(Self::Target(TargetId {
            package: package.to_string(),
            kind,
        }))
    }

    /// Parses a `downstream` value: any reference [`TargetRef::parse`] accepts, or
    /// `@callers`.
    ///
    /// # Errors
    /// As [`TargetRef::parse`].
    pub fn parse_downstream(text: &str) -> Result<Self, GateError> {
        if text == CALLERS {
            Ok(Self::Callers)
        } else {
            Self::parse(text)
        }
    }

    /// The crate the reference points into; `None` for [`TargetRef::Callers`], whose targets
    /// lie in whichever crates call the key.
    #[must_use]
    pub fn package(&self) -> Option<&str> {
        match self {
            Self::Target(id) => Some(&id.package),
            Self::Class { package, .. } => Some(package),
            Self::Callers => None,
        }
    }
}

impl fmt::Display for TargetRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Target(id) => write!(f, "{id}"),
            Self::Class { package, class } => write!(f, "{package}/@{class}"),
            Self::Callers => f.write_str(CALLERS),
        }
    }
}

/// A target that is not `fast`: its class, the extra paths that trigger it, and its test
/// thread cap.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TargetEntry {
    /// The target's class.
    pub class: TestClass,
    /// Paths whose change selects this target, beyond its own source files.
    pub triggers: Vec<Glob>,
    /// The most libtest threads the gate runs it with (`--test-threads`), or `None` for
    /// libtest's default of one per CPU. Bounds the peak memory of a binary whose tests each
    /// hold a whole Bevy app (blueprint Amendment 2).
    pub test_threads: Option<u32>,
    /// Whether the target must run alone, with no other executable running: a test proven
    /// load-sensitive (plan 2026-11-11-faster-gates §3.6, L-2).
    pub exclusive: bool,
    /// Its time limit in seconds, replacing the limit computed from its last wall time
    /// (`execute.rs`), or `None` for the computed limit.
    pub timeout_s: Option<u64>,
    /// The shard of a sharded `full` run that runs it (`cargo gate full` with
    /// `SPACE_SCUFFLE_GATE_SHARD=<k>/<n>`, `shard.rs`), or `None` for the last shard, which runs
    /// every target the catalog assigns to no other shard.
    pub shard: Option<u32>,
    /// Whether only the `full` tier runs it: `package` and `merge` leave it out of every
    /// selection, whatever the change (Q0252 item 4). `full` and CI still run it.
    pub full_only: bool,
}

/// A path rule: a change under `paths` selects `targets` and the `fast`/`slow` targets of
/// `crates`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PathRule {
    /// The rule's name, printed by `explain`.
    pub name: String,
    /// The paths the rule covers.
    pub paths: Vec<Glob>,
    /// Targets selected whatever their class.
    pub targets: Vec<TargetRef>,
    /// Crates whose `fast` and `slow` targets are selected.
    pub crates: Vec<String>,
}

/// An extra command of the `package` and `full` tiers, such as a golden replay in release.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandStep {
    /// The step's name, printed by `explain` and in the result table.
    pub name: String,
    /// Paths whose change makes `package` run the step; `full` always runs it.
    pub paths: Vec<Glob>,
    /// The program, `cargo` for every step today.
    pub program: String,
    /// Its arguments.
    pub args: Vec<String>,
    /// Extra environment variables.
    pub env: BTreeMap<String, String>,
}

/// The parsed catalog.
#[derive(Clone, Debug)]
pub struct SuiteCatalog {
    /// Paths whose change selects the complete suite.
    pub global: Vec<Glob>,
    /// Paths that select nothing beyond fmt and the `always` targets.
    pub docs: Vec<Glob>,
    /// Targets every tier runs (the charter checks).
    pub always: Vec<TargetRef>,
    /// Targets that are not `fast`.
    pub targets: BTreeMap<TargetId, TargetEntry>,
    /// Path rules, in file order.
    pub rules: Vec<PathRule>,
    /// Per changed crate, the targets of its reverse dependencies it selects.
    pub downstream: BTreeMap<String, Vec<TargetRef>>,
    /// Extra commands.
    pub commands: Vec<CommandStep>,
    /// The boundary-stable skip (plan 2026-12-19-gate-boundary-and-sim-split D-6); `None`
    /// disables it.
    pub boundary: Option<BoundarySpec>,
}

/// The catalog's `boundary` section: which crates guard the boundary, which crates' targets a
/// stable boundary may prune, and the digest test and file that prove the outputs unchanged
/// (plan 2026-12-19-gate-boundary-and-sim-split D-1, D-6).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BoundarySpec {
    /// The guarded crates (the simulation crates): a change to them may prune.
    pub guarded: Vec<String>,
    /// The crates whose downstream-only targets a stable boundary prunes.
    pub pruned: Vec<String>,
    /// The test target that recomputes the boundary digest and compares it with the file.
    pub digest_target: TargetId,
    /// The committed digest file, relative to the repository root.
    pub digest_file: String,
}

/// The file's syntax, before globs and references are checked.
#[derive(Deserialize)]
#[serde(rename = "SuiteCatalog", deny_unknown_fields)]
struct RawCatalog {
    global: Vec<String>,
    docs: Vec<String>,
    #[serde(default)]
    always: Vec<String>,
    #[serde(default)]
    targets: BTreeMap<String, RawEntry>,
    #[serde(default)]
    rules: Vec<RawRule>,
    #[serde(default)]
    downstream: BTreeMap<String, Vec<String>>,
    #[serde(default)]
    commands: Vec<RawCommand>,
    #[serde(default)]
    boundary: Option<RawBoundary>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawBoundary {
    guarded: Vec<String>,
    pruned: Vec<String>,
    digest_target: String,
    digest_file: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawEntry {
    class: TestClass,
    #[serde(default)]
    triggers: Vec<String>,
    #[serde(default)]
    test_threads: Option<u32>,
    #[serde(default)]
    exclusive: bool,
    #[serde(default)]
    timeout_s: Option<u64>,
    #[serde(default)]
    shard: Option<u32>,
    #[serde(default)]
    full_only: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawRule {
    name: String,
    paths: Vec<String>,
    #[serde(default)]
    targets: Vec<String>,
    #[serde(default)]
    crates: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawCommand {
    name: String,
    paths: Vec<String>,
    program: String,
    args: Vec<String>,
    #[serde(default)]
    env: BTreeMap<String, String>,
}

/// Compiles every pattern of `patterns`.
fn globs(patterns: &[String]) -> Result<Vec<Glob>, GateError> {
    patterns.iter().map(|pattern| Glob::new(pattern)).collect()
}

/// Parses every reference of `texts`.
fn refs(texts: &[String]) -> Result<Vec<TargetRef>, GateError> {
    texts.iter().map(|text| TargetRef::parse(text)).collect()
}

/// Checks the `boundary` section's syntax: one named digest target, a relative digest file, and
/// no crate both guarded and pruned.
fn parse_boundary(raw: &RawBoundary) -> Result<BoundarySpec, GateError> {
    let TargetRef::Target(digest_target) = TargetRef::parse(&raw.digest_target)? else {
        return Err(GateError::Catalog(format!(
            "boundary: digest_target `{}` must name one target, not a class",
            raw.digest_target
        )));
    };
    if raw.digest_file.is_empty() || raw.digest_file.starts_with('/') {
        return Err(GateError::Catalog(format!(
            "boundary: digest_file `{}` must be a path relative to the repository root",
            raw.digest_file
        )));
    }
    if let Some(both) = raw.guarded.iter().find(|name| raw.pruned.contains(name)) {
        return Err(GateError::Catalog(format!(
            "boundary: `{both}` is both guarded and pruned"
        )));
    }
    Ok(BoundarySpec {
        guarded: raw.guarded.clone(),
        pruned: raw.pruned.clone(),
        digest_target,
        digest_file: raw.digest_file.clone(),
    })
}

impl SuiteCatalog {
    /// Parses catalog text; `path` only names the file in errors.
    ///
    /// # Errors
    /// [`GateError::CatalogSyntax`] for invalid RON or unknown fields; [`GateError::Glob`] for a
    /// malformed pattern; [`GateError::Catalog`] for a malformed reference or a `targets` key
    /// naming a class group.
    pub fn parse(text: &str, path: &Path) -> Result<Self, GateError> {
        let raw: RawCatalog = ron::from_str(text).map_err(|source| GateError::CatalogSyntax {
            path: path.to_path_buf(),
            source,
        })?;
        let mut targets = BTreeMap::new();
        for (key, entry) in &raw.targets {
            let TargetRef::Target(id) = TargetRef::parse(key)? else {
                return Err(GateError::Catalog(format!(
                    "`targets` key `{key}` must name one target, not a class"
                )));
            };
            if entry.test_threads == Some(0) {
                return Err(GateError::Catalog(format!(
                    "`{key}`: test_threads must be at least 1"
                )));
            }
            if entry.timeout_s == Some(0) {
                return Err(GateError::Catalog(format!(
                    "`{key}`: timeout_s must be at least 1"
                )));
            }
            if entry.shard == Some(0) {
                return Err(GateError::Catalog(format!("`{key}`: shard counts from 1")));
            }
            let entry = TargetEntry {
                class: entry.class,
                triggers: globs(&entry.triggers)?,
                test_threads: entry.test_threads,
                exclusive: entry.exclusive,
                timeout_s: entry.timeout_s,
                shard: entry.shard,
                full_only: entry.full_only,
            };
            targets.insert(id, entry);
        }
        let rules = raw
            .rules
            .iter()
            .map(|rule| {
                Ok(PathRule {
                    name: rule.name.clone(),
                    paths: globs(&rule.paths)?,
                    targets: refs(&rule.targets)?,
                    crates: rule.crates.clone(),
                })
            })
            .collect::<Result<_, GateError>>()?;
        let downstream = raw
            .downstream
            .iter()
            .map(|(krate, list)| {
                let list = list
                    .iter()
                    .map(|text| TargetRef::parse_downstream(text))
                    .collect::<Result<_, GateError>>()?;
                Ok((krate.clone(), list))
            })
            .collect::<Result<_, GateError>>()?;
        let commands = raw
            .commands
            .iter()
            .map(|command| {
                Ok(CommandStep {
                    name: command.name.clone(),
                    paths: globs(&command.paths)?,
                    program: command.program.clone(),
                    args: command.args.clone(),
                    env: command.env.clone(),
                })
            })
            .collect::<Result<_, GateError>>()?;
        let boundary = raw.boundary.as_ref().map(parse_boundary).transpose()?;
        Ok(Self {
            global: globs(&raw.global)?,
            docs: globs(&raw.docs)?,
            always: refs(&raw.always)?,
            targets,
            rules,
            downstream,
            commands,
            boundary,
        })
    }

    /// Reads and parses [`CATALOG_PATH`] under `root`.
    ///
    /// # Errors
    /// [`GateError::Io`] if the file cannot be read, else as [`SuiteCatalog::parse`].
    pub fn load(root: &Path) -> Result<Self, GateError> {
        let path = root.join(CATALOG_PATH);
        let text = std::fs::read_to_string(&path).map_err(|source| GateError::Io {
            path: path.clone(),
            source,
        })?;
        Self::parse(&text, &path)
    }

    /// The class of `target`: its catalog entry's, or [`TestClass::Fast`].
    #[must_use]
    pub fn class_of(&self, target: &TargetId) -> TestClass {
        self.targets
            .get(target)
            .map_or(TestClass::Fast, |entry| entry.class)
    }

    /// The `--test-threads` cap of `target`, or `None` for libtest's default.
    #[must_use]
    pub fn test_threads_of(&self, target: &TargetId) -> Option<u32> {
        self.targets
            .get(target)
            .and_then(|entry| entry.test_threads)
    }

    /// Whether `target` is marked `exclusive: true`.
    #[must_use]
    pub fn exclusive_of(&self, target: &TargetId) -> bool {
        self.targets
            .get(target)
            .is_some_and(|entry| entry.exclusive)
    }

    /// Whether `target` is marked `full_only: true`, so that only the `full` tier runs it.
    #[must_use]
    pub fn full_only_of(&self, target: &TargetId) -> bool {
        self.targets
            .get(target)
            .is_some_and(|entry| entry.full_only)
    }

    /// Every target marked `full_only: true`, spelt as in the catalog (`client/lib`), in order.
    #[must_use]
    pub fn full_only_targets(&self) -> Vec<String> {
        self.targets
            .iter()
            .filter(|(_, entry)| entry.full_only)
            .map(|(id, _)| id.to_string())
            .collect()
    }

    /// The `timeout_s` limit of `target`, if the catalog sets one.
    #[must_use]
    pub fn timeout_of(&self, target: &TargetId) -> Option<std::time::Duration> {
        self.targets
            .get(target)
            .and_then(|entry| entry.timeout_s)
            .map(std::time::Duration::from_secs)
    }

    /// The shard `target` is assigned to, or `None` for the last shard.
    #[must_use]
    pub fn shard_of(&self, target: &TargetId) -> Option<u32> {
        self.targets.get(target).and_then(|entry| entry.shard)
    }

    /// The targets `reference` names in `workspace`, in target order.
    ///
    /// # Errors
    /// [`GateError::Catalog`] when the crate or the single target does not exist, or for
    /// [`TargetRef::Callers`], which only [`SuiteCatalog::resolve_downstream`] resolves. A
    /// class group with no member resolves to nothing; the catalog test reports that
    /// separately.
    pub fn resolve(
        &self,
        reference: &TargetRef,
        workspace: &Workspace,
    ) -> Result<Vec<TargetId>, GateError> {
        let package = |name: &str| {
            workspace.package(name).ok_or_else(|| {
                GateError::Catalog(format!("`{reference}` names no workspace crate"))
            })
        };
        match reference {
            TargetRef::Target(id) => {
                let package = package(&id.package)?;
                if package.targets.iter().any(|target| &target.id == id) {
                    Ok(vec![id.clone()])
                } else {
                    Err(GateError::Catalog(format!(
                        "`{reference}` names no test target of `{}`",
                        package.name
                    )))
                }
            }
            TargetRef::Class {
                package: name,
                class,
            } => Ok(package(name)?
                .targets
                .iter()
                .filter(|target| self.class_of(&target.id) == *class)
                .map(|target| target.id.clone())
                .collect()),
            TargetRef::Callers => Err(GateError::Catalog(format!(
                "`{reference}` is valid only as a `downstream` value"
            ))),
        }
    }

    /// The targets `reference`, a value of the downstream contract of crate `key`, names:
    /// [`TargetRef::Callers`] resolves to `sources.callers_of(key)`, anything else as
    /// [`SuiteCatalog::resolve`].
    ///
    /// # Errors
    /// As [`SuiteCatalog::resolve`].
    pub fn resolve_downstream(
        &self,
        key: &str,
        reference: &TargetRef,
        workspace: &Workspace,
        sources: &SourceIndex,
    ) -> Result<Vec<TargetId>, GateError> {
        match reference {
            TargetRef::Callers => Ok(sources.callers_of(key).into_iter().collect()),
            other => self.resolve(other, workspace),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"SuiteCatalog(
        global: ["Cargo.toml"],
        docs: ["docs/**"],
        always: ["checks/@fast"],
        targets: {
            "app/gpu_tests": (class: Gpu, triggers: ["crates/app/src/render/**"], shard: Some(1)),
            "app/lib": (class: Slow),
            "app/heavy_tests": (class: Slow, test_threads: Some(2)),
            "app/touchy_tests": (class: Slow, exclusive: true, timeout_s: Some(600)),
            "app/soak_tests": (class: Slow, full_only: true),
        },
        rules: [(name: "shaders", paths: ["assets/shaders/**"], targets: ["app/@gpu"])],
        downstream: {"core": ["app/headless_tests"]},
        commands: [(name: "golden", paths: ["crates/core/**"], program: "cargo",
                    args: ["test"], env: {"A": "b"})],
    )"#;

    #[test]
    fn a_complete_catalog_parses() -> Result<(), GateError> {
        let catalog = SuiteCatalog::parse(SAMPLE, Path::new("suites.ron"))?;
        assert_eq!(catalog.global.len(), 1);
        assert_eq!(catalog.rules[0].name, "shaders");
        let lib = TargetId::lib("app");
        assert_eq!(catalog.class_of(&lib), TestClass::Slow);
        assert_eq!(
            catalog.class_of(&TargetId::test("app", "x")),
            TestClass::Fast
        );
        assert_eq!(catalog.commands[0].env["A"], "b");
        assert_eq!(
            catalog.test_threads_of(&TargetId::test("app", "heavy_tests")),
            Some(2)
        );
        assert_eq!(catalog.test_threads_of(&lib), None);
        let touchy = TargetId::test("app", "touchy_tests");
        assert!(catalog.exclusive_of(&touchy) && !catalog.exclusive_of(&lib));
        assert_eq!(
            catalog.timeout_of(&touchy),
            Some(std::time::Duration::from_secs(600))
        );
        assert_eq!(catalog.timeout_of(&lib), None);
        assert_eq!(catalog.test_threads_of(&TargetId::test("app", "x")), None);
        assert_eq!(
            catalog.shard_of(&TargetId::test("app", "gpu_tests")),
            Some(1)
        );
        assert_eq!(catalog.shard_of(&lib), None);
        assert_eq!(catalog.shard_of(&TargetId::test("app", "x")), None);
        let soak = TargetId::test("app", "soak_tests");
        assert!(catalog.full_only_of(&soak) && !catalog.full_only_of(&lib));
        assert_eq!(
            catalog.full_only_targets(),
            vec!["app/soak_tests".to_string()]
        );
        Ok(())
    }

    #[test]
    fn the_boundary_section_parses_and_is_checked() -> Result<(), GateError> {
        let path = Path::new("suites.ron");
        assert_eq!(SuiteCatalog::parse(SAMPLE, path)?.boundary, None);
        let with = |section: &str| {
            SAMPLE.replacen("commands:", &format!("{section}\n        commands:"), 1)
        };
        let good = with(
            r#"boundary: Some((guarded: ["core"], pruned: ["app"],
                digest_target: "core/digest_tests", digest_file: "crates/core/digest.ron")),"#,
        );
        let spec = SuiteCatalog::parse(&good, path)?
            .boundary
            .ok_or_else(|| GateError::Catalog("the section was dropped".to_string()))?;
        assert_eq!(spec.guarded, ["core"]);
        assert_eq!(spec.pruned, ["app"]);
        assert_eq!(spec.digest_target, TargetId::test("core", "digest_tests"));
        assert_eq!(spec.digest_file, "crates/core/digest.ron");
        assert_eq!(
            SuiteCatalog::parse(&with("boundary: None,"), path)?.boundary,
            None
        );
        for bad in [
            good.replace("core/digest_tests", "core/@slow"),
            good.replace("crates/core/digest.ron", "/abs/digest.ron"),
            good.replace("pruned: [\"app\"]", "pruned: [\"core\"]"),
            good.replace("digest_file:", "extra: 1, digest_file:"),
        ] {
            assert!(SuiteCatalog::parse(&bad, path).is_err(), "{bad}");
        }
        Ok(())
    }

    #[test]
    fn references_round_trip_through_display() -> Result<(), GateError> {
        for text in [
            "a/lib",
            "a/bin/tool",
            "a/some_tests",
            "a/@gpu",
            "a/@valgrind",
        ] {
            assert_eq!(TargetRef::parse(text)?.to_string(), text);
        }
        Ok(())
    }

    #[test]
    fn malformed_references_are_errors() {
        for bad in ["nocrate", "/x", "a/", "a/@huge", "a/bin/", "a/x/y"] {
            assert!(TargetRef::parse(bad).is_err(), "{bad:?} must be rejected");
        }
    }

    #[test]
    fn callers_parses_only_as_a_downstream_value() -> Result<(), GateError> {
        assert!(matches!(
            TargetRef::parse(CALLERS),
            Err(GateError::Catalog(why)) if why.contains("downstream")
        ));
        assert_eq!(TargetRef::parse_downstream(CALLERS)?, TargetRef::Callers);
        assert_eq!(TargetRef::Callers.to_string(), CALLERS);
        assert_eq!(TargetRef::Callers.package(), None);
        let callers = SAMPLE.replace("\"app/headless_tests\"]", "\"@callers\"]");
        let catalog = SuiteCatalog::parse(&callers, Path::new("s"))?;
        assert_eq!(catalog.downstream["core"], vec![TargetRef::Callers]);
        for misplaced in [
            SAMPLE.replace("[\"checks/@fast\"]", "[\"@callers\"]"),
            SAMPLE.replace("targets: [\"app/@gpu\"]", "targets: [\"@callers\"]"),
        ] {
            assert!(matches!(
                SuiteCatalog::parse(&misplaced, Path::new("s")),
                Err(GateError::Catalog(_))
            ));
        }
        Ok(())
    }

    #[test]
    fn callers_resolves_from_the_source_index() -> Result<(), GateError> {
        let catalog = SuiteCatalog::parse(SAMPLE, Path::new("s"))?;
        let mut workspace = Workspace::default();
        workspace.packages.insert(
            "app".to_string(),
            crate::workspace::Package {
                name: "app".to_string(),
                version: "0.1.0".to_string(),
                dir: "crates/app".to_string(),
                dependencies: BTreeMap::new(),
                targets: Vec::new(),
            },
        );
        let caller = TargetId::test("app", "x_tests");
        let sources = SourceIndex::from_files(BTreeMap::new())
            .with_callers("core", std::collections::BTreeSet::from([caller.clone()]));
        let resolved =
            catalog.resolve_downstream("core", &TargetRef::Callers, &workspace, &sources)?;
        assert_eq!(resolved, vec![caller]);
        assert!(catalog.resolve(&TargetRef::Callers, &workspace).is_err());
        Ok(())
    }

    #[test]
    fn unknown_fields_and_class_keys_are_rejected() {
        let typo = SAMPLE.replace("downstream:", "downstraem:");
        assert!(matches!(
            SuiteCatalog::parse(&typo, Path::new("s")),
            Err(GateError::CatalogSyntax { .. })
        ));
        let no_threads = SAMPLE.replace("test_threads: Some(2)", "test_threads: Some(0)");
        assert!(matches!(
            SuiteCatalog::parse(&no_threads, Path::new("s")),
            Err(GateError::Catalog(_))
        ));
        let no_time = SAMPLE.replace("timeout_s: Some(600)", "timeout_s: Some(0)");
        assert!(matches!(
            SuiteCatalog::parse(&no_time, Path::new("s")),
            Err(GateError::Catalog(_))
        ));
        let no_shard = SAMPLE.replace("shard: Some(1)", "shard: Some(0)");
        assert!(matches!(
            SuiteCatalog::parse(&no_shard, Path::new("s")),
            Err(GateError::Catalog(_))
        ));
        let group_key = SAMPLE.replace("\"app/lib\"", "\"app/@slow\"");
        assert!(matches!(
            SuiteCatalog::parse(&group_key, Path::new("s")),
            Err(GateError::Catalog(_))
        ));
    }
}
