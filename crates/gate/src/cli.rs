//! The command line of `cargo gate`.
//!
//! # Responsibility
//! Parses the arguments into a [`Command`] (blueprint §5.2), with typed options and a usage error
//! for anything it does not understand.
//!
//! # How it fits
//! `src/main.rs` parses with [`parse_args`] and hands the command to the runner. Parsing is a pure
//! function so every form is unit-tested; nothing here touches Git or Cargo.
//!
//! # Invariants
//! - An unknown subcommand, option or extra argument is an error, never ignored.
//! - A shard comes from `--shard`, else [`SHARD_VAR`]; only `full` takes one (`shard.rs`).
//! - Lanes come from `--jobs`, else [`JOBS_VAR`], else [`DEFAULT_JOBS`] (3: one GPU lane and two
//!   general lanes, accepted by the A/B of plan 2026-11-11-faster-gates §7 and §12; CI sets
//!   [`JOBS_VAR`] to 1).
//! - GPU jobs share the lanes as [`GPU_DRIVER_VAR`] says (note 2026-12-18-gpu-lavapipe-default
//!   D-4): `radv` keeps them serial; unset, `auto` and `lavapipe` put their children on
//!   `lavapipe`, so they share the lanes. Any other value is a usage error, as it is for the GPU
//!   harness. The environment is read once, by
//!   [`parse_args`]; [`parse_args_with`] takes it as a value, so parsing stays testable.

use crate::gate_queue::Priority;
use crate::schedule::GpuLanes;
use crate::shard::Shard;
use crate::tier::Tier;
use crate::GateError;
use std::path::PathBuf;

/// The usage text printed with every command-line error.
pub const USAGE: &str = "\
usage:
  cargo gate explain [<base> | <from>..<to>] [--tier quick|package|full]
                                  print the selection and the rule behind each target; run nothing
  cargo gate quick                before a push: fmt, clippy on changed crates, their fast tests and
                                  the slow tests whose triggers the change matches
  cargo gate package              required once before hand-back; writes a stamp
                                  (every tier also takes --resume after a red run)
  cargo gate merge <branch>       orchestrator, on main after `git merge --no-ff <branch>`
  cargo gate full                 the complete suite and the golden replays; writes a stamp
  cargo gate timings [--from-log <file>]
                                  targets whose recorded time contradicts their class and
                                  repeated flakes; with --from-log, the Markdown report of one
                                  `cargo test` log (CI's job summary)
  cargo gate suspects [<target>...] [--from-log <file>] [--base <rev>]
                                  the red rule's suspect list for failing targets, named or read
                                  from a `cargo test` log (a red CI run)
  cargo gate lock [--as merge|quick|package] -- <command> [<arg>...]
                                  run a command that is not a gate (a plain `cargo test`
                                  measurement) under the gate lock, queued with the priority
                                  given (default package); exits with the command's status
  cargo gate stop                 ask the gate holding the gate lock to kill its running tests,
                                  skip the rest and exit red without a stamp; never waits

options:
  --base <rev>        compare with this revision (default: `git merge-base HEAD <main>`)
  --main <ref>        the main branch (default: main)
  --jobs <n>          concurrent test executables: one GPU lane and n-1 general lanes (default
                      $SPACE_SCUFFLE_GATE_JOBS, else 3; 1 runs one executable at a time)
  --memory-budget-gib <x>   most the running targets' recorded peaks may sum to (default 40)
  --memory-ceiling-gib <x>  most the slice's live anon plus a starting target's peak may reach
                      (default: the cgroup limit minus 10 GiB)
  --target-memory-limit-gib <x>
                      kill and fail a test executable whose process tree passes x GiB of
                      anonymous memory (default $SPACE_SCUFFLE_GATE_TARGET_MEMORY_GIB, else no
                      limit; CI sets one below its runner's memory)
  --no-reuse          test even when a green stamp of this tree exists, or of a tree it differs
                      from only in docs (Q0250)
  --resume            reuse the passes of this tier's last runs on this tree (same rustc and
                      suites.ron) and run only the targets and steps that did not pass
  --log-dir <dir>     logs (default ~/scratch/logs/gate/<tree-hash>/<tier>/, a resumed run's in
                      resume-<unix time>/ and the repeat of a full run's in repeat/ below it)
  --stamp-dir <dir>   stamps (default ~/scratch/gate-stamps/)
  --no-boundary       package, merge and explain: never prune at a stable simulation boundary
                      (also $SPACE_SCUFFLE_GATE_NO_BOUNDARY=1)
  --no-run            select and build only
  --shard <k>/<n>     full only: run shard k of n of the complete suite and write no stamp
                      (default $SPACE_SCUFFLE_GATE_SHARD; the catalog's `shard` fields assign
                      targets, and the last shard runs every unassigned target and the steps)
  --from-log <file>   timings and suspects only: read a `cargo test` log

environment:
  SPACE_SCUFFLE_GPU_TEST_DRIVER
                      radv: GPU targets keep one GPU lane (their children take the GPU lock);
                      unset, auto or lavapipe: their children run on lavapipe with no lock and
                      GPU targets share every lane within the memory limits";

/// The environment variable that sets the lanes when `--jobs` is absent.
pub const JOBS_VAR: &str = "SPACE_SCUFFLE_GATE_JOBS";

/// The environment variable that turns the boundary skip off as `--no-boundary` does, when set
/// to `1`.
pub const NO_BOUNDARY_VAR: &str = "SPACE_SCUFFLE_GATE_NO_BOUNDARY";

/// The environment variable that sets the shard of `full` when `--shard` is absent.
pub const SHARD_VAR: &str = "SPACE_SCUFFLE_GATE_SHARD";

/// The environment variable that sets the per-target memory limit, in GiB, when
/// `--target-memory-limit-gib` is absent.
pub const TARGET_MEMORY_VAR: &str = "SPACE_SCUFFLE_GATE_TARGET_MEMORY_GIB";

/// The GPU test harness's driver request (`crates/client/tests/support/gpu_run.rs`,
/// `DRIVER_VAR`), which every test executable inherits from the gate. The gate reads it only to
/// choose [`GpuLanes`]; it never sets it.
pub const GPU_DRIVER_VAR: &str = "SPACE_SCUFFLE_GPU_TEST_DRIVER";

/// The lanes when neither `--jobs` nor [`JOBS_VAR`] sets them: one GPU lane and two general
/// lanes. The A/B of 2026-11-11 measured the test phase of the complete suite at 2,842 s against
/// 7,076 s with one lane, with no new failure (`docs/evidence/2026-11-11-gate-lanes.md` §3).
pub const DEFAULT_JOBS: usize = 3;

/// The memory budget when `--memory-budget-gib` is absent, in MiB (plan §3.2).
pub const DEFAULT_MEMORY_BUDGET_MIB: u64 = 40 * 1024;

/// What the live ceiling stays below the cgroup limit when `--memory-ceiling-gib` is absent, in
/// MiB (plan §3.2).
pub const CEILING_MARGIN_MIB: u64 = 10 * 1024;

/// Options shared by the commands.
#[derive(Clone, Debug, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent command-line switches, each turning one behaviour off or on"
)]
pub struct RunOptions {
    /// The revision to compare with, if given.
    pub base: Option<String>,
    /// The main branch.
    pub main_ref: String,
    /// Concurrent test executables.
    pub jobs: usize,
    /// Where logs go, if not the default.
    pub log_dir: Option<PathBuf>,
    /// Where stamps go, if not the default.
    pub stamp_dir: Option<PathBuf>,
    /// Build without running.
    pub no_run: bool,
    /// The memory budget of admission in MiB, if not the default.
    pub memory_budget_mib: Option<u64>,
    /// The live memory ceiling of admission in MiB, if not the cgroup limit minus the margin.
    pub memory_ceiling_mib: Option<u64>,
    /// The most one target's process tree may hold in MiB before the gate kills it and fails
    /// it, or `None` for no limit.
    pub target_memory_limit_mib: Option<u64>,
    /// Test even when a green stamp of the same tree could be reused, or one of an earlier tree
    /// carried over across a docs-only drift.
    pub no_reuse: bool,
    /// Reuse the passed targets and steps of this tier's recorded runs on the same tree, and
    /// run only the rest (plan 2026-11-11-faster-gates Amendment 1).
    pub resume: bool,
    /// The stop request file the gate polls; set by `main.rs` once it holds the gate lock.
    pub stop_file: Option<PathBuf>,
    /// For `full` only: the shard of the complete suite this run runs, or `None` for all of it.
    pub shard: Option<Shard>,
    /// How GPU jobs share the lanes, from [`GPU_DRIVER_VAR`] ([`gpu_lanes_from_env`]).
    pub gpu_lanes: GpuLanes,
    /// Never prune at a stable simulation boundary (`--no-boundary` or [`NO_BOUNDARY_VAR`];
    /// plan 2026-12-19-gate-boundary-and-sim-split D-7, F-1).
    pub no_boundary: bool,
}

impl Default for RunOptions {
    fn default() -> Self {
        Self {
            base: None,
            main_ref: "main".to_string(),
            jobs: DEFAULT_JOBS,
            log_dir: None,
            stamp_dir: None,
            no_run: false,
            memory_budget_mib: None,
            memory_ceiling_mib: None,
            target_memory_limit_mib: None,
            no_reuse: false,
            resume: false,
            stop_file: None,
            shard: None,
            gpu_lanes: GpuLanes::Shared,
            no_boundary: false,
        }
    }
}

/// One invocation of `cargo gate`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    /// Print the selection of `tier` for a change; run nothing.
    Explain {
        /// `<base>` or `<from>..<to>`; `None` means the merge base with main.
        spec: Option<String>,
        /// The tier to explain.
        tier: Tier,
        /// Shared options.
        options: RunOptions,
    },
    /// Run `quick`, `package` or `full`.
    Run {
        /// The tier.
        tier: Tier,
        /// Shared options.
        options: RunOptions,
    },
    /// Run the `merge` tier for a merged branch.
    Merge {
        /// The branch that was merged.
        branch: String,
        /// Shared options.
        options: RunOptions,
    },
    /// Print the class and flake report from the stamps, or the report of one log.
    Timings {
        /// A `cargo test` log to report on instead of the stamps.
        from_log: Option<PathBuf>,
        /// Shared options.
        options: RunOptions,
    },
    /// Print the red rule's suspect list (blueprint §3.5).
    Suspects {
        /// Failing targets named on the command line (`crate/test_name`, `crate/lib`).
        targets: Vec<String>,
        /// A `cargo test` log whose failing targets are added.
        from_log: Option<PathBuf>,
        /// Shared options; `--base` starts the search instead of the last green full stamp.
        options: RunOptions,
    },
    /// Ask the gate that holds the gate lock to stop (plan §3.4).
    Stop,
    /// Run a command that is not a gate under the gate lock, queued with `priority` (Q0252).
    Lock {
        /// The queue priority it waits with.
        priority: Priority,
        /// The program and its arguments; never empty.
        command: Vec<String>,
    },
}

/// Parses the arguments of `lock` after the word itself: `[--as <priority>] -- <command>…`.
fn parse_lock(rest: &[String]) -> Result<Command, GateError> {
    let usage = |message: &str| GateError::Usage(format!("lock: {message}"));
    let separator = rest
        .iter()
        .position(|arg| arg == "--")
        .ok_or_else(|| usage("put `--` before the command"))?;
    let (flags, command) = (&rest[..separator], &rest[separator + 1..]);
    let priority = match flags {
        [] => Priority::Package,
        [flag, value] if flag == "--as" => {
            Priority::parse(value).ok_or_else(|| usage(&format!("unknown priority `{value}`")))?
        }
        _ => return Err(usage("the only option is `--as merge|quick|package`")),
    };
    if command.is_empty() {
        return Err(usage("no command after `--`"));
    }
    Ok(Command::Lock {
        priority,
        command: command.to_vec(),
    })
}

/// A positive number of GiB as MiB.
fn gib_option(name: &str, text: &str) -> Result<u64, GateError> {
    text.parse::<f64>()
        .ok()
        .filter(|gib| gib.is_finite() && *gib > 0.0 && *gib < 1.0e6)
        .map(|gib| {
            // The filter bounds the value, so the rounded MiB fit a u64.
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let mib = (gib * 1024.0).round() as u64;
            mib.max(1)
        })
        .ok_or_else(|| GateError::Usage(format!("{name} needs a positive number, not `{text}`")))
}

/// The lanes [`JOBS_VAR`] asks for, if it is set to a positive number.
fn jobs_from_env(value: Option<&str>) -> Result<Option<usize>, GateError> {
    value
        .map(|text| {
            text.trim()
                .parse()
                .ok()
                .filter(|jobs| *jobs > 0)
                .ok_or_else(|| {
                    GateError::Usage(format!(
                        "{JOBS_VAR} must be a positive number, not `{text}`"
                    ))
                })
        })
        .transpose()
}

/// The options and positional arguments after the command word.
struct Flags {
    options: RunOptions,
    jobs_given: bool,
    tier: Tier,
    from_log: Option<PathBuf>,
    positional: Vec<String>,
}

/// Parses the options and positional arguments after the command word.
fn parse_flags(rest: &[String]) -> Result<Flags, GateError> {
    let usage = |message: String| GateError::Usage(message);
    let mut options = RunOptions::default();
    let mut jobs_given = false;
    let mut tier = Tier::Package;
    let mut from_log = None;
    let mut positional = Vec::new();
    let mut iter = rest.iter();
    while let Some(arg) = iter.next() {
        let mut value = |name: &str| {
            iter.next()
                .cloned()
                .ok_or_else(|| usage(format!("{name} needs a value")))
        };
        match arg.as_str() {
            "--base" => options.base = Some(value("--base")?),
            "--main" => options.main_ref = value("--main")?,
            "--jobs" => {
                let text = value("--jobs")?;
                options.jobs = text.parse().ok().filter(|jobs| *jobs > 0).ok_or_else(|| {
                    usage(format!("--jobs needs a positive number, not `{text}`"))
                })?;
                jobs_given = true;
            }
            "--memory-budget-gib" => {
                let text = value("--memory-budget-gib")?;
                options.memory_budget_mib = Some(gib_option("--memory-budget-gib", &text)?);
            }
            "--memory-ceiling-gib" => {
                let text = value("--memory-ceiling-gib")?;
                options.memory_ceiling_mib = Some(gib_option("--memory-ceiling-gib", &text)?);
            }
            "--target-memory-limit-gib" => {
                let text = value("--target-memory-limit-gib")?;
                options.target_memory_limit_mib =
                    Some(gib_option("--target-memory-limit-gib", &text)?);
            }
            "--no-reuse" => options.no_reuse = true,
            "--resume" => options.resume = true,
            "--log-dir" => options.log_dir = Some(PathBuf::from(value("--log-dir")?)),
            "--stamp-dir" => options.stamp_dir = Some(PathBuf::from(value("--stamp-dir")?)),
            "--no-run" => options.no_run = true,
            "--no-boundary" => options.no_boundary = true,
            "--shard" => options.shard = Some(Shard::parse(&value("--shard")?)?),
            "--from-log" => from_log = Some(PathBuf::from(value("--from-log")?)),
            "--tier" => {
                let text = value("--tier")?;
                tier = Tier::parse(&text)
                    .filter(|t| *t != Tier::Merge)
                    .ok_or_else(|| {
                        usage(format!("--tier: `{text}` is not quick, package or full"))
                    })?;
            }
            other if other.starts_with("--") => {
                return Err(usage(format!("unknown option {other}")))
            }
            other => positional.push(other.to_string()),
        }
    }
    Ok(Flags {
        options,
        jobs_given,
        tier,
        from_log,
        positional,
    })
}

/// Parses `args` (without the program name), reading [`JOBS_VAR`] from the environment.
///
/// # Errors
/// [`GateError::Usage`] for anything that is not one of the forms in [`USAGE`].
pub fn parse_args(args: &[String]) -> Result<Command, GateError> {
    let command = parse_args_with(args, std::env::var(JOBS_VAR).ok().as_deref())?;
    let command = with_shard_var(command, std::env::var(SHARD_VAR).ok().as_deref())?;
    let command = with_gpu_driver_var(command, std::env::var(GPU_DRIVER_VAR).ok().as_deref())?;
    let command = with_no_boundary_var(command, std::env::var(NO_BOUNDARY_VAR).ok().as_deref())?;
    with_target_memory_var(command, std::env::var(TARGET_MEMORY_VAR).ok().as_deref())
}

/// The GPU lane policy [`GPU_DRIVER_VAR`]'s value asks for: [`GpuLanes::Serial`] for `radv`,
/// whose children take the GPU lock one at a time, and [`GpuLanes::Shared`] for `lavapipe`,
/// `auto` or no value, whose children run on `lavapipe` with no lock on a host that has it.
///
/// # Errors
/// [`GateError::Usage`] for any other value, which the GPU harness would refuse too.
pub fn gpu_lanes_from_env(value: Option<&str>) -> Result<GpuLanes, GateError> {
    match value.map(str::trim) {
        None | Some("auto" | "lavapipe") => Ok(GpuLanes::Shared),
        Some("radv") => Ok(GpuLanes::Serial),
        Some(other) => Err(GateError::Usage(format!(
            "{GPU_DRIVER_VAR} must be radv, lavapipe or auto, not `{other}`"
        ))),
    }
}

/// Sets the GPU lane policy of a test run (`quick`, `package`, `full`, `merge`) from
/// `driver_var`, the value of [`GPU_DRIVER_VAR`] ([`gpu_lanes_from_env`]).
///
/// # Errors
/// As [`gpu_lanes_from_env`], for a test run only.
pub fn with_gpu_driver_var(
    mut command: Command,
    driver_var: Option<&str>,
) -> Result<Command, GateError> {
    if let Command::Run { options, .. } | Command::Merge { options, .. } = &mut command {
        options.gpu_lanes = gpu_lanes_from_env(driver_var)?;
    }
    Ok(command)
}

/// Sets the per-target memory limit of a test run (`quick`, `package`, `full`, `merge`) from
/// `limit_var`, the value of [`TARGET_MEMORY_VAR`] in GiB, when `--target-memory-limit-gib` did
/// not.
///
/// # Errors
/// [`GateError::Usage`] when the variable is set for a test run but is not a positive number.
pub fn with_target_memory_var(
    mut command: Command,
    limit_var: Option<&str>,
) -> Result<Command, GateError> {
    let (Command::Run { options, .. } | Command::Merge { options, .. }, Some(text)) =
        (&mut command, limit_var)
    else {
        return Ok(command);
    };
    if options.target_memory_limit_mib.is_none() {
        options.target_memory_limit_mib = Some(gib_option(TARGET_MEMORY_VAR, text.trim())?);
    }
    Ok(command)
}

/// Turns the boundary skip off for `explain`, `package` and `merge` when `var`, the value of
/// [`NO_BOUNDARY_VAR`], is `1`; `0` or no value leaves `--no-boundary` to decide.
///
/// # Errors
/// [`GateError::Usage`] for any other value.
pub fn with_no_boundary_var(mut command: Command, var: Option<&str>) -> Result<Command, GateError> {
    let off = match var.map(str::trim) {
        None | Some("" | "0") => false,
        Some("1") => true,
        Some(other) => {
            return Err(GateError::Usage(format!(
                "{NO_BOUNDARY_VAR} must be 1 or 0, not `{other}`"
            )))
        }
    };
    if let Command::Explain { options, .. }
    | Command::Run { options, .. }
    | Command::Merge { options, .. } = &mut command
    {
        options.no_boundary |= off;
    }
    Ok(command)
}

/// Sets the shard of a `full` run from `shard_var`, the value of [`SHARD_VAR`], when `--shard`
/// did not. Every other command ignores the variable, so a shell that exports it for CI's `full`
/// still runs `package` whole.
///
/// # Errors
/// [`GateError::Usage`] when the variable is set for `full` but is not `<k>/<n>`.
pub fn with_shard_var(command: Command, shard_var: Option<&str>) -> Result<Command, GateError> {
    match (command, shard_var) {
        (
            Command::Run {
                tier: Tier::Full,
                mut options,
            },
            Some(text),
        ) if options.shard.is_none() => {
            options.shard = Some(
                Shard::parse(text.trim())
                    .map_err(|error| GateError::Usage(format!("{SHARD_VAR}: {error}")))?,
            );
            Ok(Command::Run {
                tier: Tier::Full,
                options,
            })
        }
        (command, _) => Ok(command),
    }
}

/// Parses `args` (without the program name) with `jobs_var` as the value of [`JOBS_VAR`].
///
/// # Errors
/// As [`parse_args`].
pub fn parse_args_with(args: &[String], jobs_var: Option<&str>) -> Result<Command, GateError> {
    let usage = |message: String| GateError::Usage(message);
    let (word, rest) = args
        .split_first()
        .ok_or_else(|| usage("no command given".to_string()))?;
    if word == "lock" {
        return parse_lock(rest);
    }
    let Flags {
        mut options,
        jobs_given,
        tier,
        from_log,
        positional,
    } = parse_flags(rest)?;
    let extra = |count: usize| {
        if positional.len() > count {
            Err(usage(format!(
                "unexpected argument `{}`",
                positional[count]
            )))
        } else {
            Ok(())
        }
    };
    if !jobs_given {
        if let Some(jobs) = jobs_from_env(jobs_var)? {
            options.jobs = jobs;
        }
    }
    if options.shard.is_some() && word != "full" {
        return Err(usage(format!("--shard belongs to full, not {word}")));
    }
    if from_log.is_some() && !matches!(word.as_str(), "timings" | "suspects") {
        return Err(usage(format!(
            "--from-log belongs to timings and suspects, not {word}"
        )));
    }
    match word.as_str() {
        "explain" => {
            extra(1)?;
            Ok(Command::Explain {
                spec: positional.first().cloned().or(options.base.clone()),
                tier,
                options,
            })
        }
        "merge" => {
            extra(1)?;
            let branch = positional
                .first()
                .cloned()
                .ok_or_else(|| usage("merge needs the merged branch".to_string()))?;
            Ok(Command::Merge { branch, options })
        }
        "stop" => {
            extra(0)?;
            if rest.is_empty() {
                Ok(Command::Stop)
            } else {
                Err(usage("stop takes no options".to_string()))
            }
        }
        "timings" => {
            extra(0)?;
            Ok(Command::Timings { from_log, options })
        }
        "suspects" => {
            if positional.is_empty() && from_log.is_none() {
                return Err(usage(
                    "suspects needs failing targets or --from-log <file>".to_string(),
                ));
            }
            Ok(Command::Suspects {
                targets: positional,
                from_log,
                options,
            })
        }
        other => {
            extra(0)?;
            let tier = Tier::parse(other)
                .filter(|t| *t != Tier::Merge)
                .ok_or_else(|| usage(format!("unknown command `{other}`")))?;
            Ok(Command::Run { tier, options })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(line: &str) -> Result<Command, GateError> {
        let args: Vec<String> = line.split_whitespace().map(ToString::to_string).collect();
        parse_args_with(&args, None)
    }

    fn options_of(command: Result<Command, GateError>) -> Option<RunOptions> {
        match command {
            Ok(Command::Run { options, .. }) => Some(options),
            _ => None,
        }
    }

    #[test]
    fn jobs_come_from_the_flag_then_the_variable_then_the_default() {
        let args = |line: &str| -> Vec<String> {
            line.split_whitespace().map(ToString::to_string).collect()
        };
        let jobs = |line: &str, var: Option<&str>| {
            options_of(parse_args_with(&args(line), var)).map(|o| o.jobs)
        };
        assert_eq!(jobs("full --jobs 3", Some("1")), Some(3));
        assert_eq!(jobs("full", Some("2")), Some(2));
        assert_eq!(jobs("full", None), Some(DEFAULT_JOBS));
        assert_eq!(DEFAULT_JOBS, 3, "the lane count the A/B accepted");
        assert_eq!(RunOptions::default().jobs, 3);
        assert!(parse_args_with(&args("full"), Some("zero")).is_err());
        assert!(parse_args_with(&args("full"), Some("0")).is_err());
    }

    #[test]
    fn no_boundary_comes_from_the_flag_or_the_variable() -> Result<(), GateError> {
        let no_boundary = |command: &Command| match command {
            Command::Explain { options, .. }
            | Command::Run { options, .. }
            | Command::Merge { options, .. } => Some(options.no_boundary),
            _ => None,
        };
        assert_eq!(no_boundary(&parse("package")?), Some(false));
        assert_eq!(no_boundary(&parse("package --no-boundary")?), Some(true));
        assert_eq!(no_boundary(&parse("explain --no-boundary")?), Some(true));
        for (var, expected) in [(None, false), (Some("0"), false), (Some("1"), true)] {
            let command = with_no_boundary_var(parse("merge b")?, var)?;
            assert_eq!(no_boundary(&command), Some(expected), "{var:?}");
        }
        let flagged = with_no_boundary_var(parse("package --no-boundary")?, Some("0"))?;
        assert_eq!(
            no_boundary(&flagged),
            Some(true),
            "the variable never turns the flag off"
        );
        assert!(with_no_boundary_var(parse("package")?, Some("yes")).is_err());
        assert!(with_no_boundary_var(Command::Stop, Some("1")).is_ok());
        Ok(())
    }

    #[test]
    fn the_gpu_driver_variable_chooses_the_gpu_lanes_of_test_runs() -> Result<(), GateError> {
        let lanes = |line: &str, var: Option<&str>| -> Result<Option<GpuLanes>, GateError> {
            Ok(match with_gpu_driver_var(parse(line)?, var)? {
                Command::Run { options, .. } | Command::Merge { options, .. } => {
                    Some(options.gpu_lanes)
                }
                _ => None,
            })
        };
        assert_eq!(lanes("package", None)?, Some(GpuLanes::Shared));
        assert_eq!(lanes("full", Some("auto"))?, Some(GpuLanes::Shared));
        assert_eq!(lanes("quick", Some("lavapipe"))?, Some(GpuLanes::Shared));
        assert_eq!(lanes("package", Some(" radv "))?, Some(GpuLanes::Serial));
        assert_eq!(lanes("merge b", Some("radv"))?, Some(GpuLanes::Serial));
        let refused = lanes("full", Some("nvidia"));
        let message = match refused {
            Err(GateError::Usage(message)) => message,
            other => format!("not a usage error: {other:?}"),
        };
        assert!(message.contains(GPU_DRIVER_VAR), "{message}");
        assert!(
            with_gpu_driver_var(parse("timings")?, Some("nvidia")).is_ok(),
            "a command that runs no tests ignores it"
        );
        assert_eq!(RunOptions::default().gpu_lanes, GpuLanes::Shared);
        Ok(())
    }

    #[test]
    fn the_target_memory_variable_sets_the_limit_of_test_runs_only() -> Result<(), GateError> {
        let limit = |line: &str, var: Option<&str>| -> Result<Option<u64>, GateError> {
            let command = with_target_memory_var(parse(line)?, var)?;
            Ok(options_of(Ok(command)).and_then(|o| o.target_memory_limit_mib))
        };
        assert_eq!(limit("full", Some("10"))?, Some(10_240));
        assert_eq!(limit("package", Some(" 9.5 "))?, Some(9_728));
        assert_eq!(limit("full", None)?, None);
        assert_eq!(
            limit("full --target-memory-limit-gib 8", Some("10"))?,
            Some(8_192),
            "the option wins over the variable"
        );
        assert!(limit("full", Some("zero")).is_err());
        assert!(limit("full", Some("0")).is_err());
        assert!(
            with_target_memory_var(parse("timings")?, Some("zero")).is_ok(),
            "a command that runs no tests ignores it"
        );
        Ok(())
    }

    #[test]
    fn memory_options_and_no_reuse_parse() {
        let options = options_of(parse(
            "full --memory-budget-gib 40 --memory-ceiling-gib 55.5 --target-memory-limit-gib 9.5 \
             --no-reuse",
        ));
        let expected = RunOptions {
            memory_budget_mib: Some(40 * 1024),
            memory_ceiling_mib: Some(56_832),
            target_memory_limit_mib: Some(9_728),
            no_reuse: true,
            ..RunOptions::default()
        };
        assert_eq!(options, Some(expected));
        for bad in ["0", "-3", "x", "inf"] {
            assert!(parse(&format!("full --memory-budget-gib {bad}")).is_err());
            assert!(parse(&format!("full --memory-ceiling-gib {bad}")).is_err());
            assert!(parse(&format!("full --target-memory-limit-gib {bad}")).is_err());
        }
    }

    #[test]
    fn a_shard_comes_from_the_flag_then_the_variable_and_only_for_full() -> Result<(), GateError> {
        let shard = |command: Result<Command, GateError>| options_of(command).and_then(|o| o.shard);
        assert_eq!(shard(parse("full --shard 2/3")), Some(Shard::parse("2/3")?));
        assert_eq!(shard(parse("full")), None);
        let from_var = with_shard_var(parse("full")?, Some("1/3"))?;
        assert_eq!(shard(Ok(from_var)), Some(Shard::parse("1/3")?));
        let flag_wins = with_shard_var(parse("full --shard 3/3")?, Some("1/3"))?;
        assert_eq!(shard(Ok(flag_wins)), Some(Shard::parse("3/3")?));
        // The variable leaves every other command whole; the flag is an error there.
        let package = with_shard_var(parse("package")?, Some("1/3"))?;
        assert_eq!(shard(Ok(package)), None);
        for line in [
            "package --shard 1/2",
            "quick --shard 1/2",
            "merge b --shard 1/2",
        ] {
            assert!(matches!(parse(line), Err(GateError::Usage(_))), "{line}");
        }
        for bad in ["0/2", "3/2", "1/0", "x", "1/", "/2", "1/2/3"] {
            assert!(parse(&format!("full --shard {bad}")).is_err(), "{bad}");
            assert!(with_shard_var(parse("full")?, Some(bad)).is_err(), "{bad}");
        }
        Ok(())
    }

    #[test]
    fn resume_parses_for_every_tier() -> Result<(), GateError> {
        for line in ["quick --resume", "package --resume", "full --resume"] {
            assert_eq!(
                options_of(parse(line)).map(|o| o.resume),
                Some(true),
                "{line}"
            );
        }
        assert!(
            matches!(parse("merge feature --resume")?, Command::Merge { options, .. } if options.resume)
        );
        assert_eq!(options_of(parse("package")).map(|o| o.resume), Some(false));
        Ok(())
    }

    #[test]
    fn lock_parses_a_priority_and_a_command_after_the_separator() -> Result<(), GateError> {
        assert_eq!(
            parse("lock -- cargo test --workspace")?,
            Command::Lock {
                priority: Priority::Package,
                command: ["cargo", "test", "--workspace"].map(String::from).to_vec(),
            }
        );
        assert_eq!(
            parse("lock --as quick -- true")?,
            Command::Lock {
                priority: Priority::Quick,
                command: vec!["true".to_string()],
            }
        );
        for mistake in [
            "lock",
            "lock cargo test",
            "lock --",
            "lock --as urgent -- true",
            "lock --jobs 2 -- true",
        ] {
            assert!(parse(mistake).is_err(), "{mistake}");
        }
        Ok(())
    }

    #[test]
    fn stop_parses_with_no_options() -> Result<(), GateError> {
        assert_eq!(parse("stop")?, Command::Stop);
        assert!(parse("stop --jobs 2").is_err());
        assert!(parse("stop now").is_err());
        Ok(())
    }

    #[test]
    fn tiers_parse_with_their_options() -> Result<(), GateError> {
        assert_eq!(
            parse("package --jobs 4 --base origin/main --no-run")?,
            Command::Run {
                tier: Tier::Package,
                options: RunOptions {
                    base: Some("origin/main".into()),
                    jobs: 4,
                    no_run: true,
                    ..RunOptions::default()
                }
            }
        );
        assert!(matches!(
            parse("quick")?,
            Command::Run {
                tier: Tier::Quick,
                ..
            }
        ));
        assert!(matches!(
            parse("full")?,
            Command::Run {
                tier: Tier::Full,
                ..
            }
        ));
        Ok(())
    }

    #[test]
    fn explain_takes_a_base_or_a_range_and_a_tier() -> Result<(), GateError> {
        assert_eq!(
            parse("explain abc^1..abc --tier quick")?,
            Command::Explain {
                spec: Some("abc^1..abc".into()),
                tier: Tier::Quick,
                options: RunOptions::default(),
            }
        );
        assert!(matches!(
            parse("explain")?,
            Command::Explain {
                spec: None,
                tier: Tier::Package,
                ..
            }
        ));
        Ok(())
    }

    #[test]
    fn merge_needs_its_branch() -> Result<(), GateError> {
        assert!(
            matches!(parse("merge feature")?, Command::Merge { branch, .. } if branch == "feature")
        );
        assert!(parse("merge").is_err());
        Ok(())
    }

    #[test]
    fn timings_and_suspects_read_logs() -> Result<(), GateError> {
        assert_eq!(
            parse("timings --from-log ci.log")?,
            Command::Timings {
                from_log: Some(PathBuf::from("ci.log")),
                options: RunOptions::default(),
            }
        );
        assert_eq!(
            parse("suspects client/lib sim_core/a_tests --base abc")?,
            Command::Suspects {
                targets: vec!["client/lib".into(), "sim_core/a_tests".into()],
                from_log: None,
                options: RunOptions {
                    base: Some("abc".into()),
                    ..RunOptions::default()
                },
            }
        );
        assert!(matches!(
            parse("suspects --from-log ci.log")?,
            Command::Suspects { targets, from_log: Some(_), .. } if targets.is_empty()
        ));
        Ok(())
    }

    #[test]
    fn mistakes_are_usage_errors() {
        for line in [
            "",
            "everything",
            "package --jobs 0",
            "package --jobs",
            "package --frobnicate",
            "package extra",
            "explain a b",
            "explain --tier merge",
            "merge",
            "suspects",
            "package --from-log x.log",
            "timings --from-log",
            "timings extra",
        ] {
            assert!(
                matches!(parse(line), Err(GateError::Usage(_))),
                "`{line}` must be a usage error"
            );
        }
    }
}
