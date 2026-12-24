//! Behavioural tests of the Vulkan validation gate in `support/gpu_run.rs` (remediation Q-7).
//!
//! # Invariants Verified
//! - The parser extracts severity and message ID from real `wgpu_hal` log lines.
//! - The gate fails on an unlisted ID, a missing layer, or an `ERROR` from another subsystem.
//! - Real validation output reaches the gate: best-practices checks produce findings in the same
//!   run path as the clean runs. Without this control a broken capture would look like a clean run.
//! - Live battle mode, which builds a different pipeline set from the lab, is clean.
//! - Driver selection (`docs/plans/2026-11-03-gpu-test-harness.md`, decision D1) picks `radv` only
//!   with every host prerequisite, and a forced driver never falls back.
//! - The GPU lock (decision D2) is held by a child exactly while it runs, a busy lock times out
//!   without starting the child and is recorded in the ledger as `exit=lock-timeout`, and a lock
//!   held by an ancestor fails at once, whether the ancestor is `flock(1)` itself or a shell that
//!   locked through a `flock(1)` helper, as `with-gpu-lock` does. These tests lock a private file
//!   and run on every host, CI included.
//! - The lock log (B-413): a `radv` child's hold is logged in the lock directory's `gpu-lock.log` in
//!   `with-gpu-lock`'s format, an `ACQUIRE` before the child runs and a `RELEASE` after it (a
//!   `TIMEOUT` for an expired wait), so the other users of the host see it; a failed write is said
//!   on stderr and never fails the run. These tests use a temporary lock directory.
//! - The software slots (B-407): `lavapipe` children take a slot of their test process, never the
//!   shared GPU lock, and the process has as many as libtest has test threads (1 unless asked), so
//!   plain `cargo test` never renders two at once; a wait is recorded outside the run time, and an
//!   expired wait names the holders.
//! - The fair queue (plan `2026-11-17-gpu-test-readback`, Amendment 5, B-136) serves waiters in
//!   order of arrival, ignores dead, reused and expired tickets, and lets no series of short holds
//!   starve a queued waiter. These tests use a private lock file and queue directory.
//! - `radv` never lowers terrain anisotropy (decision D7), and every run proves the adapter it
//!   rendered on (decision D6).
//! - An offscreen child (plan `2026-11-17-gpu-test-readback`, D-7, T-5) starts with no display
//!   wrapper and none of the display variables, keeps the driver, the lock and the test-display
//!   flag, and is recorded as `display=offscreen`; a windowed child keeps its virtual display.
//! - Every `#import` of a shipped shader is one Bevy's pipeline cache waits for: a named import is
//!   a Bevy module, a shipped module is imported by its asset path (B-256).

#![allow(clippy::expect_used, clippy::panic)]

#[allow(
    dead_code,
    reason = "shared by several test binaries that each use a subset"
)]
#[path = "support/gpu_run.rs"]
mod gpu_run;

#[allow(
    dead_code,
    reason = "shared by several test binaries that each use a subset"
)]
#[path = "support/shader_ir.rs"]
mod shader_ir;

use gpu_run::{
    AdapterEvidence, AllowedValidationId, ChildDisplay, DisplayRequest, DisplaySelectionError,
    DisplayServer, DriverRequest, DriverSelectionError, FindingSeverity, GpuCommand, GpuDriver,
    GpuLock, GpuLockError, GpuLockPaths, GpuUse, HostDisplay, HostGpu, LockEvent, LockHolder,
    LockHome, LockLogger, MissingDisplayTool, MissingPrerequisite, RenderNode, SoftwareSlots,
    Ticket, ValidationReport, LOCK_WAIT_VAR, VALIDATION_ALLOWLIST,
};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant, SystemTime};

/// Stderr excerpt in the exact form produced by the real client, including ANSI colours.
const ACTIVE_HEADER: &str = "\u{1b}[2m2026-11-01T22:32:19.649733Z\u{1b}[0m \u{1b}[32m INFO\u{1b}[0m \
\u{1b}[2mwgpu_hal::vulkan::instance\u{1b}[0m\u{1b}[2m:\u{1b}[0m GENERAL [Loader Message (0x0)]\n\
\tInsert instance layer \"VK_LAYER_KHRONOS_validation\" (/usr/lib/libVkLayer_khronos_validation.so)\n";

/// A real finding as logged at `WARN`, with the `objects:` record that follows it.
const WARNING_FINDING: &str = "\u{1b}[2m2026-11-01T22:33:29.407577Z\u{1b}[0m \u{1b}[33m WARN\u{1b}[0m \
\u{1b}[2mwgpu_hal::vulkan::instance\u{1b}[0m\u{1b}[2m:\u{1b}[0m \
PERFORMANCE [BestPractices-vkCreateRenderPass-image-requires-memory (0x3c9ca6b2)]\n\
\tvkCreateRenderPass(): Attachment 0 uses LOAD_OP_CLEAR\n\
2026-11-01T22:33:29.407580Z  WARN wgpu_hal::vulkan::instance: \tobjects: (type: DEVICE, hndl: 0x1, name: ?)\n";

/// Allowlist for tests of the matching logic, independent of the real one.
const TEST_ALLOWLIST: &[AllowedValidationId] = &[AllowedValidationId {
    id: "BestPractices-vkCreateRenderPass-image-requires-memory",
    reason: "fixture entry for the allowlist matching test",
}];

#[test]
fn clean_output_with_active_layer_has_no_violations() {
    let report = ValidationReport::parse(ACTIVE_HEADER);
    assert!(report.layer_active);
    assert_eq!(
        report.violations(VALIDATION_ALLOWLIST),
        Vec::<String>::new()
    );
}

#[test]
fn stderr_without_the_layer_fails_even_when_it_has_no_findings() {
    let report = ValidationReport::parse("2026-11-01T22:32:19.6Z  INFO client: started\n");
    assert!(!report.layer_active);
    let violations = report.violations(VALIDATION_ALLOWLIST);
    assert_eq!(violations.len(), 1);
    assert!(violations[0].contains("was not inserted"), "{violations:?}");
}

#[test]
fn warning_finding_is_parsed_once_and_detail_records_are_not_findings() {
    let report = ValidationReport::parse(&format!("{ACTIVE_HEADER}{WARNING_FINDING}"));
    assert_eq!(report.findings.len(), 1);
    let finding = &report.findings[0];
    assert_eq!(finding.severity, FindingSeverity::Warning);
    assert_eq!(
        finding.id,
        "BestPractices-vkCreateRenderPass-image-requires-memory"
    );
    assert_eq!(
        finding.message,
        "vkCreateRenderPass(): Attachment 0 uses LOAD_OP_CLEAR"
    );
}

#[test]
fn error_finding_with_validation_id_is_an_unlisted_violation() {
    let stderr = format!(
        "{ACTIVE_HEADER}2026-11-01T22:40:00.000000Z ERROR wgpu_hal::vulkan::instance: \
         VALIDATION [VUID-vkCmdDraw-None-08600 (0x4768cf39)]\n\tvkCmdDraw(): descriptor not bound\n"
    );
    let report = ValidationReport::parse(&stderr);
    assert_eq!(report.findings[0].severity, FindingSeverity::Error);
    assert_eq!(report.findings[0].id, "VUID-vkCmdDraw-None-08600");
    let violations = report.violations(VALIDATION_ALLOWLIST);
    assert_eq!(violations.len(), 1);
    assert!(violations[0].contains("VUID-vkCmdDraw-None-08600"));
}

#[test]
fn unstructured_wgpu_hal_warning_is_not_dropped() {
    let stderr = format!(
        "{ACTIVE_HEADER}2026-11-01T22:40:00.000000Z  WARN wgpu_hal::vulkan::instance: \
         InstanceFlags::VALIDATION requested, but unable to find layer: VK_LAYER_KHRONOS_validation\n"
    );
    let report = ValidationReport::parse(&stderr);
    assert_eq!(report.violations(VALIDATION_ALLOWLIST).len(), 1);
}

#[test]
fn allowlist_matches_the_exact_id_only() {
    let report = ValidationReport::parse(&format!("{ACTIVE_HEADER}{WARNING_FINDING}"));
    assert_eq!(report.unlisted(TEST_ALLOWLIST).count(), 0);
    assert_eq!(report.violations(TEST_ALLOWLIST), Vec::<String>::new());

    let near_miss = [AllowedValidationId {
        id: "BestPractices-vkCreateRenderPass",
        reason: "a prefix must not match",
    }];
    assert_eq!(report.unlisted(&near_miss).count(), 1);
}

#[test]
fn error_from_another_subsystem_fails_the_run() {
    let stderr = format!(
        "{ACTIVE_HEADER}2026-11-01T22:40:00.000000Z ERROR bevy_render::render_resource::pipeline_cache: \
         failed to process shader\n"
    );
    let report = ValidationReport::parse(&stderr);
    assert_eq!(report.findings, Vec::new());
    assert_eq!(report.violations(VALIDATION_ALLOWLIST).len(), 1);
}

#[test]
fn warning_from_another_subsystem_is_not_a_validation_finding() {
    let stderr = format!(
        "{ACTIVE_HEADER}2026-11-01T22:32:19.6Z  WARN bevy_render::renderer: software adapter\n"
    );
    assert_eq!(
        ValidationReport::parse(&stderr).violations(VALIDATION_ALLOWLIST),
        Vec::<String>::new()
    );
}

#[test]
fn allowlist_entries_carry_a_reason() {
    for entry in VALIDATION_ALLOWLIST {
        assert_ne!(entry.id, "", "allowlist IDs must be exact");
        assert_ne!(
            entry.reason.trim(),
            "",
            "{} needs a documented reason",
            entry.id
        );
    }
}

/// The notice is tolerated by its exact text, so losing a different extension still fails.
#[test]
fn only_the_listed_missing_extension_is_tolerated() {
    let missing = |extension: &str| {
        ValidationReport::parse(&format!(
            "{ACTIVE_HEADER}2026-11-02T22:54:28.319598Z  WARN wgpu_hal::vulkan::instance: \
             Unable to find extension: {extension}\n"
        ))
        .violations(VALIDATION_ALLOWLIST)
    };
    assert_eq!(missing("VK_EXT_swapchain_colorspace"), Vec::<String>::new());
    let violations = missing("VK_EXT_debug_utils");
    assert_eq!(violations.len(), 1);
    assert!(violations[0].contains("VK_EXT_debug_utils"));
}

/// Tolerating the notice must not hide a real error reported in the same run.
#[test]
fn listed_notice_does_not_hide_a_real_validation_error() {
    let stderr = format!(
        "{ACTIVE_HEADER}2026-11-02T22:54:28.319598Z  WARN wgpu_hal::vulkan::instance: \
         Unable to find extension: VK_EXT_swapchain_colorspace\n\
         2026-11-02T22:54:29.000000Z ERROR wgpu_hal::vulkan::instance: \
         VALIDATION [VUID-vkCmdDraw-None-08600 (0x4768cf39)]\n\tvkCmdDraw(): descriptor not bound\n"
    );
    let violations = ValidationReport::parse(&stderr).violations(VALIDATION_ALLOWLIST);
    assert_eq!(violations.len(), 1);
    assert!(violations[0].contains("VUID-vkCmdDraw-None-08600"));
}

/// Ubuntu 24.04's `xvfb-run` runs the command as `"$@" 2>&1`, so all logs arrive on stdout.
#[test]
fn log_delivered_on_stdout_is_validated_like_stderr() {
    let log = format!("{ACTIVE_HEADER}{WARNING_FINDING}");
    let from_stderr = ValidationReport::parse(&gpu_run::merge_streams(b"", log.as_bytes()));
    let from_stdout = ValidationReport::parse(&gpu_run::merge_streams(log.as_bytes(), b""));
    assert!(from_stdout.layer_active);
    assert_eq!(from_stdout.findings.len(), 1);
    assert_eq!(from_stdout, from_stderr);
}

#[test]
fn log_split_across_both_streams_keeps_every_record() {
    let log = gpu_run::merge_streams(
        WARNING_FINDING.as_bytes(),
        ACTIVE_HEADER.trim_end().as_bytes(),
    );
    let report = ValidationReport::parse(&log);
    assert!(report.layer_active);
    assert_eq!(report.findings.len(), 1);
}

#[test]
fn mesa_release_is_read_from_the_vulkaninfo_summary() {
    let summary = "\tdeviceName         = llvmpipe (LLVM 15.0.6, 256 bits)\n\
                   \tdriverInfo         = Mesa 22.3.6 (LLVM 15.0.6)\n";
    assert_eq!(gpu_run::mesa_release(summary), Some((22, 3)));
    assert_eq!(
        gpu_run::mesa_release("driverInfo = Mesa 25.2.8-0ubuntu0.24.04.4 (LLVM 20.1.2)"),
        Some((25, 2))
    );
    assert_eq!(gpu_run::mesa_release("driverInfo = 535.183.01"), None);
    assert_eq!(gpu_run::mesa_release("no driver line"), None);
}

/// The production sampler must stay in use on every driver that can run it.
#[test]
fn only_mesa_before_the_sampler_rewrite_lowers_anisotropy() {
    let stalls = |version: &str| {
        gpu_run::driver_stalls_on_anisotropic_hex_tiling(&format!(
            "driverInfo = Mesa {version} (LLVM 15.0.6)"
        ))
    };
    assert!(stalls("22.3.6"));
    assert!(stalls("25.0.7"));
    assert!(!stalls("25.1.0"));
    assert!(!stalls("25.2.8"));
    assert!(!stalls("26.0.1"));
    assert!(!gpu_run::driver_stalls_on_anisotropic_hex_tiling(
        "driverInfo = 535.183.01"
    ));
}

#[test]
fn best_practices_ids_are_recognised_in_both_layer_naming_forms() {
    assert!(gpu_run::is_best_practices_id(
        "BestPractices-vkCreateRenderPass-image-requires-memory"
    ));
    assert!(gpu_run::is_best_practices_id(
        "UNASSIGNED-BestPractices-vkCreateRenderPass-image-requires-memory"
    ));
    for other in [
        "UNASSIGNED-khronos-validation-createinstance-status-message",
        "VUID-vkCmdDraw-None-08600",
        "Unable to find extension: VK_EXT_swapchain_colorspace",
        "NotBestPractices-vkCreateRenderPass",
        "UNASSIGNED-UNASSIGNED-BestPractices-vkCreateRenderPass",
    ] {
        assert!(!gpu_run::is_best_practices_id(other), "{other}");
    }
}

/// Positive control: the gate must fail on findings the real layer emits in a real run.
///
/// Best-practices checks are off in normal runs and are known to report on Bevy's render passes,
/// so a run with them on has to produce findings. If this test fails, the clean results from every
/// other GPU test are unproven.
#[test]
fn real_layer_findings_reach_the_gate() {
    if gpu_run::gpu_tests_opted_out() {
        return;
    }
    let mut command = gpu_run::virtual_gpu_command(Path::new(env!("CARGO_BIN_EXE_client")));
    command.args(["--lab", "--max-frames", "30"]);
    command.env(
        "VK_LAYER_ENABLES",
        "VK_VALIDATION_FEATURE_ENABLE_BEST_PRACTICES_EXT",
    );
    let (_, report) = command.run_validated("control run, client --lab with best practices");
    assert!(report.layer_active, "control run must load the layer");
    assert!(
        report
            .unlisted(VALIDATION_ALLOWLIST)
            .any(|finding| gpu_run::is_best_practices_id(&finding.id)),
        "best-practices findings did not reach the gate: {:?}",
        report.findings
    );
}

#[test]
fn live_battle_passes_vulkan_validation() {
    if gpu_run::gpu_tests_opted_out() {
        return;
    }
    let mut command = gpu_run::virtual_gpu_command(Path::new(env!("CARGO_BIN_EXE_client")));
    command.args(["--battle", "--max-frames", "60"]);
    command.assert_passes_validation("client --battle --max-frames 60");
}

/// The command line a player uses: `client --skirmish`, with the HUD and fog of the `Player`
/// profile, through the real binary and Vulkan validation.
#[test]
fn skirmish_passes_vulkan_validation() {
    if gpu_run::gpu_tests_opted_out() {
        return;
    }
    let mut command = gpu_run::virtual_gpu_command(Path::new(env!("CARGO_BIN_EXE_client")));
    command.args(["--skirmish", "--max-frames", "60"]);
    command.allow_for_hex_tiling_driver_defect();
    command.assert_passes_validation("client --skirmish --max-frames 60");
}

/// `--screenshot-out` saves what the player sees. The setup screen is interface alone, drawn by
/// `bevy_egui` into the window's own texture, so a picture of the cameras only is black.
#[test]
fn a_screenshot_of_the_setup_screen_shows_the_screen() -> Result<(), Box<dyn std::error::Error>> {
    if gpu_run::gpu_tests_opted_out() {
        return Ok(());
    }
    let directory = tempfile::tempdir()?;
    let picture = directory.path().join("setup.png");
    let mut command = gpu_run::virtual_gpu_command(Path::new(env!("CARGO_BIN_EXE_client")));
    command.args(["--play", "--max-frames", "30", "--screenshot-out"]);
    command.arg(&picture);
    command.assert_passes_validation("client --play --screenshot-out");

    // The screen's words are light on a dark panel.
    let pixels = image::open(&picture)?.to_rgb8();
    let lettered = pixels
        .pixels()
        .filter(|pixel| pixel.0.iter().all(|&channel| channel > 120))
        .count();
    assert!(lettered > 1_000, "{lettered} light pixels");
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// Driver selection, the GPU lock and adapter evidence (plan 2026-11-03-gpu-test-harness)
// ---------------------------------------------------------------------------------------------

/// A host with the given prerequisites, with the paths this server uses.
fn host(radv_manifest: bool, render_node: RenderNode, lock_tool: bool, lavapipe: bool) -> HostGpu {
    HostGpu {
        radv_manifest: radv_manifest
            .then(|| PathBuf::from("/usr/share/vulkan/icd.d/radeon_icd.json")),
        render_node,
        lock_tool: lock_tool.then(|| PathBuf::from("/usr/local/bin/with-gpu-lock")),
        lavapipe_manifest: lavapipe.then(|| PathBuf::from("/usr/share/vulkan/icd.d/lvp_icd.json")),
    }
}

/// The render node of this server, usable.
fn usable_node() -> RenderNode {
    RenderNode::Usable(PathBuf::from("/dev/dri/renderD128"))
}

/// R1a (Q0250): under `auto` each use takes its preferred driver where the host has both, and
/// the other one where it has only that; a physical child on `lavapipe` measures nothing.
#[test]
fn auto_driver_selection_per_use() {
    use GpuUse::{Correctness, Physical};
    let full = host(true, usable_node(), true, true);
    let correctness =
        gpu_run::select_driver(DriverRequest::Auto, Correctness, &full).expect("a driver");
    assert_eq!(correctness.driver, gpu_run::CORRECTNESS_DRIVER);
    assert_eq!(Correctness.preferred_driver(), gpu_run::CORRECTNESS_DRIVER);
    assert_eq!(Physical.preferred_driver(), GpuDriver::Radv);
    let radv_only = host(true, usable_node(), true, false);
    let lavapipe_only = host(false, RenderNode::Missing, false, true);
    for use_ in [Correctness, Physical] {
        let on_radv = gpu_run::select_driver(DriverRequest::Auto, use_, &radv_only).expect("radv");
        assert_eq!(on_radv.driver, GpuDriver::Radv, "{use_:?}");
        assert!(
            on_radv
                .reason
                .starts_with(&format!("auto, {}: ", use_.name())),
            "{on_radv}"
        );
        let on_lavapipe =
            gpu_run::select_driver(DriverRequest::Auto, use_, &lavapipe_only).expect("lavapipe");
        assert_eq!(on_lavapipe.driver, GpuDriver::Lavapipe, "{use_:?}");
    }
    assert!(gpu_run::measures_nothing(Physical, GpuDriver::Lavapipe));
    assert!(!gpu_run::measures_nothing(Physical, GpuDriver::Radv));
    assert!(!gpu_run::measures_nothing(Correctness, GpuDriver::Lavapipe));
}

/// R1 (Q0250): `auto` picks the use's preferred driver where the host has it and the other one
/// otherwise; `radv` needs all three prerequisites, a forced driver never falls back for any use,
/// and every missing prerequisite is named.
#[test]
fn driver_selection_matrix() {
    use GpuUse::{Correctness, Physical};
    let full = host(true, usable_node(), true, true);
    let physical = gpu_run::select_driver(DriverRequest::Auto, Physical, &full).expect("radv host");
    assert_eq!(physical.driver, GpuDriver::Radv);
    assert_eq!(
        physical.manifest,
        PathBuf::from("/usr/share/vulkan/icd.d/radeon_icd.json")
    );
    assert_eq!(
        physical.to_string(),
        "driver radv (auto, physical: radeon_icd.json, /dev/dri/renderD128, with-gpu-lock on PATH)"
    );
    let inaccessible = RenderNode::Inaccessible(PathBuf::from("/dev/dri/renderD128"));
    let lacking_one = [
        (
            host(false, usable_node(), true, true),
            MissingPrerequisite::RadvManifest,
        ),
        (
            host(true, RenderNode::Missing, true, true),
            MissingPrerequisite::RenderNode,
        ),
        (
            host(true, inaccessible, true, true),
            MissingPrerequisite::RenderNodeAccess(PathBuf::from("/dev/dri/renderD128")),
        ),
        (
            host(true, usable_node(), false, true),
            MissingPrerequisite::LockTool,
        ),
    ];
    for (host, missing) in &lacking_one {
        let auto =
            gpu_run::select_driver(DriverRequest::Auto, Physical, host).expect("lavapipe fallback");
        assert_eq!(auto.driver, GpuDriver::Lavapipe, "{host:?}");
        assert!(auto.reason.contains(&missing.to_string()), "{auto}");
        for use_ in [Correctness, Physical] {
            assert_eq!(
                gpu_run::select_driver(DriverRequest::Radv, use_, host),
                Err(DriverSelectionError::RadvUnavailable(vec![missing.clone()])),
                "forced radv must fail, not fall back: {host:?}"
            );
        }
    }

    let bare = host(false, RenderNode::Missing, false, true);
    let Err(error) = gpu_run::select_driver(DriverRequest::Radv, Physical, &bare) else {
        panic!("forced radv on a host without a GPU must fail");
    };
    let message = error.to_string();
    for named in [
        "radv manifest",
        "render node",
        "with-gpu-lock is not on PATH",
    ] {
        assert!(message.contains(named), "{message} must name {named}");
    }
    assert!(message.contains("never falls back"), "{message}");

    let radv_only = host(true, usable_node(), true, false);
    for use_ in [Correctness, Physical] {
        let forced =
            gpu_run::select_driver(DriverRequest::Lavapipe, use_, &full).expect("lavapipe");
        assert_eq!(forced.driver, GpuDriver::Lavapipe);
        assert_eq!(forced.to_string(), "driver lavapipe (forced)");
        let forced = gpu_run::select_driver(DriverRequest::Radv, use_, &full).expect("radv");
        assert_eq!(forced.to_string(), "driver radv (forced)");
        assert_eq!(
            gpu_run::select_driver(DriverRequest::Lavapipe, use_, &radv_only),
            Err(DriverSelectionError::LavapipeMissing)
        );
        assert!(matches!(
            gpu_run::select_driver(
                DriverRequest::Auto,
                use_,
                &host(false, RenderNode::Missing, false, false)
            ),
            Err(DriverSelectionError::NoDriver(missing)) if missing.len() == 3
        ));
    }

    assert_eq!(DriverRequest::parse(None), Ok(DriverRequest::Auto));
    assert_eq!(DriverRequest::parse(Some("auto")), Ok(DriverRequest::Auto));
    assert_eq!(DriverRequest::parse(Some("radv")), Ok(DriverRequest::Radv));
    assert_eq!(
        DriverRequest::parse(Some("lavapipe")),
        Ok(DriverRequest::Lavapipe)
    );
    for invalid in ["", "RADV", "llvmpipe", "nvidia"] {
        let error = DriverRequest::parse(Some(invalid)).expect_err(invalid);
        assert!(
            error.to_string().contains("use radv, lavapipe or auto"),
            "{error}"
        );
    }
}

/// R2: a child run through `GpuCommand` sees its lock held, and the lock is free once `run`
/// returns. The child asks real `flock(1)`, so this is the protocol `with-gpu-lock` speaks.
///
/// The check runs in a single-threaded re-execution of this binary, [`lock_release_child`].
/// In this process, other test threads spawn children concurrently, and a child spawned while the
/// guard is open inherits a duplicate of its descriptor until that child calls `exec`, which
/// closes it (`O_CLOEXEC`). An `flock -n` made in that window finds the lock held, although the
/// harness has already released it. A process with no other spawning thread removes the window,
/// so the assertion stays exact: free at once, not eventually.
#[test]
fn a_child_holds_the_gpu_lock_only_while_it_runs() -> Result<(), Box<dyn std::error::Error>> {
    let output = Command::new(std::env::current_exe()?)
        .args([
            "--ignored",
            "--exact",
            "--nocapture",
            "--test-threads=1",
            "lock_release_child",
        ])
        .output()?;
    let log = gpu_run::captured_log(&output);
    assert!(
        output.status.success(),
        "the single-threaded lock release child failed:\n{}",
        gpu_run::tail(&log)
    );
    assert!(log.contains("1 passed"), "the child test must run:\n{log}");
    Ok(())
}

/// The child of [`a_child_holds_the_gpu_lock_only_while_it_runs`], run alone in its own process.
#[test]
#[ignore = "launched by a_child_holds_the_gpu_lock_only_while_it_runs with one test thread"]
fn lock_release_child() -> Result<(), Box<dyn std::error::Error>> {
    let directory = tempfile::tempdir()?;
    let lock = directory.path().join("gpu.lock");
    let out = directory.path().join("out");
    let mut command = GpuCommand::lock_probe(Path::new("/bin/sh"), &lock, Duration::from_secs(5));
    command
        .args(["-c", r#"flock -n "$LOCK" true; echo $? > "$OUT""#])
        .env("LOCK", &lock)
        .env("OUT", &out);
    let run = command.run("lock probe");
    assert_eq!(
        std::fs::read_to_string(&out)?.trim(),
        "1",
        "flock -n inside the child must find the lock held"
    );
    assert!(run.lock_wait.is_some(), "a locked run reports its wait");
    let after = Command::new("flock")
        .arg("-n")
        .arg(&lock)
        .arg("true")
        .status()?;
    assert!(after.success(), "the lock must be free once run returns");
    Ok(())
}

/// R3: with the lock held elsewhere, `try_run` times out after its wait and never starts the
/// child.
#[test]
fn a_busy_lock_times_out_without_starting_the_child() -> Result<(), Box<dyn std::error::Error>> {
    let directory = tempfile::tempdir()?;
    let lock = directory.path().join("gpu.lock");
    let marker = directory.path().join("started");
    let holder = std::fs::File::create(&lock)?;
    holder.lock()?;
    let mut command = GpuCommand::lock_probe(Path::new("/bin/sh"), &lock, Duration::from_secs(1));
    command
        .args(["-c", r#"touch "$MARKER""#])
        .env("MARKER", &marker);
    let started = Instant::now();
    let result = command.try_run("busy lock probe");
    let elapsed = started.elapsed();
    let Err(GpuLockError::TimedOut { waited, holder, .. }) = result else {
        panic!("a busy lock must time out, got {result:?}");
    };
    assert!(waited >= Duration::from_secs(1), "waited {waited:?}");
    assert!(elapsed < Duration::from_secs(10), "took {elapsed:?}");
    assert!(
        !marker.exists(),
        "the child must not start without the lock"
    );
    if let Some(holder) = holder {
        assert_eq!(holder.pid, std::process::id(), "this process holds it");
    }
    Ok(())
}

/// A pool of `capacity` software slots that lives as long as the test binary, as `GpuCommand`
/// needs.
fn leaked_slots(capacity: usize) -> &'static SoftwareSlots {
    Box::leak(Box::new(SoftwareSlots::new(capacity)))
}

/// B-407: with one slot, two `lavapipe` children of one test process never run at the same time.
/// The second waits for the slot before it spawns, so its wait is recorded outside its run time
/// and the two runs do not overlap.
#[test]
fn software_children_run_one_at_a_time() -> Result<(), Box<dyn std::error::Error>> {
    let directory = tempfile::tempdir()?;
    let slots = leaked_slots(1);
    // Each child stamps its start and its end in nanoseconds, with two seconds in between.
    let script = r#"date +%s%N > "$OUT"; sleep 2; date +%s%N >> "$OUT""#;
    let run_child = |name: &'static str| {
        let out = directory.path().join(name);
        std::thread::spawn(move || {
            let mut command =
                GpuCommand::software_probe(Path::new("/bin/sh"), slots, Duration::from_secs(30));
            command.args(["-c", script]).env("OUT", &out);
            let run = command.run(name);
            (run, out)
        })
    };
    let first = run_child("first software child");
    std::thread::sleep(Duration::from_millis(500));
    let second = run_child("second software child");
    let (first_run, first_out) = first.join().map_err(|_| "the first child panicked")?;
    let (second_run, second_out) = second.join().map_err(|_| "the second child panicked")?;
    let stamps = |path: &Path| -> Result<Vec<u128>, Box<dyn std::error::Error>> {
        Ok(std::fs::read_to_string(path)?
            .lines()
            .map(str::parse)
            .collect::<Result<_, _>>()?)
    };
    let (first_stamps, second_stamps) = (stamps(&first_out)?, stamps(&second_out)?);
    assert!(
        second_stamps[0] >= first_stamps[1],
        "the second child started at {} before the first ended at {}",
        second_stamps[0],
        first_stamps[1]
    );
    assert!(first_run.lock_wait.is_none() && second_run.lock_wait.is_none());
    let first_wait = first_run
        .software_wait
        .ok_or("the first child has no wait")?;
    let second_wait = second_run
        .software_wait
        .ok_or("the second child has no wait")?;
    assert!(
        first_wait < Duration::from_secs(1),
        "first waited {first_wait:?}"
    );
    assert!(
        second_wait >= Duration::from_millis(1200),
        "second waited {second_wait:?}"
    );
    assert!(
        second_run.run_time < Duration::from_secs(4),
        "the wait must stay outside the run time, which was {:?}",
        second_run.run_time
    );
    let line = &second_run.ledger;
    assert!(line.contains("\tsoftware_wait_s=1."), "{line}");
    assert!(line.contains("\tlock_wait_s=-\t"), "{line}");
    assert!(line.contains("\tlock=software-slot\t"), "{line}");
    assert_eq!(
        slots.holders(),
        Vec::<String>::new(),
        "both slots must be free again"
    );
    Ok(())
}

/// B-407: with two slots, two children overlap (an explicit `--test-threads 2` keeps its
/// concurrency, as `cargo gate` targets with `test_threads: Some(4)` rely on), a third waits for
/// the earliest to finish, and waiters are served in order of arrival.
#[test]
fn software_slots_admit_as_many_children_as_their_capacity() {
    let slots = leaked_slots(2);
    let wait = Duration::from_secs(10);
    let (first, _) = slots.acquire("first", wait).expect("a free slot");
    let (second, _) = slots.acquire("second", wait).expect("a second free slot");
    assert_eq!(slots.holders().len(), 2);
    let order = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let queue = |name: &'static str| {
        let order = std::sync::Arc::clone(&order);
        std::thread::spawn(move || {
            let (slot, _) = slots
                .acquire(name, Duration::from_secs(10))
                .expect("a slot in turn");
            order
                .lock()
                .expect("invariant: no holder panics")
                .push(name);
            std::thread::sleep(Duration::from_millis(200));
            drop(slot);
        })
    };
    let third = queue("third");
    std::thread::sleep(Duration::from_millis(300));
    let fourth = queue("fourth");
    std::thread::sleep(Duration::from_millis(300));
    assert!(order
        .lock()
        .expect("invariant: no holder panics")
        .is_empty());
    drop(first);
    third.join().expect("the third child must finish");
    drop(second);
    fourth.join().expect("the fourth child must finish");
    assert_eq!(
        *order.lock().expect("invariant: no holder panics"),
        ["third", "fourth"]
    );
    assert_eq!(slots.holders(), Vec::<String>::new());
}

/// B-407: slots that stay taken time out without starting the child, and the error says what
/// holds them.
#[test]
fn busy_software_slots_name_their_holders() -> Result<(), Box<dyn std::error::Error>> {
    let directory = tempfile::tempdir()?;
    let marker = directory.path().join("started");
    let slots = leaked_slots(1);
    let (held, _) = slots.acquire("creep_gpu_tests probe", Duration::from_secs(1))?;
    let mut command =
        GpuCommand::software_probe(Path::new("/bin/sh"), slots, Duration::from_secs(1));
    command
        .args(["-c", r#"touch "$MARKER""#])
        .env("MARKER", &marker);
    let started = Instant::now();
    let result = command.try_run("busy software slot probe");
    assert!(started.elapsed() < Duration::from_secs(10));
    let Err(error @ GpuLockError::SoftwareBusy { .. }) = result else {
        panic!("busy software slots must time out, got {result:?}");
    };
    let message = error.to_string();
    assert!(
        message.contains("at most 1 lavapipe child(ren) at a time"),
        "{message}"
    );
    assert!(
        message.contains(&format!(
            "held by creep_gpu_tests probe (pid {})",
            std::process::id()
        )),
        "{message}"
    );
    assert!(message.contains(LOCK_WAIT_VAR), "{message}");
    assert!(!marker.exists(), "the child must not start without a slot");
    drop(held);
    // The timed-out waiter left the queue: the next taker gets the slot at once.
    let (_free, waited) = slots.acquire("next", Duration::from_secs(1))?;
    assert!(waited < Duration::from_secs(1), "{waited:?}");
    Ok(())
}

/// B-407: the capacity is libtest's thread count when it was set explicitly (argument over
/// variable), and 1 otherwise, never the default of one thread per core.
#[test]
fn software_capacity_follows_an_explicit_test_thread_count() {
    let args = |words: &[&str]| {
        words
            .iter()
            .map(|word| (*word).to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(gpu_run::capacity_from(args(&["bin"]), None), 1);
    assert_eq!(
        gpu_run::capacity_from(args(&["bin", "--nocapture"]), None),
        1
    );
    assert_eq!(
        gpu_run::capacity_from(args(&["bin", "--test-threads=4"]), None),
        4
    );
    assert_eq!(
        gpu_run::capacity_from(args(&["bin", "--test-threads", "3"]), None),
        3
    );
    assert_eq!(gpu_run::capacity_from(args(&["bin"]), Some("2")), 2);
    assert_eq!(
        gpu_run::capacity_from(args(&["bin", "--test-threads=1"]), Some("8")),
        1
    );
    assert_eq!(
        gpu_run::capacity_from(args(&["bin", "--test-threads=0"]), None),
        1
    );
    assert_eq!(
        gpu_run::capacity_from(args(&["bin", "--test-threads=many"]), None),
        1
    );
    assert_eq!(gpu_run::capacity_from(args(&["bin"]), Some("")), 1);
}

/// B-407: a `lavapipe` renderer takes a software slot, never the shared GPU lock, and a `radv`
/// renderer keeps the shared one.
#[test]
fn lavapipe_takes_a_software_slot_and_radv_the_shared_lock() {
    let child = Path::new("/fixture/child");
    let lavapipe = GpuCommand::inspect(child, &ChildDisplay::None, GpuDriver::Lavapipe);
    let radv = GpuCommand::inspect(child, &ChildDisplay::None, GpuDriver::Radv);
    assert_eq!(lavapipe.lock_name(), "software-slot");
    assert_eq!(radv.lock_name(), "shared");
}

/// Variable naming the private lock file of [`ancestor_lock_child`].
const ANCESTOR_LOCK_VAR: &str = "SPACE_SCUFFLE_ANCESTOR_LOCK";

/// Variable naming a word the holder's command line must contain in [`ancestor_lock_child`].
const ANCESTOR_HOLDER_VAR: &str = "SPACE_SCUFFLE_ANCESTOR_HOLDER";

/// R4: a lock held by an ancestor fails at once instead of waiting out the wait limit. The test
/// re-executes itself under real `flock(1)`, the way `with-gpu-lock cargo test` would run.
#[test]
fn an_ancestor_holding_the_lock_fails_fast() -> Result<(), Box<dyn std::error::Error>> {
    let directory = tempfile::tempdir()?;
    let lock = directory.path().join("gpu.lock");
    let output = Command::new("flock")
        .arg(&lock)
        .arg(std::env::current_exe()?)
        .args(["--ignored", "--exact", "--nocapture", "ancestor_lock_child"])
        .env(ANCESTOR_LOCK_VAR, &lock)
        .env(ANCESTOR_HOLDER_VAR, "flock")
        .output()?;
    let log = gpu_run::captured_log(&output);
    assert!(
        output.status.success(),
        "the child under flock must see HeldByAncestor at once:\n{}",
        gpu_run::tail(&log)
    );
    assert!(log.contains("1 passed"), "the child test must run:\n{log}");
    Ok(())
}

/// B-136 diagnosis: `with-gpu-lock` locks through `exec 200>file; flock 200`, so `/proc/locks`
/// names the `flock(1)` helper, which exits at once, and the lock lives on in the shell's
/// descriptor. A lock held that way by an ancestor still fails at once. The test re-executes
/// itself under a shell that locks exactly as the host script does.
#[test]
fn an_ancestor_holding_the_lock_through_a_descriptor_fails_fast(
) -> Result<(), Box<dyn std::error::Error>> {
    let directory = tempfile::tempdir()?;
    let lock = directory.path().join("gpu.lock");
    let output = Command::new("bash")
        .args([
            "-c",
            r#"exec 200>"$1"; flock 200; shift; "$@" 200>&-"#,
            "with-gpu-lock-alike",
        ])
        .arg(&lock)
        .arg(std::env::current_exe()?)
        .args(["--ignored", "--exact", "--nocapture", "ancestor_lock_child"])
        .env(ANCESTOR_LOCK_VAR, &lock)
        .env(ANCESTOR_HOLDER_VAR, "with-gpu-lock-alike")
        .output()?;
    let log = gpu_run::captured_log(&output);
    assert!(
        output.status.success(),
        "the child under a descriptor-holding shell must see HeldByAncestor at once:\n{}",
        gpu_run::tail(&log)
    );
    assert!(log.contains("1 passed"), "the child test must run:\n{log}");
    Ok(())
}

/// The child of [`an_ancestor_holding_the_lock_fails_fast`] and
/// [`an_ancestor_holding_the_lock_through_a_descriptor_fails_fast`], run under a lock holder.
#[test]
#[ignore = "launched by the ancestor lock tests under a lock holder"]
fn ancestor_lock_child() {
    let lock = std::env::var_os(ANCESTOR_LOCK_VAR).expect("the parent names the lock");
    let word = std::env::var(ANCESTOR_HOLDER_VAR).expect("the parent names the holder");
    let started = Instant::now();
    let result = GpuLock::acquire(Path::new(&lock), Duration::from_secs(60));
    let elapsed = started.elapsed();
    let Err(GpuLockError::HeldByAncestor { holder, .. }) = &result else {
        panic!("expected HeldByAncestor after {elapsed:?}, got {result:?}");
    };
    assert!(elapsed < Duration::from_secs(2), "took {elapsed:?}");
    assert!(holder.running, "{holder}");
    assert!(holder.command_line.contains(&word), "{holder}");
    let message = result.expect_err("checked above").to_string();
    assert!(message.contains("without with-gpu-lock"), "{message}");
}

/// The `/proc/locks` and `/proc/<pid>/stat` parsers behind the ancestor check, on fixture text.
#[test]
fn proc_locks_and_stat_lines_are_parsed() {
    let locks = "1: FLOCK  ADVISORY  WRITE 2533986 08:10:87952619 0 EOF\n\
                 1: -> FLOCK  ADVISORY  WRITE 2600000 08:10:87952619 0 EOF\n\
                 2: POSIX  ADVISORY  WRITE 2415563 00:1a:42 0 EOF\n\
                 3: FLOCK  ADVISORY  WRITE 2415564 00:1a:42 0 EOF\n";
    assert_eq!(
        gpu_run::flock_holder_pid(locks, 8, 16, 87_952_619),
        Some(2_533_986)
    );
    assert_eq!(gpu_run::flock_holder_pid(locks, 0, 26, 42), Some(2_415_564));
    assert_eq!(gpu_run::flock_holder_pid(locks, 8, 16, 1), None);
    assert_eq!(gpu_run::flock_holder_pid("garbage\n\n", 8, 16, 1), None);

    assert_eq!(
        gpu_run::stat_parent_pid("4242 (cargo) S 4100 4242 4100 0 -1"),
        Some(4100)
    );
    assert_eq!(
        gpu_run::stat_parent_pid("77 (odd) name (x)) R 12 77 12 0"),
        Some(12)
    );
    assert_eq!(gpu_run::stat_parent_pid("77 no parentheses"), None);

    let parents = |pid| match pid {
        30 => Some(20),
        20 => Some(10),
        10 => Some(1),
        1 => Some(0),
        _ => None,
    };
    assert_eq!(gpu_run::ancestor_chain(30, parents), [30, 20, 10, 1]);
    assert_eq!(gpu_run::ancestor_chain(5, Some).len(), 4_096);

    // 8:16 as glibc's makedev encodes it, and a major and minor beyond the old 8-bit fields.
    assert_eq!(gpu_run::split_device(0x0810), (8, 16));
    let wide = (0x1000_u64 << 32) | (0x234 << 8) | (0x0005_6700 << 12) | 0x89;
    assert_eq!(gpu_run::split_device(wide), (0x1234, 0x0005_6789));
}

/// Variable naming the ledger of [`lock_timeout_ledger_child`].
const TIMEOUT_LEDGER_VAR: &str = "SPACE_SCUFFLE_GPU_RUN_LEDGER";

/// B-136: a child whose wait for the lock expires is recorded in the ledger before the run
/// fails, with its wait and `exit=lock-timeout`, so the gate's table shows the starved child.
/// The ledger variable is set for a re-executed child only, never in this process.
#[test]
fn a_lock_timeout_is_recorded_in_the_ledger() -> Result<(), Box<dyn std::error::Error>> {
    let directory = tempfile::tempdir()?;
    let ledger = directory.path().join("gpu-ledger.tsv");
    let output = Command::new(std::env::current_exe()?)
        .args([
            "--ignored",
            "--exact",
            "--nocapture",
            "lock_timeout_ledger_child",
        ])
        .env(TIMEOUT_LEDGER_VAR, &ledger)
        .env(ANCESTOR_LOCK_VAR, directory.path().join("gpu.lock"))
        .output()?;
    let log = gpu_run::captured_log(&output);
    assert!(
        output.status.success(),
        "the timeout child failed:\n{}",
        gpu_run::tail(&log)
    );
    let text = std::fs::read_to_string(&ledger)?;
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 1, "{text}");
    let line = lines[0];
    assert!(line.starts_with("label=starved probe\t"), "{line}");
    assert!(line.contains("\tlock=private lock\t"), "{line}");
    assert!(line.contains("\trun_s=0.00\t"), "{line}");
    assert!(
        line.contains(&format!("\texit={}\t", gpu_run::LOCK_TIMEOUT_EXIT)),
        "{line}"
    );
    let wait: f64 = line
        .split('\t')
        .find_map(|field| field.strip_prefix("lock_wait_s="))
        .and_then(|value| value.parse().ok())
        .expect("the line records the wait");
    assert!(wait >= 1.0, "{line}");
    Ok(())
}

/// The child of [`a_lock_timeout_is_recorded_in_the_ledger`]: holds the lock itself, then runs a
/// probe that must time out.
#[test]
#[ignore = "launched by a_lock_timeout_is_recorded_in_the_ledger with the ledger variable set"]
fn lock_timeout_ledger_child() -> Result<(), Box<dyn std::error::Error>> {
    let lock = PathBuf::from(std::env::var_os(ANCESTOR_LOCK_VAR).expect("the parent names it"));
    let holder = std::fs::File::create(&lock)?;
    holder.lock()?;
    let command = GpuCommand::lock_probe(Path::new("/bin/true"), &lock, Duration::from_secs(1));
    let result = command.try_run("starved probe");
    assert!(
        matches!(result, Err(GpuLockError::TimedOut { .. })),
        "{result:?}"
    );
    Ok(())
}

/// The fair queue's tickets: names round-trip, other names are not tickets, and the start time
/// is read from `/proc/<pid>/stat` text.
#[test]
fn queue_tickets_are_named_and_parsed() {
    let ticket = Ticket {
        arrival_ns: 1_795_000_000_123_456_789,
        pid: 4242,
        start_ticks: 987_654,
        deadline_s: 1_795_000_300,
    };
    let name = ticket.file_name();
    assert_eq!(name, "01795000000123456789.4242.987654.1795000300");
    assert_eq!(Ticket::parse(&name), Some(ticket));
    for other in ["", "README", "1.2.3", "1.2.3.4.5", "1.x.3.4", "-1.2.3.4"] {
        assert_eq!(Ticket::parse(other), None, "{other:?}");
    }
    let stat = "4242 (odd) name (x)) S 1 4242 4242 0 -1 4194560 100 0 0 0 5 3 0 0 20 0 1 0 \
                987654 1000000 200";
    assert_eq!(gpu_run::stat_start_ticks(stat), Some(987_654));
    assert_eq!(gpu_run::stat_start_ticks("4242 (short) S 1 2"), None);
    let own = std::fs::read_to_string("/proc/self/stat")
        .ok()
        .and_then(|text| gpu_run::stat_start_ticks(&text));
    if cfg!(target_os = "linux") {
        assert!(own.is_some(), "this process's start time is readable");
    }
}

/// The head is the earliest live ticket: a dead PID, a reused PID (another start time) and an
/// expired deadline do not count, and names that are not tickets are ignored.
#[test]
fn the_queue_head_is_the_earliest_live_ticket() {
    let ticket = |arrival_ns, pid, start_ticks, deadline_s| Ticket {
        arrival_ns,
        pid,
        start_ticks,
        deadline_s,
    };
    let running = |pid| match pid {
        10 => Some(100),
        20 => Some(200),
        30 => Some(300),
        _ => None,
    };
    let dead = ticket(1, 99, 900, 1_000);
    let reused = ticket(2, 10, 101, 1_000);
    let expired = ticket(3, 20, 200, 500);
    let second = ticket(5, 30, 300, 1_000);
    let first = ticket(4, 20, 200, 1_000);
    let names: Vec<String> = [dead, reused, expired, second, first]
        .iter()
        .map(Ticket::file_name)
        .chain(["README".to_owned()])
        .collect();
    assert_eq!(gpu_run::queue_head(&names, 500, running), Some(first));
    assert_eq!(gpu_run::queue_head(&names, 999, running), Some(first));
    assert_eq!(
        gpu_run::queue_head(&names, 1_000, running),
        None,
        "past every deadline, nobody waits"
    );
    assert!(!expired.is_live(500, running));
    assert!(!reused.is_live(0, running));
    assert!(!dead.is_live(0, running));
    // Equal arrivals go by the rest of the name, byte-wise, as `with-gpu-lock`'s sorted glob
    // orders them: PID 10 ("10...") before PID 9 ("9...").
    let running_tie = |pid| match pid {
        9 => Some(90),
        10 => Some(100),
        _ => None,
    };
    let tie_nine = ticket(7, 9, 90, 1_000);
    let tie_ten = ticket(7, 10, 100, 1_000);
    let tied = [tie_nine.file_name(), tie_ten.file_name()];
    assert_eq!(gpu_run::queue_head(tied, 0, running_tie), Some(tie_ten));
    let mut sorted = vec![
        tie_nine.file_name(),
        second.file_name(),
        tie_ten.file_name(),
    ];
    sorted.sort();
    let mut tickets = [tie_nine, second, tie_ten];
    tickets.sort();
    assert_eq!(
        sorted,
        tickets.iter().map(Ticket::file_name).collect::<Vec<_>>(),
        "a byte-wise sort of the names is the queue order"
    );
}

/// The open holds of a `with-gpu-lock` log: an `ACQUIRE` without a later `RELEASE` or `TIMEOUT`
/// of its PID, in log order.
#[test]
fn open_tool_holds_are_read_from_the_lock_log() {
    let log = "2026-11-18T06:51:21Z ACQUIRE user=a pid=1 cmd=one\n\
               2026-11-18T06:54:36Z RELEASE user=a pid=1 rc=0 dur_ms=195263 cmd=one\n\
               2026-11-18T06:54:36Z ACQUIRE user=a pid=2 cmd=two\n\
               2026-11-18T06:55:00Z TIMEOUT user=b pid=3 timeout=600s cmd=three\n\
               garbage\n\
               2026-11-18T06:55:10Z ACQUIRE user=b pid=4 cmd=four with pid=9 in it\n";
    let open = gpu_run::open_tool_holds(log);
    assert_eq!(open.len(), 2, "{open:?}");
    assert!(open[0].contains("pid=2 cmd=two"), "{open:?}");
    assert!(open[1].contains("pid=4 cmd=four"), "{open:?}");
    assert_eq!(gpu_run::open_tool_holds(""), Vec::<String>::new());
}

/// B-413: a line of the lock log has `with-gpu-lock`'s format for each event, one line each, and
/// the existing reader of the log ([`gpu_run::open_tool_holds`]) pairs them by PID.
#[test]
fn lock_log_lines_follow_the_format_of_the_lock_tool() {
    // 2026-12-20T01:22:46Z, a line of the shared log.
    let time = SystemTime::UNIX_EPOCH + Duration::from_secs(1_797_729_766);
    assert_eq!(gpu_run::utc_timestamp(time), "2026-12-20T01:22:46Z");
    assert_eq!(
        gpu_run::utc_timestamp(SystemTime::UNIX_EPOCH),
        "1970-01-01T00:00:00Z"
    );
    // A leap day, and the last second of a year.
    let leap = SystemTime::UNIX_EPOCH + Duration::from_secs(1_709_164_799);
    assert_eq!(gpu_run::utc_timestamp(leap), "2024-02-28T23:59:59Z");
    let leap_day = leap + Duration::from_secs(1);
    assert_eq!(gpu_run::utc_timestamp(leap_day), "2024-02-29T00:00:00Z");
    let year_end = SystemTime::UNIX_EPOCH + Duration::from_secs(1_767_225_599);
    assert_eq!(gpu_run::utc_timestamp(year_end), "2025-12-31T23:59:59Z");

    let acquire = LockEvent::Acquire {
        wait: Duration::from_millis(46_150),
    };
    assert_eq!(
        gpu_run::lock_log_line(time, acquire, "spacescuffle", 3_482_888, "bin --help"),
        "2026-12-20T01:22:46Z ACQUIRE user=spacescuffle pid=3482888 wait_ms=46150 cmd=bin --help\n"
    );
    let release = LockEvent::Release {
        rc: 101,
        held: Duration::from_millis(582),
    };
    assert_eq!(
        gpu_run::lock_log_line(time, release, "spacescuffle", 3_482_888, "bin --help"),
        "2026-12-20T01:22:46Z RELEASE user=spacescuffle pid=3482888 rc=101 dur_ms=582 cmd=bin --help\n"
    );
    let timeout = LockEvent::Timeout {
        timeout: Duration::from_secs(290),
    };
    assert_eq!(
        gpu_run::lock_log_line(time, timeout, "quorra", 7, "bin"),
        "2026-12-20T01:22:46Z TIMEOUT user=quorra pid=7 timeout=290s cmd=bin\n"
    );
    // A newline or tab in the command cannot split the line.
    let line = gpu_run::lock_log_line(time, acquire, "u", 1, "a\nb\tc\r");
    assert_eq!(line.matches('\n').count(), 1, "{line:?}");
    assert!(line.ends_with("cmd=a b c \n"), "{line:?}");

    let log = [
        gpu_run::lock_log_line(time, acquire, "u", 1, "one"),
        gpu_run::lock_log_line(time, release, "u", 1, "one"),
        gpu_run::lock_log_line(time, acquire, "u", 2, "two"),
        gpu_run::lock_log_line(time, acquire, "u", 3, "three"),
        gpu_run::lock_log_line(time, timeout, "u", 3, "three"),
    ]
    .concat();
    let open = gpu_run::open_tool_holds(&log);
    assert_eq!(open.len(), 1, "{open:?}");
    assert!(
        open[0].contains("pid=2 ") && open[0].ends_with("cmd=two"),
        "{open:?}"
    );
}

/// The lock directory of a lock-log self-test, inside `directory`, and its probe: `program` run
/// as a child that takes that directory's lock and logs it.
fn logged_probe(
    directory: &Path,
    program: &str,
    wait: Duration,
) -> Result<(GpuLockPaths, GpuCommand), Box<dyn std::error::Error>> {
    let paths = GpuLockPaths::resolve(false, Some(directory))?;
    let probe = GpuCommand::lock_log_probe(Path::new(program), &paths, wait);
    Ok((paths, probe))
}

/// The fields of a lock log line that [`gpu_run::open_tool_holds`] and the owner read: its event
/// word, and the value of `key=` if present.
fn log_event_and_field<'a>(line: &'a str, key: &str) -> (&'a str, Option<&'a str>) {
    let mut words = line.split_whitespace();
    let event = words.nth(1).unwrap_or_default();
    let field = line
        .split_whitespace()
        .find_map(|word| word.strip_prefix(key));
    (event, field)
}

/// B-413: a child run through the lock of a directory is logged there, an `ACQUIRE` before the
/// child starts and a `RELEASE` once it is gone, with this process's PID, the run's label and the
/// child's command line in `cmd=`, as `with-gpu-lock` logs its own holds.
#[test]
fn a_locked_child_is_logged_with_acquire_and_release() -> Result<(), Box<dyn std::error::Error>> {
    let directory = tempfile::tempdir()?;
    let (paths, mut command) = logged_probe(directory.path(), "/bin/sh", Duration::from_secs(5))?;
    let seen = directory.path().join("seen-by-the-child");
    command
        .args(["-c", r#"cat "$LOG" > "$SEEN"; sleep 1"#])
        .env("LOG", &paths.log)
        .env("SEEN", &seen);
    command.run("logged probe");

    let during = std::fs::read_to_string(&seen)?;
    let lines: Vec<&str> = during.lines().collect();
    assert_eq!(lines.len(), 1, "the child sees only the ACQUIRE: {during}");
    let (event, pid) = log_event_and_field(lines[0], "pid=");
    assert_eq!(event, "ACQUIRE", "{during}");
    assert_eq!(pid, Some(std::process::id().to_string().as_str()));
    assert_eq!(
        gpu_run::open_tool_holds(&during).len(),
        1,
        "while the child runs its hold is open"
    );

    let after = std::fs::read_to_string(&paths.log)?;
    let lines: Vec<&str> = after.lines().collect();
    assert_eq!(lines.len(), 2, "{after}");
    let (first, wait) = log_event_and_field(lines[0], "wait_ms=");
    assert_eq!(first, "ACQUIRE");
    assert!(
        wait.is_some_and(|wait| wait.parse::<u64>().is_ok()),
        "{after}"
    );
    let (second, code) = log_event_and_field(lines[1], "rc=");
    assert_eq!(second, "RELEASE");
    assert_eq!(code, Some("0"), "{after}");
    let (_, held) = log_event_and_field(lines[1], "dur_ms=");
    let held: u64 = held.expect("a RELEASE records how long it held").parse()?;
    assert!(
        held >= 1_000,
        "the child slept 1 s, held {held} ms: {after}"
    );
    for line in &lines {
        assert!(
            line.contains(" user=")
                && line.contains(" cmd=[gpu_validation_tests: logged probe] ")
                && line.contains(" /bin/sh -c "),
            "the line names the test and the child's command line: {line}"
        );
    }
    assert!(
        gpu_run::open_tool_holds(&after).is_empty(),
        "the hold is closed once the child is gone: {after}"
    );
    Ok(())
}

/// B-413: an expired wait is logged as a `TIMEOUT` of this PID and starts no child; a parent
/// killed while its child runs leaves an `ACQUIRE` with no `RELEASE`, which the reader of the log
/// shows as an open hold of the parent's PID.
#[test]
fn an_expired_wait_is_logged_as_a_timeout() -> Result<(), Box<dyn std::error::Error>> {
    let directory = tempfile::tempdir()?;
    let (paths, command) = logged_probe(directory.path(), "/bin/true", Duration::from_secs(1))?;
    paths.ensure_dir()?;
    let holder = std::fs::File::create(&paths.lock)?;
    holder.lock()?;
    let result = command.try_run("starved logged probe");
    assert!(
        matches!(result, Err(GpuLockError::TimedOut { .. })),
        "{result:?}"
    );
    let log = std::fs::read_to_string(&paths.log)?;
    let lines: Vec<&str> = log.lines().collect();
    assert_eq!(lines.len(), 1, "{log}");
    let (event, timeout) = log_event_and_field(lines[0], "timeout=");
    assert_eq!(event, "TIMEOUT", "{log}");
    assert_eq!(timeout, Some("1s"), "{log}");
    assert!(lines[0].contains("starved logged probe]"), "{log}");
    assert!(gpu_run::open_tool_holds(&log).is_empty(), "{log}");

    // A parent killed mid-run: its ACQUIRE is the last line, open.
    let acquire = LockLogger::new(&paths.log, "killed parent", &Command::new("/bin/true"));
    acquire.record(LockEvent::Acquire {
        wait: Duration::ZERO,
    });
    let open = gpu_run::open_tool_holds(&std::fs::read_to_string(&paths.log)?);
    assert_eq!(open.len(), 1, "{open:?}");
    assert!(
        open[0].contains(&format!("pid={} ", std::process::id()))
            && open[0].contains("killed parent]"),
        "{open:?}"
    );
    Ok(())
}

/// B-413: a log that cannot be written is said on stderr and does not fail the run, because the
/// lock, not the log, keeps the other users out. The log of the child here is a directory.
#[test]
fn a_log_write_failure_is_reported_and_does_not_fail_the_run(
) -> Result<(), Box<dyn std::error::Error>> {
    let directory = tempfile::tempdir()?;
    let output = Command::new(std::env::current_exe()?)
        .args([
            "--ignored",
            "--exact",
            "--nocapture",
            "unwritable_log_child",
        ])
        .env(ANCESTOR_LOCK_VAR, directory.path())
        .output()?;
    let log = gpu_run::captured_log(&output);
    assert!(
        output.status.success(),
        "the run must pass without its log:\n{}",
        gpu_run::tail(&log)
    );
    assert!(log.contains("1 passed"), "the child test must run:\n{log}");
    assert!(
        log.contains("cannot append to the GPU lock log")
            && log.contains("missing line:")
            && log.contains(" ACQUIRE "),
        "the failure is said on stderr:\n{log}"
    );
    Ok(())
}

/// The child of [`a_log_write_failure_is_reported_and_does_not_fail_the_run`].
#[test]
#[ignore = "launched by a_log_write_failure_is_reported_and_does_not_fail_the_run"]
fn unwritable_log_child() -> Result<(), Box<dyn std::error::Error>> {
    let root = PathBuf::from(std::env::var_os(ANCESTOR_LOCK_VAR).expect("the parent names it"));
    let (paths, command) = logged_probe(&root, "/bin/true", Duration::from_secs(5))?;
    paths.ensure_dir()?;
    std::fs::create_dir(&paths.log)?;
    let run = command.run("unlogged probe");
    assert!(run.lock_wait.is_some());
    Ok(())
}

/// A holder that no longer runs is described as a lock handed on, not as a running command, and
/// a host script takes part in the queue only when it names the queue directory.
#[test]
fn a_gone_holder_and_the_queue_declaration_are_described() {
    let gone = LockHolder {
        pid: 2_422_378,
        command_line: String::new(),
        running: false,
    };
    let text = gone.to_string();
    assert!(
        text.contains("2422378") && text.contains("no longer runs"),
        "{text}"
    );
    assert!(text.contains(gpu_run::LOCK_TOOL), "{text}");
    let running = LockHolder {
        pid: 7,
        command_line: "flock x".to_owned(),
        running: true,
    };
    assert_eq!(running.to_string(), "PID 7: `flock x`");
    let shared = GpuLockPaths::resolve(true, None).map_err(|error| error.to_string());
    let Ok(shared) = shared else {
        panic!("a writable /run/lock always resolves: {shared:?}");
    };
    assert!(gpu_run::tool_declares_queue(
        "QUEUE_DIR=\"/run/lock/gpu.queue\"\n",
        &shared
    ));
    assert!(!gpu_run::tool_declares_queue(
        "LOCK_FILE=\"/run/lock/gpu.lock\"\n",
        &shared
    ));
}

/// The lock directory follows the host (plan `2026-12-09-grey-backdrop-ml-matting`, A3.7): a
/// writable `/run/lock` keeps the shared lock whatever `XDG_RUNTIME_DIR` says; otherwise the lock
/// lives in `$XDG_RUNTIME_DIR/gpu-lock/`, which a script may name expanded or by the variable;
/// with neither, there is no lock directory and the error names both places. The fallback
/// directory is created private to its user.
#[test]
fn the_lock_paths_follow_the_host() -> Result<(), Box<dyn std::error::Error>> {
    let runtime = Path::new("/run/user/1000");
    for runtime_dir in [None, Some(runtime)] {
        let shared = GpuLockPaths::resolve(true, runtime_dir)?;
        assert_eq!(shared.home, LockHome::RunLock);
        assert_eq!(shared.lock, Path::new("/run/lock/gpu.lock"));
        assert_eq!(shared.queue, Path::new("/run/lock/gpu.queue"));
        assert_eq!(shared.log, Path::new("/run/lock/gpu-lock.log"));
        assert_eq!(shared.lock_spellings(), ["/run/lock/gpu.lock"]);
        assert!(!shared.lock_named_by("flock \"$XDG_RUNTIME_DIR/gpu-lock/gpu.lock\""));
    }

    let fallback = GpuLockPaths::resolve(false, Some(runtime))?;
    assert_eq!(fallback.home, LockHome::RuntimeFallback);
    assert_eq!(fallback.dir, Path::new("/run/user/1000/gpu-lock"));
    assert_eq!(fallback.lock, Path::new("/run/user/1000/gpu-lock/gpu.lock"));
    assert_eq!(
        fallback.queue,
        Path::new("/run/user/1000/gpu-lock/gpu.queue")
    );
    assert_eq!(
        fallback.log,
        Path::new("/run/user/1000/gpu-lock/gpu-lock.log")
    );
    for script in [
        "LOCK_FILE=\"/run/user/1000/gpu-lock/gpu.lock\"",
        "LOCK_FILE=\"$XDG_RUNTIME_DIR/gpu-lock/gpu.lock\"",
        "LOCK_FILE=\"${XDG_RUNTIME_DIR}/gpu-lock/gpu.lock\"",
    ] {
        assert!(fallback.lock_named_by(script), "{script}");
    }
    assert!(!fallback.lock_named_by("LOCK_FILE=\"/run/lock/gpu.lock\""));
    assert!(gpu_run::tool_declares_queue(
        "QUEUE_DIR=\"${XDG_RUNTIME_DIR}/gpu-lock/gpu.queue\"",
        &fallback
    ));
    assert!(!gpu_run::tool_declares_queue(
        "QUEUE_DIR=\"/run/lock/gpu.queue\"",
        &fallback
    ));

    for runtime_dir in [None, Some(Path::new("relative/run"))] {
        let Err(error) = GpuLockPaths::resolve(false, runtime_dir) else {
            panic!("no lock directory without /run/lock or {runtime_dir:?}");
        };
        let message = error.to_string();
        assert!(
            message.contains("/run/lock") && message.contains("$XDG_RUNTIME_DIR/gpu-lock/"),
            "{message}"
        );
        assert!(message.contains("never runs unlocked"), "{message}");
    }

    let directory = tempfile::tempdir()?;
    let private = GpuLockPaths::resolve(false, Some(directory.path()))?;
    private.ensure_dir()?;
    private.ensure_dir()?;
    let metadata = std::fs::symlink_metadata(&private.dir)?;
    assert!(metadata.is_dir());
    {
        use std::os::unix::fs::PermissionsExt as _;
        assert_eq!(metadata.permissions().mode() & 0o7777, 0o700);
    }
    std::fs::remove_dir(&private.dir)?;
    std::os::unix::fs::symlink(directory.path(), &private.dir)?;
    assert!(
        private.ensure_dir().is_err(),
        "a symbolic link is not a lock directory"
    );
    Ok(())
}

/// Waits until `dir` holds `count` entries, for at most ten seconds.
fn wait_for_tickets(dir: &Path, count: usize) {
    let started = Instant::now();
    while std::fs::read_dir(dir).map_or(0, Iterator::count) < count {
        assert!(
            started.elapsed() < Duration::from_secs(10),
            "{count} ticket(s) never appeared in {}",
            dir.display()
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The fair queue serves waiters in order of arrival: four waiters join one after another while
/// the lock is held, and take it in that order. The queue directory is created world-writable
/// and sticky, and no ticket is left once everyone has had the lock.
#[test]
fn queued_waiters_take_the_lock_in_arrival_order() -> Result<(), Box<dyn std::error::Error>> {
    let directory = tempfile::tempdir()?;
    let lock = directory.path().join("gpu.lock");
    let queue = directory.path().join("queue");
    let (first, _) = GpuLock::acquire_queued(&lock, Some(&queue), Duration::from_secs(5))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = std::fs::metadata(&queue)?.permissions().mode() & 0o7777;
        assert_eq!(mode, 0o1777, "the queue directory is shared and sticky");
    }
    let order = std::sync::Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        let mut waiters = Vec::new();
        for index in 0..4 {
            let (lock, queue, order) = (&lock, &queue, &order);
            waiters.push(scope.spawn(move || {
                let (guard, _) =
                    GpuLock::acquire_queued(lock, Some(queue), Duration::from_secs(20))
                        .expect("a queued waiter gets the lock in turn");
                order
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(index);
                std::thread::sleep(Duration::from_millis(30));
                drop(guard);
            }));
            wait_for_tickets(queue, index + 1);
        }
        drop(first);
        for waiter in waiters {
            waiter.join().expect("a waiter thread does not panic");
        }
    });
    assert_eq!(
        *order
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner),
        [0, 1, 2, 3]
    );
    assert_eq!(std::fs::read_dir(&queue)?.count(), 0, "no ticket is left");
    Ok(())
}

/// B-136 reproduced with a fake lock: a holder that takes the lock again the moment it releases
/// it, hold after hold, while a waiter queues. In the queue, the waiter gets the lock after the
/// hold that was running when it arrived, not after the series.
#[test]
fn a_series_of_short_holds_cannot_starve_a_queued_waiter() -> Result<(), Box<dyn std::error::Error>>
{
    const HOLDS: usize = 12;
    const HOLD: Duration = Duration::from_millis(150);
    let directory = tempfile::tempdir()?;
    let lock = directory.path().join("gpu.lock");
    let queue = directory.path().join("queue");
    let holds = std::sync::atomic::AtomicUsize::new(0);
    let (started_tx, started_rx) = std::sync::mpsc::channel();
    let (waited, holds_before) = std::thread::scope(|scope| {
        let series = scope.spawn(|| {
            for _ in 0..HOLDS {
                let (guard, _) =
                    GpuLock::acquire_queued(&lock, Some(&queue), Duration::from_secs(20))
                        .expect("the series gets the lock");
                holds.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                started_tx.send(()).ok();
                std::thread::sleep(HOLD);
                drop(guard);
            }
        });
        started_rx
            .recv()
            .expect("the series announces its first hold");
        let (guard, waited) = GpuLock::acquire_queued(&lock, Some(&queue), Duration::from_secs(10))
            .expect("the queued waiter is not starved");
        let holds_before = holds.load(std::sync::atomic::Ordering::SeqCst);
        drop(guard);
        series.join().expect("the series does not panic");
        (waited, holds_before)
    });
    assert!(
        holds_before <= 2,
        "the waiter got the lock only after {holds_before} holds of the series"
    );
    assert!(waited < Duration::from_secs(2), "waited {waited:?}");
    Ok(())
}

/// Tickets of a dead process, of a reused PID and past their deadline block nobody, and this
/// user's are swept; a live ticket ahead keeps its turn until the waiter's wait expires, and the
/// waiter's own ticket is removed when it gives up.
#[test]
fn stale_tickets_block_nobody_and_a_live_one_keeps_its_turn(
) -> Result<(), Box<dyn std::error::Error>> {
    let directory = tempfile::tempdir()?;
    let lock = directory.path().join("gpu.lock");
    let queue = directory.path().join("queue");
    std::fs::create_dir(&queue)?;
    let pid = std::process::id();
    let own_ticks = std::fs::read_to_string("/proc/self/stat")
        .ok()
        .and_then(|text| gpu_run::stat_start_ticks(&text))
        .expect("this process's start time is readable");
    let mut exited = Command::new("true").spawn()?;
    let dead_pid = exited.id();
    exited.wait()?;
    let far = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)?
        .as_secs()
        + 600;
    let stale = [
        Ticket {
            arrival_ns: 1,
            pid: dead_pid,
            start_ticks: 1,
            deadline_s: far,
        },
        Ticket {
            arrival_ns: 2,
            pid,
            start_ticks: own_ticks + 1,
            deadline_s: far,
        },
        Ticket {
            arrival_ns: 3,
            pid,
            start_ticks: own_ticks,
            deadline_s: 1,
        },
    ];
    for ticket in stale {
        std::fs::write(queue.join(ticket.file_name()), "")?;
    }
    std::fs::write(queue.join("README"), "not a ticket")?;
    let started = Instant::now();
    let (guard, _) = GpuLock::acquire_queued(&lock, Some(&queue), Duration::from_secs(5))?;
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "stale tickets must not hold the waiter: {:?}",
        started.elapsed()
    );
    drop(guard);
    let left: Vec<String> = std::fs::read_dir(&queue)?
        .map(|entry| entry.map(|e| e.file_name().to_string_lossy().into_owned()))
        .collect::<Result<_, _>>()?;
    assert_eq!(
        left,
        ["README"],
        "this user's stale tickets are swept, other files are left alone"
    );

    let ahead = Ticket {
        arrival_ns: 4,
        pid,
        start_ticks: own_ticks,
        deadline_s: far,
    };
    std::fs::write(queue.join(ahead.file_name()), "")?;
    let entries_before = std::fs::read_dir(&queue)?.count();
    let result = GpuLock::acquire_queued(&lock, Some(&queue), Duration::from_secs(1));
    assert!(
        matches!(result, Err(GpuLockError::TimedOut { .. })),
        "a live ticket ahead keeps its turn: {result:?}"
    );
    assert_eq!(
        std::fs::read_dir(&queue)?.count(),
        entries_before,
        "the waiter removes its own ticket when it gives up"
    );
    Ok(())
}

/// R5: `radv` never lowers terrain anisotropy; `lavapipe` does only before Mesa 25.1 (Q0009).
#[test]
fn radv_never_lowers_terrain_anisotropy() {
    for release in [Some((22, 3)), Some((25, 0)), Some((25, 1)), None] {
        assert_eq!(gpu_run::anisotropy_override(GpuDriver::Radv, release), None);
    }
    assert_eq!(
        gpu_run::anisotropy_override(GpuDriver::Lavapipe, Some((25, 0))),
        Some("1")
    );
    assert_eq!(
        gpu_run::anisotropy_override(GpuDriver::Lavapipe, Some((22, 3))),
        Some("1")
    );
    assert_eq!(
        gpu_run::anisotropy_override(GpuDriver::Lavapipe, Some((25, 1))),
        None
    );
    assert_eq!(
        gpu_run::anisotropy_override(GpuDriver::Lavapipe, None),
        None
    );
}

/// Bevy's adapter line from a `radv` run on this server's RX 580, ANSI colours included (plan
/// section 3.1).
const RADV_ADAPTER_LINE: &str = "\u{1b}[2m2026-11-03T08:43:02.757205Z\u{1b}[0m \u{1b}[32m INFO\u{1b}[0m \
\u{1b}[2mbevy_render::renderer\u{1b}[0m\u{1b}[2m:\u{1b}[0m AdapterInfo { name: \"AMD Radeon RX 580 Series \
(RADV POLARIS10)\", vendor: 4098, device: 26591, device_type: DiscreteGpu, driver: \"radv\", \
driver_info: \"Mesa 25.0.7-2+deb13u1\", backend: Vulkan }\n";

/// Bevy's adapter line from a `lavapipe` run of `client --lab` on this server.
const LAVAPIPE_ADAPTER_LINE: &str = "\u{1b}[2m2026-11-03T09:51:52.365083Z\u{1b}[0m \u{1b}[32m INFO\u{1b}[0m \
\u{1b}[2mbevy_render::renderer\u{1b}[0m\u{1b}[2m:\u{1b}[0m AdapterInfo { name: \"llvmpipe (LLVM 19.1.7, 256 \
bits)\", vendor: 65541, device: 0, device_type: Cpu, driver: \"llvmpipe\", driver_info: \"Mesa \
25.0.7-2+deb13u1 (LLVM 19.1.7)\", backend: Vulkan }\n";

/// R6: both real adapter lines parse, and a validated run whose line is missing or names another
/// driver has a violation.
#[test]
fn adapter_lines_are_parsed_and_checked() {
    let radv = AdapterEvidence::parse(RADV_ADAPTER_LINE).expect("the radv line parses");
    assert_eq!(radv.name, "AMD Radeon RX 580 Series (RADV POLARIS10)");
    assert_eq!(radv.driver, "radv");
    assert_eq!(radv.driver_info, "Mesa 25.0.7-2+deb13u1");
    let lavapipe = AdapterEvidence::parse(LAVAPIPE_ADAPTER_LINE).expect("the lavapipe line parses");
    assert_eq!(lavapipe.driver, "llvmpipe");
    assert!(lavapipe.name.starts_with("llvmpipe"), "{lavapipe:?}");
    assert!(
        lavapipe.driver_info.starts_with("Mesa 25.0.7"),
        "{lavapipe:?}"
    );
    assert_eq!(AdapterEvidence::parse(ACTIVE_HEADER), None);

    let on_radv = ValidationReport::parse(&format!("{ACTIVE_HEADER}{RADV_ADAPTER_LINE}"));
    assert_eq!(on_radv.adapter.as_ref(), Some(&radv));
    assert_eq!(
        on_radv
            .clone()
            .expecting(GpuDriver::Radv)
            .violations(VALIDATION_ALLOWLIST),
        Vec::<String>::new()
    );
    let mismatched = on_radv
        .expecting(GpuDriver::Lavapipe)
        .violations(VALIDATION_ALLOWLIST);
    assert_eq!(mismatched.len(), 1, "{mismatched:?}");
    assert!(mismatched[0].contains("not on lavapipe"), "{mismatched:?}");

    let missing = ValidationReport::parse(ACTIVE_HEADER)
        .expecting(GpuDriver::Radv)
        .violations(VALIDATION_ALLOWLIST);
    assert_eq!(missing.len(), 1, "{missing:?}");
    assert!(missing[0].contains("no AdapterInfo line"), "{missing:?}");
    assert_eq!(
        ValidationReport::parse(&format!("{ACTIVE_HEADER}{LAVAPIPE_ADAPTER_LINE}"))
            .expecting(GpuDriver::Lavapipe)
            .violations(VALIDATION_ALLOWLIST),
        Vec::<String>::new()
    );
}

/// R7: for each use, the driver the harness selected is the one that rendered. On this server
/// with `auto` a correctness child renders on [`gpu_run::CORRECTNESS_DRIVER`] and a physical one
/// on `radv`; with `SPACE_SCUFFLE_GPU_TEST_DRIVER=lavapipe` (CI) both render on `llvmpipe`.
#[test]
fn the_selected_driver_is_the_one_that_rendered() {
    if gpu_run::gpu_tests_opted_out() {
        return;
    }
    let request = DriverRequest::parse(std::env::var(gpu_run::DRIVER_VAR).ok().as_deref())
        .expect("a valid driver request");
    for use_ in [GpuUse::Correctness, GpuUse::Physical] {
        let expected = gpu_run::select_driver(request, use_, &HostGpu::probe())
            .expect("a driver on this host")
            .driver;
        let mut command =
            gpu_run::windowed_gpu_command(Path::new(env!("CARGO_BIN_EXE_client")), None, use_);
        command.args(["--lab", "--max-frames", "10"]);
        let run = command.run(&format!("client --lab --max-frames 10, {}", use_.name()));
        let rendered = run
            .adapter
            .as_ref()
            .map_or("nothing", |adapter| adapter.driver.as_str());
        assert_eq!(
            rendered,
            expected.adapter_driver(),
            "{use_:?}: expected {expected}, rendered on {rendered}"
        );
        assert_eq!(gpu_run::selected_driver_for(use_).driver, expected);
    }
}

/// R8: the host's `with-gpu-lock`, when present, locks the same file as the harness resolves on
/// this host (`/run/lock/gpu.lock`, or the `$XDG_RUNTIME_DIR/gpu-lock/` fallback), so a change to
/// the host script fails the gate instead of splitting the protocol.
#[test]
fn the_host_lock_tool_uses_the_harness_lock_file() -> Result<(), Box<dyn std::error::Error>> {
    let Some(tool) = gpu_run::find_on_path(gpu_run::LOCK_TOOL) else {
        eprintln!(
            "{} is not on PATH; this host does not declare the lock protocol",
            gpu_run::LOCK_TOOL
        );
        return Ok(());
    };
    let script = std::fs::read_to_string(&tool)?;
    assert!(
        script.contains("flock"),
        "{} must use flock",
        tool.display()
    );
    let paths = gpu_run::shared_lock_paths().map_err(|error| {
        format!(
            "{} is on PATH, but the harness has no lock: {error}",
            tool.display()
        )
    })?;
    assert!(
        paths.lock_named_by(&script),
        "{} must lock {}, the lock the harness resolves on this host; it may name it as any of: \
         {}",
        tool.display(),
        paths.lock.display(),
        paths.lock_spellings().join(", ")
    );
    Ok(())
}

/// G-GS4 (plan `2026-12-09-grey-backdrop-ml-matting` Amendment 4): `glass_shadow.wgsl` composes
/// and validates single-sampled and multisampled, blended, and its uniform has the size of
/// `GlassShadowUniformGpu`, which it reads whole: the frame, the light and the profile.
#[test]
fn the_glass_shadow_shader_validates_and_matches_its_uniform() {
    use bevy::render::render_resource::ShaderType;
    use client::glass_shadow::GlassShadowUniformGpu;
    let source = shader_ir::shipped_source("glass_shadow.wgsl");
    for variant in shader_ir::SHADER_VARIANTS {
        let shader = shader_ir::compose_and_validate("glass_shadow.wgsl", &source, variant)
            .unwrap_or_else(|error| panic!("{error}"));
        let (name, span) = shader.uniform_struct_at(2, 0);
        assert_eq!(name, "GlassShadowUniform", "[{}]", variant.name);
        assert_eq!(
            span,
            size_of::<GlassShadowUniformGpu>(),
            "[{}]",
            variant.name
        );
        assert_eq!(
            u64::try_from(span).expect("a small struct"),
            GlassShadowUniformGpu::min_size().get(),
            "[{}]",
            variant.name
        );
        let fragment = shader.entry_point(naga::ShaderStage::Fragment, "fragment");
        for member in ["frame", "light", "profile"] {
            assert!(
                shader.reads_global_member(fragment, member),
                "[{}] the fragment reads {member}",
                variant.name
            );
        }
        assert!(
            shader_ir::discards(fragment),
            "[{}] it discards outside the shadow",
            variant.name
        );
    }
}

/// Every effect shader (plan `2026-11-09-effect-visualization` WP4) composes with its shared
/// import and validates strictly, single-sampled and multisampled; the shared import declares
/// every function the plan names.
#[test]
fn effect_shaders_compose_and_validate() {
    let read = |name: &str| shader_ir::shipped_source(&format!("effects/{name}"));
    let common = read("common.wgsl");
    for function in [
        "fn ramp_lookup",
        "fn erosion_step",
        "fn soft_depth_fade",
        "fn flipbook_sample",
        "fn premultiply",
    ] {
        assert!(
            common.contains(function),
            "common.wgsl must define {function}"
        );
    }
    let modules = [("shaders/effects/common.wgsl", common)];
    let mut failures = Vec::new();
    for shader in ["sprite.wgsl", "decal.wgsl", "distortion.wgsl"] {
        let source = read(shader);
        for defs in [&[][..], &["MULTISAMPLED"][..]] {
            match shader_ir::compose_with_modules(shader, &source, defs, &modules) {
                Ok(validated) => {
                    validated.entry_point(naga::ShaderStage::Vertex, "vertex");
                    validated.entry_point(naga::ShaderStage::Fragment, "fragment");
                }
                Err(error) => failures.push(error),
            }
        }
    }
    assert!(
        failures.is_empty(),
        "effect shaders failed:\n{}",
        failures.join("\n")
    );
}

/// The decal aging compute shader (plan `2026-11-19-retained-effect-instances` WP6) composes
/// with the shared import, validates strictly, has both compute entry points, and reads the
/// record, patch, key and uniform structs at the sizes of their Rust twins.
#[test]
fn decal_age_shader_composes_and_validates() {
    let read = |name: &str| shader_ir::shipped_source(&format!("effects/{name}"));
    let modules = [("shaders/effects/common.wgsl", read("common.wgsl"))];
    let validated =
        shader_ir::compose_with_modules("decal_age.wgsl", &read("decal_age.wgsl"), &[], &modules)
            .unwrap_or_else(|error| panic!("decal_age.wgsl failed:\n{error}"));
    validated.entry_point(naga::ShaderStage::Compute, "apply_patches");
    validated.entry_point(naga::ShaderStage::Compute, "age");
    let module = &validated.module;
    let size_of_struct = |name: &str| {
        module
            .types
            .iter()
            // An imported struct's name is mangled with its module's after the name.
            .find(|(_, ty)| ty.name.as_deref().is_some_and(|ty| ty.starts_with(name)))
            .map_or_else(
                || panic!("decal_age.wgsl declares {name}"),
                |(handle, _)| module.types[handle].inner.size(module.to_ctx()),
            )
    };
    let twins = [
        (
            "DecalRecord",
            size_of::<client::effects::decal_table::GpuDecalRecord>(),
        ),
        (
            "DecalPatch",
            size_of::<client::effects::render::GpuDecalPatch>(),
        ),
        (
            "CurveKey",
            size_of::<client::effects::decal_table::GpuCurveKey>(),
        ),
        (
            "DecalAgeParams",
            size_of::<client::effects::render::DecalAgeUniform>(),
        ),
        (
            "DecalInstance",
            size_of::<client::effects::instances::DecalInstance>(),
        ),
    ];
    for (name, rust) in twins {
        assert_eq!(
            size_of_struct(name) as usize,
            rust,
            "{name} has the size of its Rust twin"
        );
    }
}

/// Every `#import` of a shipped shader is one Bevy's pipeline cache waits for (B-256).
///
/// Bevy 0.15's `ShaderCache` holds a pipeline back (`ShaderImportNotYetAvailable`, retried) only
/// while an *asset-path* import (`#import "shaders/…"`) is unresolved. A named import
/// (`#import a::b`) is not waited for: when the importing shader loads before the module that
/// declares that `#define_import_path`, the composer fails with "required import not found", the
/// cache records the error as final and never retries. Bevy's own modules are registered while
/// the app is built, before any pipeline exists, so they are safe to import by name; a shipped
/// module is loaded from disk at run time like its importer, so it must be imported by asset path
/// (which also makes the importer's loader load and hold it) and must not declare a
/// `#define_import_path`, or the cache would file it under a name no importer asks for.
#[test]
fn shipped_shader_imports_are_awaited_by_the_pipeline_cache() {
    use bevy::render::render_resource::ShaderImport;
    let bevy = shader_ir::bevy_import_paths();
    let shipped = shader_ir::shipped_shaders();
    assert!(
        shipped.len() > 5,
        "only {} shipped shaders were found",
        shipped.len()
    );
    let mut failures = Vec::new();
    for shader in &shipped {
        if let ShaderImport::Custom(name) = shader.import_path() {
            failures.push(format!(
                "{} declares `#define_import_path {name}`; a shipped module is imported by its \
                 asset path, which the pipeline cache waits for",
                shader.path
            ));
        }
        for import in shader.imports() {
            match import {
                ShaderImport::Custom(name) if bevy.contains(name) => {}
                ShaderImport::Custom(name) => failures.push(format!(
                    "{} imports `{name}` by name, which no Bevy plugin registers before the first \
                     frame; the pipeline cache does not wait for it",
                    shader.path
                )),
                ShaderImport::AssetPath(path) => {
                    if !shipped.iter().any(|module| module.import_path() == import) {
                        failures.push(format!(
                            "{} imports \"{path}\", which no shipped shader provides",
                            shader.path
                        ));
                    }
                }
            }
        }
    }
    assert!(
        failures.is_empty(),
        "shader imports the pipeline cache would not wait for:\n{}",
        failures.join("\n")
    );
}

/// A child's log timestamps are read in UTC with their fraction, and lines without one are not
/// records.
#[test]
fn log_record_times_are_read_from_tracing_timestamps() {
    let at = gpu_run::log_record_time(LAVAPIPE_ADAPTER_LINE).expect("a timestamped record");
    // 2026-11-03T09:51:52.365083Z: 20,760 days after 1970-01-01, then 35,512.365083 s.
    assert_eq!(
        at.duration_since(SystemTime::UNIX_EPOCH)
            .expect("after the epoch"),
        Duration::new(20_760 * 86_400 + 35_512, 365_083_000)
    );
    let plain = gpu_run::log_record_time("2000-02-29T00:00:01Z  INFO x: y")
        .expect("a record without a fraction");
    assert_eq!(
        plain
            .duration_since(SystemTime::UNIX_EPOCH)
            .expect("after the epoch"),
        Duration::from_secs(951_782_401)
    );
    assert_eq!(gpu_run::log_record_time("\tobjects: (type: DEVICE)"), None);
    assert_eq!(gpu_run::log_record_time("running 1 test"), None);
    assert_eq!(gpu_run::log_record_time("2026-13-01T00:00:00Z"), None);
}

/// A timeline splits the run at the first record, the adapter line, the window and the last
/// record, and a timeout names its slowest phase.
#[test]
fn a_child_timeline_names_its_slowest_phase() {
    let spawned = gpu_run::log_record_time("2026-11-10T00:50:47.000000Z").expect("spawn time");
    let log = "\u{1b}[2m2026-11-10T00:50:49.000000Z\u{1b}[0m INFO SystemInfo { os: \"Linux\" }\n\
               \tcontinued record without a timestamp\n\
               2026-11-10T00:50:58.000000Z INFO bevy_render::renderer: AdapterInfo { name: \"AMD\" }\n\
               2026-11-10T00:51:29.500000Z INFO bevy_winit::system: Creating new window \"x\"\n\
               2026-11-10T00:51:59.500000Z INFO client::media: Media unapproved\n";
    let timeline = gpu_run::ChildTimeline::read(log, spawned, Duration::from_secs(80));
    let expected = [
        ("launch", Duration::from_secs(2)),
        ("render device", Duration::from_secs(9)),
        ("app build", Duration::from_millis(31_500)),
        ("startup and frames", Duration::from_secs(30)),
        ("after the last log record", Duration::from_millis(7_500)),
    ];
    assert_eq!(timeline.phases, expected);
    assert_eq!(
        timeline.slowest(),
        Some(("app build", Duration::from_millis(31_500)))
    );
    assert_eq!(
        timeline.to_string(),
        "launch 2.0 s, render device 9.0 s, app build 31.5 s, startup and frames 30.0 s, \
         after the last log record 7.5 s"
    );

    // A child that logs nothing spends its whole run in the last phase.
    let silent = gpu_run::ChildTimeline::read("no records\n", spawned, Duration::from_secs(5));
    assert_eq!(
        silent.phases,
        [("after the last log record", Duration::from_secs(5))]
    );
}

/// The executable pre-read reads a file larger than one read, stops at the end of the mapped part
/// of an ELF executable, and fails on a missing file instead of starting a child that cannot run;
/// every run records it.
#[test]
fn the_executable_is_read_before_the_lock_and_recorded() -> Result<(), Box<dyn std::error::Error>> {
    let directory = tempfile::tempdir()?;
    let file = directory.path().join("program");
    std::fs::write(&file, vec![7_u8; 3 << 20])?;
    gpu_run::preload_executable(&file)?;
    let missing = gpu_run::preload_executable(&directory.path().join("absent"))
        .expect_err("a missing executable is an error");
    assert_eq!(missing.kind(), std::io::ErrorKind::NotFound);

    // This test executable: the mapped part ends inside the file, before the debug sections.
    let exe = std::fs::File::open(std::env::current_exe()?)?;
    let size = exe.metadata()?.len();
    let read_at = |offset: u64, bytes: usize| {
        let mut buffer = vec![0_u8; bytes];
        std::os::unix::fs::FileExt::read_exact_at(&exe, &mut buffer, offset).ok()?;
        Some(buffer)
    };
    let header = read_at(0, 64).expect("a 64-byte header");
    let extent = gpu_run::loaded_extent(&header, read_at).expect("an ELF executable");
    assert!(
        extent > 1 << 20 && extent < size,
        "mapped part {extent} of {size} bytes"
    );
    // Not ELF, a 32-bit header, and a program header table past the end of the file.
    assert_eq!(gpu_run::loaded_extent(&[0_u8; 64], read_at), None);
    let mut elf32 = header.clone();
    elf32[4] = 1;
    assert_eq!(gpu_run::loaded_extent(&elf32, read_at), None);
    let mut beyond = header;
    beyond[32..40].copy_from_slice(&size.to_le_bytes());
    assert_eq!(gpu_run::loaded_extent(&beyond, read_at), None);

    let lock = directory.path().join("gpu.lock");
    let mut command = GpuCommand::lock_probe(Path::new("/bin/sh"), &lock, Duration::from_secs(5));
    command.args(["-c", "true"]);
    let run = command.run("pre-read probe");
    assert!(
        run.preload < Duration::from_secs(10),
        "reading /bin/sh took {:?}",
        run.preload
    );
    Ok(())
}

/// F2 of the WP2 review: a command built for inspection never runs, so the command tests'
/// fixed driver cannot become a child with the wrong lock.
#[test]
#[should_panic(expected = "for inspection and never runs")]
fn an_inspected_command_never_runs() {
    let command = GpuCommand::inspect(
        Path::new("/bin/true"),
        &ChildDisplay::None,
        GpuDriver::Lavapipe,
    );
    command.run("inspected command");
}

/// What a command does with one variable of the child's environment.
#[derive(Debug, PartialEq, Eq)]
enum Setting {
    /// Sets it to this value.
    Set(String),
    /// Removes it.
    Removed,
    /// Leaves it as this process has it.
    Inherited,
}

/// What `command` does with `key`.
fn variable(command: &GpuCommand, key: &str) -> Setting {
    match command
        .environment()
        .into_iter()
        .find(|(name, _)| name == key)
    {
        Some((_, Some(value))) => Setting::Set(value),
        Some((_, None)) => Setting::Removed,
        None => Setting::Inherited,
    }
}

/// T-5: an offscreen child runs with no `xvfb-run`, with `DISPLAY`, `WAYLAND_DISPLAY` and
/// `MESA_VK_WSI_DEBUG` removed, and with the driver, the lock and the test-display flag.
#[test]
fn an_offscreen_child_has_no_display_and_no_software_present() {
    for driver in [GpuDriver::Radv, GpuDriver::Lavapipe] {
        let command = GpuCommand::inspect(Path::new("/fixture/child"), &ChildDisplay::None, driver);
        assert_eq!(
            command.command_line(),
            [
                "timeout".to_owned(),
                format!("--kill-after={}", gpu_run::KILL_GRACE_SECS),
                driver.run_limit_secs().to_string(),
                "/fixture/child".to_owned(),
            ],
            "{driver}"
        );
        for removed in ["DISPLAY", "WAYLAND_DISPLAY", "MESA_VK_WSI_DEBUG"] {
            assert_eq!(
                variable(&command, removed),
                Setting::Removed,
                "{driver}: {removed}"
            );
        }
        for (key, value) in [
            ("SPACE_SCUFFLE_VIRTUAL_GPU", "1"),
            ("WGPU_BACKEND", "vulkan"),
            ("VK_ICD_FILENAMES", gpu_run::INSPECTION_MANIFEST),
            ("WGPU_ADAPTER_NAME", driver.adapter_driver()),
        ] {
            assert_eq!(
                variable(&command, key),
                Setting::Set(value.to_owned()),
                "{driver}: {key}"
            );
        }
        assert_eq!(
            variable(&command, "WINIT_UNIX_BACKEND"),
            Setting::Inherited,
            "{driver}"
        );
        assert_eq!(command.display_name(), "offscreen");
        assert_eq!(command.driver(), Some(driver));
    }
}

/// Plan `2026-11-20-gpu-lane` D-5 (B-159): a validated child requests both the layer and the
/// debug messenger, so validation works in release builds too; a plain child gets neither from
/// the harness.
#[test]
fn a_validated_child_requests_the_layer_and_the_debug_messenger() {
    for driver in [GpuDriver::Radv, GpuDriver::Lavapipe] {
        let plain = GpuCommand::inspect(Path::new("/fixture/child"), &ChildDisplay::None, driver);
        for key in ["WGPU_VALIDATION", "WGPU_DEBUG"] {
            assert_eq!(variable(&plain, key), Setting::Inherited, "{driver}: {key}");
        }
        let validated = plain.validated();
        for key in ["WGPU_VALIDATION", "WGPU_DEBUG"] {
            assert_eq!(
                variable(&validated, key),
                Setting::Set("1".to_owned()),
                "{driver}: {key}"
            );
        }
        assert!(
            matches!(variable(&validated, "RUST_LOG"), Setting::Set(_)),
            "{driver}: a developer's filter cannot hide findings"
        );
    }
}

/// T-5: an Xvfb child keeps `xvfb-run` and radv's software present, as before the `KWin`
/// display existed; the display name says which. A host child has no wrapper.
#[test]
fn an_xvfb_child_keeps_its_virtual_display() {
    let display = ChildDisplay::Xvfb {
        screen: Some("1600x900x24".into()),
    };
    let radv = GpuCommand::inspect(Path::new("/fixture/child"), &display, GpuDriver::Radv);
    let lavapipe = GpuCommand::inspect(Path::new("/fixture/child"), &display, GpuDriver::Lavapipe);
    assert_eq!(
        variable(&radv, "MESA_VK_WSI_DEBUG"),
        Setting::Set("sw".into())
    );
    assert_eq!(variable(&lavapipe, "MESA_VK_WSI_DEBUG"), Setting::Removed);
    for command in [&radv, &lavapipe] {
        assert_eq!(
            variable(command, "DISPLAY"),
            Setting::Inherited,
            "the display is the wrapper's"
        );
        assert_eq!(variable(command, "WAYLAND_DISPLAY"), Setting::Removed);
        assert_eq!(
            variable(command, "WINIT_UNIX_BACKEND"),
            Setting::Set("x11".into())
        );
        let line = command.command_line();
        assert_eq!(line.get(3).map(String::as_str), Some("/usr/bin/xvfb-run"));
        assert!(line.contains(&"-screen 0 1600x900x24 +extension GLX".to_owned()));
        assert_eq!(line.last().map(String::as_str), Some("/fixture/child"));
    }
    assert_eq!(radv.display_name(), "xvfb-sw");
    assert_eq!(lavapipe.display_name(), "xvfb");
    let host = GpuCommand::inspect(
        Path::new("/fixture/child"),
        &ChildDisplay::Host,
        GpuDriver::Radv,
    );
    assert_eq!(
        host.command_line().len(),
        4,
        "no wrapper on the host display"
    );
    assert_eq!(host.display_name(), "host");
}

/// The `KWin` display of the fixture commands, in a runtime directory nobody has.
fn fixture_kwin(screen: Option<&str>) -> ChildDisplay {
    ChildDisplay::Kwin {
        screen: screen.map(str::to_owned),
        runtime_dir: PathBuf::from("/fixture/run"),
    }
}

/// T-5 (`KWin`): the command is `timeout`, then `kwin_wayland` with the headless flags, the
/// screen, a socket and the session string, which runs the status shim, its status file, the
/// program and its arguments. Both display variables, the session bus and radv's software present are removed.
#[test]
fn a_kwin_child_runs_its_session_under_timeout() {
    let mut command = GpuCommand::inspect(
        Path::new("/fixture/child"),
        &fixture_kwin(Some("1600x900x24")),
        GpuDriver::Radv,
    );
    command.args(["--ignored", "--exact", "a_child::name"]);
    let line = command.command_line();
    let socket = line[line
        .iter()
        .position(|part| part == "--socket")
        .expect("a socket")
        + 1]
    .clone();
    assert!(
        socket.starts_with(&format!("ss-gpu-{}-", std::process::id())),
        "{socket}"
    );
    let directory = format!("/fixture/run/{socket}.session");
    assert_eq!(
        line,
        [
            "timeout".to_owned(),
            format!("--kill-after={}", gpu_run::KILL_GRACE_SECS),
            GpuDriver::Radv.run_limit_secs().to_string(),
            "kwin_wayland".to_owned(),
            "--virtual".to_owned(),
            "--xwayland".to_owned(),
            "--no-lockscreen".to_owned(),
            "--no-global-shortcuts".to_owned(),
            "--width".to_owned(),
            "1600".to_owned(),
            "--height".to_owned(),
            "900".to_owned(),
            "--socket".to_owned(),
            socket.clone(),
            "--exit-with-session".to_owned(),
            format!(
                "{directory}/session.sh {directory}/status /fixture/child --ignored --exact \
                 a_child::name"
            ),
        ]
    );
    for removed in [
        "DISPLAY",
        "WAYLAND_DISPLAY",
        "MESA_VK_WSI_DEBUG",
        "DBUS_SESSION_BUS_ADDRESS",
    ] {
        assert_eq!(variable(&command, removed), Setting::Removed, "{removed}");
    }
    assert_eq!(
        command.kwin_session_paths(),
        Some((
            PathBuf::from(format!("/fixture/run/{socket}")),
            PathBuf::from(&directory)
        ))
    );
    for (key, value) in [
        ("XDG_RUNTIME_DIR", "/fixture/run"),
        ("WINIT_UNIX_BACKEND", "x11"),
        ("SPACE_SCUFFLE_VIRTUAL_GPU", "1"),
        ("WGPU_ADAPTER_NAME", "radv"),
    ] {
        assert_eq!(
            variable(&command, key),
            Setting::Set(value.to_owned()),
            "{key}"
        );
    }
    assert_eq!(command.display_name(), "kwin");
    let default = GpuCommand::inspect(Path::new("/c"), &fixture_kwin(None), GpuDriver::Radv);
    let line = default.command_line();
    assert_eq!(&line[8..12], ["--width", "1280", "--height", "720"]);
}

/// T-5 (`KWin`): every run has its own socket, so concurrent runs never share a server.
#[test]
fn kwin_sockets_are_unique_per_run() {
    let socket = |command: &GpuCommand| {
        let line = command.command_line();
        line[line
            .iter()
            .position(|part| part == "--socket")
            .expect("a socket")
            + 1]
        .clone()
    };
    let sockets: std::collections::BTreeSet<String> = (0..8)
        .map(|_| {
            socket(&GpuCommand::inspect(
                Path::new("/c"),
                &fixture_kwin(None),
                GpuDriver::Radv,
            ))
        })
        .collect();
    assert_eq!(sockets.len(), 8, "{sockets:?}");
}

/// T-5 (`KWin`): `KWin` splits the session string like a shell, so an argument with whitespace is
/// refused with its name instead of being split.
#[test]
#[should_panic(expected = "cannot carry \"two words\"")]
fn a_kwin_argument_with_whitespace_is_refused() {
    let mut command = GpuCommand::inspect(Path::new("/c"), &fixture_kwin(None), GpuDriver::Radv);
    command.arg("two words");
    command.command_line();
}

/// T-5 (`KWin`): quotes and other shell characters are refused too; plain paths and test names
/// pass.
#[test]
fn session_words_are_plain() {
    assert_eq!(
        gpu_run::session_word("/tmp/.tmpAb12/x_y-z.ron"),
        "/tmp/.tmpAb12/x_y-z.ron"
    );
    assert_eq!(gpu_run::session_word("mod::child"), "mod::child");
    for bad in ["a'b", "a\"b", "a\\b", "a$b", "a;b", "a\tb", ""] {
        assert!(
            std::panic::catch_unwind(|| gpu_run::session_word(bad)).is_err(),
            "{bad:?} must be refused"
        );
    }
}

/// T-5 (`KWin`): the status file is the verdict, a missing one is a failure, and `timeout`'s code
/// is a timeout whatever the file says.
#[test]
fn kwin_session_verdicts() {
    use gpu_run::SessionVerdict;
    let verdict = gpu_run::kwin_session_verdict;
    assert_eq!(verdict(Some(0), Some("0\n")), SessionVerdict::Exited(0));
    assert_eq!(
        verdict(Some(0), Some("3\n")),
        SessionVerdict::Exited(3),
        "KWin's 0 is ignored"
    );
    assert_eq!(verdict(Some(3), Some("3\n")), SessionVerdict::Exited(3));
    assert_eq!(
        verdict(Some(0), None),
        SessionVerdict::NoStatus,
        "a missing file fails"
    );
    assert_eq!(verdict(None, None), SessionVerdict::NoStatus);
    assert_eq!(verdict(Some(0), Some("")), SessionVerdict::NoStatus);
    assert_eq!(verdict(Some(124), Some("0\n")), SessionVerdict::TimedOut);
    assert_eq!(verdict(Some(124), None), SessionVerdict::TimedOut);
}

/// `KWin`'s output size comes from the caller's screen.
#[test]
fn kwin_screens_are_parsed() {
    assert_eq!(gpu_run::kwin_screen(None), (1280, 720));
    assert_eq!(gpu_run::kwin_screen(Some("1600x900x24")), (1600, 900));
    assert_eq!(gpu_run::kwin_screen(Some("1280x720")), (1280, 720));
    for bad in ["1600", "0x900", "axb", "1600x"] {
        assert!(
            std::panic::catch_unwind(|| gpu_run::kwin_screen(Some(bad))).is_err(),
            "{bad:?}"
        );
    }
}

/// Amendment 3: a window fits the output of the screen its command states, and `KWin`'s default
/// 1280×720 when it states none; a larger window is refused with the missing size named.
#[test]
fn a_window_must_fit_the_stated_screen() {
    assert_eq!(gpu_run::window_fits_screen((1280, 720), None), Ok(()));
    assert_eq!(
        gpu_run::window_fits_screen((1600, 900), Some("1600x900x24")),
        Ok(())
    );
    assert_eq!(
        gpu_run::window_fits_screen((640, 360), Some("1600x900")),
        Ok(())
    );
    let refused = gpu_run::window_fits_screen((1600, 900), None).expect_err("1600x900 > 1280x720");
    assert_eq!(refused.window, (1600, 900));
    assert_eq!(refused.output, (1280, 720));
    let message = refused.to_string();
    for part in [
        "1600×900 window",
        "states no screen",
        "1280×720",
        "Some(\"1600x900x24\")",
    ] {
        assert!(message.contains(part), "{part:?} missing from {message:?}");
    }
    // One side too large is enough.
    assert!(gpu_run::window_fits_screen((1281, 720), None).is_err());
    assert!(gpu_run::window_fits_screen((1280, 721), None).is_err());
    let narrow = gpu_run::window_fits_screen((1600, 900), Some("1280x1024x24"))
        .expect_err("1600 is wider than 1280");
    assert!(narrow
        .to_string()
        .contains("states the screen \"1280x1024x24\""));
}

/// Amendment 3: the run itself refuses an oversized window before the lock, on `KWin` and on
/// Xvfb, ahead of every other check (the inspected command would otherwise refuse to run).
#[test]
fn an_oversized_window_is_refused_before_the_run() {
    for display in [fixture_kwin(None), ChildDisplay::Xvfb { screen: None }] {
        let mut command = GpuCommand::inspect(Path::new("/bin/true"), &display, GpuDriver::Radv);
        command.window(1600, 900);
        let refusal = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            command.run("oversized window");
        }))
        .expect_err("the oversized window is refused");
        let message = refusal
            .downcast_ref::<String>()
            .expect("invariant: the refusal formats its message");
        assert!(
            message.starts_with("oversized window: the child asks for a 1600×900 window"),
            "{message}"
        );
    }
    // A window that fits reaches the next check, the inspection refusal.
    let mut fitting = GpuCommand::inspect(
        Path::new("/bin/true"),
        &fixture_kwin(Some("1600x900x24")),
        GpuDriver::Radv,
    );
    fitting.window(1600, 900);
    let refusal = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        fitting.run("fitting window");
    }))
    .expect_err("an inspected command never runs");
    let message = refusal
        .downcast_ref::<String>()
        .expect("invariant: the refusal formats its message");
    assert!(
        message.contains("for inspection and never runs"),
        "{message}"
    );
}

/// A host for display selection with the tools `has` names (`kwin`, `xwayland`, `runtime`,
/// `xvfb`, `desktop`), at this server's paths.
fn display_host(has: &[&str]) -> HostDisplay {
    let path = |tool: &str, path: &str| has.contains(&tool).then(|| PathBuf::from(path));
    HostDisplay {
        kwin: path("kwin", "/usr/bin/kwin_wayland"),
        xwayland: path("xwayland", "/usr/bin/Xwayland"),
        runtime_dir: path("runtime", "/run/user/1002"),
        xvfb_run: path("xvfb", "/usr/bin/xvfb-run"),
        desktop: has.contains(&"desktop"),
    }
}

/// D-4: `auto` picks `KWin` only on radv with every prerequisite, falls back to Xvfb (saying so)
/// or the host display, keeps lavapipe on Xvfb, and a forced display never falls back.
#[test]
fn display_selection_matrix() {
    use DisplayRequest::{Auto, Kwin, Xvfb};
    use GpuDriver::{Lavapipe, Radv};
    let full = display_host(&["kwin", "xwayland", "runtime", "xvfb"]);
    let server = |request, driver, host: &HostDisplay| {
        gpu_run::select_display(request, driver, host).map(|selection| selection.server)
    };
    assert_eq!(server(Auto, Radv, &full), Ok(DisplayServer::Kwin));
    let kwin = gpu_run::select_display(Auto, Radv, &full).expect("KWin");
    assert_eq!(kwin.runtime_dir, Some(PathBuf::from("/run/user/1002")));
    assert!(!kwin.fell_back);
    assert_eq!(server(Auto, Lavapipe, &full), Ok(DisplayServer::Xvfb));
    let lavapipe = gpu_run::select_display(Auto, Lavapipe, &full).expect("Xvfb");
    assert!(
        !lavapipe.fell_back && lavapipe.runtime_dir.is_none(),
        "{lavapipe:?}"
    );
    for (host, missing) in [
        (
            display_host(&["xwayland", "runtime", "xvfb"]),
            MissingDisplayTool::Kwin,
        ),
        (
            display_host(&["kwin", "runtime", "xvfb"]),
            MissingDisplayTool::Xwayland,
        ),
        (
            display_host(&["kwin", "xwayland", "xvfb"]),
            MissingDisplayTool::RuntimeDir,
        ),
    ] {
        let fallback = gpu_run::select_display(Auto, Radv, &host).expect("a fallback");
        assert_eq!(fallback.server, DisplayServer::Xvfb);
        assert!(fallback.fell_back);
        assert!(
            fallback.reason.contains(&missing.to_string()),
            "{}",
            fallback.reason
        );
        assert!(
            fallback.reason.contains("MESA_VK_WSI_DEBUG=sw"),
            "{}",
            fallback.reason
        );
        assert_eq!(
            server(Kwin, Radv, &host),
            Err(DisplaySelectionError::KwinUnavailable(vec![missing]))
        );
    }
    let bare_desktop = display_host(&["desktop"]);
    assert_eq!(server(Auto, Radv, &bare_desktop), Ok(DisplayServer::Host));
    assert_eq!(
        server(Auto, Lavapipe, &bare_desktop),
        Ok(DisplayServer::Host)
    );
    let nothing = display_host(&[]);
    assert_eq!(
        server(Auto, Radv, &nothing),
        Err(DisplaySelectionError::NoDisplay)
    );
    assert_eq!(
        server(Kwin, Lavapipe, &full),
        Err(DisplaySelectionError::KwinOnLavapipe)
    );
    assert_eq!(server(Kwin, Radv, &full), Ok(DisplayServer::Kwin));
    assert_eq!(server(Xvfb, Radv, &full), Ok(DisplayServer::Xvfb));
    assert_eq!(server(Xvfb, Lavapipe, &full), Ok(DisplayServer::Xvfb));
    assert_eq!(
        server(Xvfb, Radv, &bare_desktop),
        Err(DisplaySelectionError::XvfbUnavailable)
    );
    assert_eq!(DisplayRequest::parse(None), Ok(Auto));
    assert_eq!(DisplayRequest::parse(Some("kwin")), Ok(Kwin));
    assert_eq!(DisplayRequest::parse(Some("xvfb")), Ok(Xvfb));
    assert_eq!(
        DisplayRequest::parse(Some("weston")),
        Err(DisplaySelectionError::InvalidRequest("weston".into()))
    );
}

/// Whether this process's physical windowed children ([`GpuUse::Physical`]) use `KWin`, the
/// present path only the physical GPU has; when not, says why and checks that lavapipe never
/// does.
fn kwin_is_selected(test: &str) -> bool {
    let display = gpu_run::selected_display_for(GpuUse::Physical);
    if display.server == DisplayServer::Kwin {
        return true;
    }
    eprintln!("{test}: no KWin run, because the {display}");
    if gpu_run::selected_driver_for(GpuUse::Physical).driver == GpuDriver::Lavapipe {
        assert_eq!(
            display.server,
            DisplayServer::Xvfb,
            "lavapipe stays on Xvfb"
        );
    }
    false
}

/// Writes an executable shell script `name` with `body` into `directory`.
fn script(directory: &Path, name: &str, body: &str) -> Result<PathBuf, Box<dyn std::error::Error>> {
    use std::os::unix::fs::PermissionsExt as _;
    let path = directory.join(name);
    std::fs::write(&path, format!("#!/bin/sh\n{body}\n"))?;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))?;
    Ok(path)
}

/// The message of a caught panic.
fn panic_text(payload: &(dyn std::any::Any + Send)) -> String {
    payload
        .downcast_ref::<String>()
        .cloned()
        .or_else(|| {
            payload
                .downcast_ref::<&str>()
                .map(|text| (*text).to_owned())
        })
        .unwrap_or_default()
}

/// T-8: a `KWin` session whose program exits 3 fails the run with that status, through the
/// status shim, on the real `KWin` and the shared lock.
#[test]
fn a_failing_kwin_session_fails_the_run() -> Result<(), Box<dyn std::error::Error>> {
    if gpu_run::gpu_tests_opted_out() || !kwin_is_selected("a_failing_kwin_session_fails_the_run") {
        return Ok(());
    }
    let directory = tempfile::tempdir()?;
    let program = script(directory.path(), "exit3.sh", "echo kwin-probe-ran; exit 3")?;
    let command =
        gpu_run::virtual_gpu_command_with(&program, None, DisplayRequest::Kwin, GpuUse::Physical);
    assert_eq!(command.display_name(), "kwin");
    let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        command.run("kwin exit 3 probe")
    }));
    let Err(payload) = caught else {
        panic!("a session that exits 3 must fail the run");
    };
    let message = panic_text(payload.as_ref());
    assert!(message.contains("exited with Some(3)"), "{message}");
    assert!(
        message.contains("kwin-probe-ran"),
        "the program's output is captured: {message}"
    );
    Ok(())
}

/// A process as `/proc/<pid>/stat` describes it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct ProcessEntry {
    /// Process ID.
    pid: u32,
    /// Parent process ID.
    parent: u32,
    /// Command name, in parentheses in the stat line.
    comm: String,
    /// Start time in clock ticks after boot, which tells a reused PID from the original.
    start: u64,
    /// `true` for a zombie (state `Z`), which has exited and only waits to be reaped.
    zombie: bool,
}

/// Every process of the host, from `/proc/<pid>/stat`, which is readable even for the
/// non-dumpable `kwin_wayland` (Debian gives it file capabilities, so its `environ` is not).
fn processes() -> Vec<ProcessEntry> {
    let Ok(entries) = std::fs::read_dir("/proc") else {
        return Vec::new();
    };
    entries
        .filter_map(Result::ok)
        .filter_map(|entry| entry.file_name().to_str()?.parse::<u32>().ok())
        .filter_map(|pid| {
            let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
            let (head, rest) = stat.rsplit_once(')')?;
            let comm = head.split_once('(')?.1.to_owned();
            let fields: Vec<&str> = rest.split_whitespace().collect();
            Some(ProcessEntry {
                pid,
                parent: fields.get(1)?.parse().ok()?,
                comm,
                start: fields.get(19)?.parse().ok()?,
                zombie: *fields.first()? == "Z",
            })
        })
        .collect()
}

/// The live processes whose environment holds `tag`; the run's `timeout` is one of them.
fn tagged_roots(tag: &str) -> Vec<u32> {
    processes()
        .into_iter()
        .filter(|process| {
            std::fs::read(format!("/proc/{}/environ", process.pid)).is_ok_and(|environ| {
                environ
                    .split(|byte| *byte == 0)
                    .any(|entry| entry == tag.as_bytes())
            })
        })
        .map(|process| process.pid)
        .collect()
}

/// `roots` and every live descendant of them.
fn process_tree(roots: &[u32]) -> Vec<ProcessEntry> {
    let all = processes();
    let mut tree: Vec<ProcessEntry> = all
        .iter()
        .filter(|process| roots.contains(&process.pid))
        .cloned()
        .collect();
    let mut grown = true;
    while grown {
        grown = false;
        for process in &all {
            let known = tree.iter().any(|member| member.pid == process.pid);
            if !known && tree.iter().any(|member| member.pid == process.parent) {
                tree.push(process.clone());
                grown = true;
            }
        }
    }
    tree.retain(|process| !process.zombie);
    tree
}

/// The members of `sample` that still run: same PID, same start time, not a zombie.
fn still_running(sample: &[ProcessEntry]) -> Vec<ProcessEntry> {
    let now = processes();
    sample
        .iter()
        .filter(|old| {
            now.iter()
                .any(|new| new.pid == old.pid && new.start == old.start && !new.zombie)
        })
        .cloned()
        .collect()
}

/// What one `KWin` probe run ([`kwin_probe`]) showed and left.
struct KwinProbe {
    /// The run's panic message (every probe's run fails).
    message: String,
    /// The run's processes the sampler saw: `timeout` and its descendants.
    during: Vec<ProcessEntry>,
    /// From the sampler's first sight of the run's processes, after the lock, to the run's return.
    run_seen_for: Duration,
}

/// Runs a `KWin` session whose program first connects `xdpyinfo` (so `KWin` starts Xwayland),
/// then runs `body`, under a 20 s limit, and checks that the run leaves nothing behind:
/// immediately after the run returns, none of the processes a sampler saw during it (same PID
/// and start time) still runs, no process carries the run's tag in its environment (a
/// re-parented or late Xwayland), `KWin`'s socket, socket lock and session directory are gone,
/// and no X socket that appeared during the run remains with a lock naming one of its processes,
/// or with no lock at all.
///
/// The sampler finds the run's `timeout` by a variable only this run sets, and records it with
/// all its descendants until `expected` are all seen.
fn kwin_probe(
    label: &str,
    body: &str,
    expected: &[&str],
) -> Result<KwinProbe, Box<dyn std::error::Error>> {
    let tag = format!(
        "SPACE_SCUFFLE_KWIN_PROBE={}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)?
            .as_nanos()
    );
    let (key, value) = tag.split_once('=').expect("invariant: the tag has an =");
    // `KWin` starts Xwayland only when an X client connects, and the probe must see it.
    let x_client = gpu_run::find_on_path("xdpyinfo")
        .ok_or("xdpyinfo is missing; the KWin probes need it to start Xwayland (x11-utils)")?;
    let directory = tempfile::tempdir()?;
    let program = script(
        directory.path(),
        "probe.sh",
        &format!("{} > /dev/null\n{body}", x_client.display()),
    )?;
    let mut command =
        gpu_run::virtual_gpu_command_with(&program, None, DisplayRequest::Kwin, GpuUse::Physical);
    command.env(key, value).set_run_limit_for_self_test(20);
    let (socket, session_directory) = command
        .kwin_session_paths()
        .ok_or("a KWin command has a KWin session")?;
    let x_sockets_before = x_sockets();
    let run_returned = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let sampler = {
        let tag = tag.clone();
        let run_returned = std::sync::Arc::clone(&run_returned);
        let expected: Vec<String> = expected.iter().map(|name| (*name).to_owned()).collect();
        std::thread::spawn(move || {
            // Until the run returns: the lock wait comes first, then the 20 s run, its grace
            // and the drain.
            let mut widest = Vec::new();
            let mut first_seen = None;
            while !run_returned.load(std::sync::atomic::Ordering::Acquire) {
                std::thread::sleep(Duration::from_millis(250));
                let tree = process_tree(&tagged_roots(&tag));
                if first_seen.is_none() && !tree.is_empty() {
                    first_seen = Some(Instant::now());
                }
                let complete = expected
                    .iter()
                    .all(|name| tree.iter().any(|process| &process.comm == name));
                if tree.len() > widest.len() || complete {
                    widest = tree;
                }
                if complete {
                    break;
                }
            }
            (widest, first_seen)
        })
    };
    let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| command.run(label)));
    let returned = Instant::now();
    // Once, at once: every process of the run must be gone when the run returns.
    let tagged_after = tagged_roots(&tag);
    run_returned.store(true, std::sync::atomic::Ordering::Release);
    let (during, first_seen) = sampler.join().map_err(|_| "the sampler panicked")?;
    let left = still_running(&during);
    let Err(payload) = caught else {
        panic!("{label}: the probe's run must fail");
    };
    let message = panic_text(payload.as_ref());
    let names: Vec<&str> = during.iter().map(|process| process.comm.as_str()).collect();
    for name in expected {
        assert!(
            names.contains(name),
            "{name} runs during the session: {names:?}"
        );
    }
    assert!(left.is_empty(), "{label}: the run left {left:?}");
    assert!(
        tagged_after.is_empty(),
        "{label}: processes with the run's tag still run: {tagged_after:?}"
    );
    let mut socket_lock = socket.clone().into_os_string();
    socket_lock.push(".lock");
    for file in [socket, PathBuf::from(socket_lock), session_directory] {
        assert!(!file.exists(), "{label}: the run left {}", file.display());
    }
    let ours: Vec<u32> = during.iter().map(|process| process.pid).collect();
    let left_x: Vec<String> = x_sockets()
        .into_iter()
        .filter(|name| !x_sockets_before.contains(name))
        .filter(|name| {
            let lock = format!("/tmp/.{name}-lock");
            std::fs::read_to_string(lock).map_or(true, |pid| {
                pid.trim()
                    .parse::<u32>()
                    .is_ok_and(|pid| ours.contains(&pid))
            })
        })
        .collect();
    assert!(
        left_x.is_empty(),
        "{label}: the run left X sockets {left_x:?}"
    );
    let first_seen = first_seen.ok_or("the sampler never saw the run")?;
    Ok(KwinProbe {
        message,
        during,
        run_seen_for: returned.saturating_duration_since(first_seen),
    })
}

/// The names (`X<n>`) in `/tmp/.X11-unix`.
fn x_sockets() -> Vec<String> {
    std::fs::read_dir("/tmp/.X11-unix").map_or_else(
        |_| Vec::new(),
        |entries| {
            entries
                .filter_map(Result::ok)
                .filter_map(|entry| entry.file_name().into_string().ok())
                .collect()
        },
    )
}

/// T-8: a `KWin` session that outlives its run limit is ended by `timeout`, and nothing of the
/// run remains the moment the run returns ([`kwin_probe`]): no `kwin_wayland`, `Xwayland` or
/// program, no tagged process, no socket or session file, no X socket.
#[test]
fn a_timed_out_kwin_session_leaves_nothing_running() -> Result<(), Box<dyn std::error::Error>> {
    if gpu_run::gpu_tests_opted_out()
        || !kwin_is_selected("a_timed_out_kwin_session_leaves_nothing_running")
    {
        return Ok(());
    }
    let probe = kwin_probe(
        "kwin timeout probe",
        "exec /bin/sleep 600",
        &["timeout", "kwin_wayland", "sleep", "Xwayland"],
    )?;
    assert!(
        probe.message.contains("did not finish within 20 s"),
        "{}",
        probe.message
    );
    eprintln!(
        "kwin timeout probe: returned {:.1} s after it started; during the run {:?}; nothing left",
        probe.run_seen_for.as_secs_f64(),
        probe
            .during
            .iter()
            .map(|process| &process.comm)
            .collect::<Vec<_>>()
    );
    Ok(())
}

/// Review item 3: a session program that ignores `SIGTERM` survives `timeout`'s signal after
/// `KWin` has exited. The harness kills `timeout`'s whole group when `timeout` exits, so the run
/// still returns within its limit, the kill grace and the drain (plus `KWin`'s start), and
/// leaves nothing ([`kwin_probe`]). Without the group kill it would wait out the 600 s sleep.
#[test]
fn a_session_child_that_ignores_sigterm_cannot_outlive_the_run(
) -> Result<(), Box<dyn std::error::Error>> {
    if gpu_run::gpu_tests_opted_out()
        || !kwin_is_selected("a_session_child_that_ignores_sigterm_cannot_outlive_the_run")
    {
        return Ok(());
    }
    let probe = kwin_probe(
        "kwin SIGTERM-ignoring probe",
        "trap '' TERM\nexec /bin/sleep 600",
        &["timeout", "kwin_wayland", "sleep", "Xwayland"],
    )?;
    assert!(
        probe.message.contains("did not finish within 20 s"),
        "{}",
        probe.message
    );
    // 20 s limit, the kill grace, the drain, and a margin for KWin's start and the sampler.
    let bound = Duration::from_secs(
        20 + u64::from(gpu_run::KILL_GRACE_SECS) + gpu_run::OUTPUT_DRAIN_SECS + 15,
    );
    assert!(
        probe.run_seen_for <= bound,
        "the run took {:.1} s after it started, more than {:.0} s",
        probe.run_seen_for.as_secs_f64(),
        bound.as_secs_f64()
    );
    eprintln!(
        "kwin SIGTERM-ignoring probe: returned {:.1} s after it started; nothing left",
        probe.run_seen_for.as_secs_f64()
    );
    Ok(())
}

/// Review item 3 and re-review item 2, on Linux: when the group leader exits, a process it left
/// in its group, one that ignores `SIGTERM` and holds the output pipes, is killed after
/// [`gpu_run::GROUP_EXIT_GRACE`], and the run returns only once it is gone, with the leader's
/// status and output.
#[test]
fn a_leftover_group_member_cannot_hold_the_output() -> Result<(), Box<dyn std::error::Error>> {
    let started = Instant::now();
    let mut command = Command::new("/bin/sh");
    command.args(["-c", "trap '' TERM; /bin/sleep 600 & echo \"$!\"; exit 7"]);
    let output = gpu_run::run_to_end(&mut command)?;
    let elapsed = started.elapsed();
    assert_eq!(output.status.code(), Some(7));
    let sleeper: u32 = String::from_utf8(output.stdout)?.trim().parse()?;
    let bound = gpu_run::GROUP_EXIT_GRACE + Duration::from_secs(3);
    assert!(
        elapsed >= gpu_run::GROUP_EXIT_GRACE && elapsed < bound,
        "the run took {:.1} s; the grace is {:.0} s",
        elapsed.as_secs_f64(),
        gpu_run::GROUP_EXIT_GRACE.as_secs_f64()
    );
    // At once, with no settle: run_to_end returns only after the group is empty.
    let alive = processes()
        .into_iter()
        .any(|process| process.pid == sleeper && process.comm == "sleep" && !process.zombie);
    assert!(!alive, "the leftover sleep {sleeper} still runs");
    Ok(())
}

/// Register B-262, on Linux: a process that left the run's group (`setsid`) and still holds the
/// output pipes fails the run after [`gpu_run::OUTPUT_DRAIN_SECS`], and the error names it, its
/// group and its session, so a failure on a shared machine or CI says what held the output.
#[test]
fn a_pipe_holder_outside_the_group_is_named() -> Result<(), Box<dyn std::error::Error>> {
    let mut command = Command::new("/bin/sh");
    command.args(["-c", "/usr/bin/setsid /bin/sleep 60 & exit 0"]);
    let error = match gpu_run::run_to_end(&mut command) {
        Ok(output) => return Err(format!("the run returned {output:?}").into()),
        Err(error) => error,
    };
    let message = error.to_string();
    let holder = message
        .split_once("held by ")
        .and_then(|(_, rest)| rest.split_whitespace().next())
        .and_then(|pid| pid.parse::<u32>().ok());
    if let Some(pid) = holder {
        // Clean up before asserting, so a failed assertion leaves nothing running.
        Command::new("kill").arg(pid.to_string()).status()?;
    }
    assert_eq!(error.kind(), std::io::ErrorKind::TimedOut, "{message}");
    let pid = holder.ok_or_else(|| format!("the error names no holder: {message}"))?;
    assert!(
        message.contains(&format!(
            "held by {pid} (sleep, group {pid}, session {pid}): /bin/sleep 60"
        )),
        "{message}"
    );
    Ok(())
}

/// Re-review item 1, on Linux: a group member that finishes on its own within
/// [`gpu_run::GROUP_EXIT_GRACE`] after the leader exits (as Xvfb does after `xvfb-run`'s
/// `SIGTERM`, removing its lock file and socket) is not killed, and the run ends when it does.
#[test]
fn a_group_member_that_finishes_in_the_grace_is_not_killed(
) -> Result<(), Box<dyn std::error::Error>> {
    let directory = tempfile::tempdir()?;
    let mark = directory.path().join("finished");
    let started = Instant::now();
    let mut command = Command::new("/bin/sh");
    command
        .args(["-c", "( /bin/sleep 0.5; touch \"$MARK\" ) & exit 0"])
        .env("MARK", &mark);
    let output = gpu_run::run_to_end(&mut command)?;
    let elapsed = started.elapsed();
    assert_eq!(output.status.code(), Some(0));
    assert!(
        mark.exists(),
        "the group member was killed before it finished"
    );
    assert!(
        elapsed < gpu_run::GROUP_EXIT_GRACE,
        "the run waited {:.1} s instead of ending with its last member",
        elapsed.as_secs_f64()
    );
    Ok(())
}

/// The X server files in `/tmp` left without a live owner: a `/tmp/.X<n>-lock` whose PID no
/// longer runs, or a socket `/tmp/.X11-unix/X<n>` with no lock, among those not in `before`.
fn orphaned_x_files(before: &[String]) -> Vec<String> {
    let mut orphans = Vec::new();
    for name in x_sockets() {
        if before.contains(&name) {
            continue;
        }
        let lock = format!("/tmp/.{name}-lock");
        let owner = std::fs::read_to_string(&lock)
            .ok()
            .and_then(|pid| pid.trim().parse::<u32>().ok());
        let live = owner.is_some_and(|pid| Path::new(&format!("/proc/{pid}")).exists());
        if !live {
            orphans.push(format!("/tmp/.X11-unix/{name} (lock {lock}: {owner:?})"));
        }
    }
    let Ok(entries) = std::fs::read_dir("/tmp") else {
        return orphans;
    };
    for entry in entries.filter_map(Result::ok) {
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        let Some(display) = name
            .strip_prefix(".X")
            .and_then(|rest| rest.strip_suffix("-lock"))
        else {
            continue;
        };
        if before.contains(&format!("X{display}")) {
            continue;
        }
        let owner = std::fs::read_to_string(entry.path())
            .ok()
            .and_then(|pid| pid.trim().parse::<u32>().ok());
        if !owner.is_some_and(|pid| Path::new(&format!("/proc/{pid}")).exists()) {
            orphans.push(format!("/tmp/{name}: {owner:?}"));
        }
    }
    orphans
}

/// The display numbers' names (`X<n>`) with a lock file or a socket in `/tmp` now.
fn x_displays() -> Vec<String> {
    let mut names = x_sockets();
    if let Ok(entries) = std::fs::read_dir("/tmp") {
        for entry in entries.filter_map(Result::ok) {
            if let Some(display) = entry
                .file_name()
                .to_str()
                .and_then(|name| name.strip_prefix(".X"))
                .and_then(|rest| rest.strip_suffix("-lock"))
            {
                names.push(format!("X{display}"));
            }
        }
    }
    names
}

/// Re-review item 1: a run under `xvfb-run` leaves no Xvfb lock file or socket behind, because
/// the harness gives Xvfb its grace to clean up before it kills the group. Runs on the selected
/// driver with the display forced to Xvfb; the program renders nothing, so the run fails on its
/// missing adapter line, after the display is gone.
#[test]
fn an_xvfb_run_leaves_no_x_server_files() {
    if gpu_run::gpu_tests_opted_out() {
        return;
    }
    let before = x_displays();
    let command = gpu_run::virtual_gpu_command_with(
        Path::new("/bin/true"),
        None,
        DisplayRequest::Xvfb,
        GpuUse::Correctness,
    );
    assert!(
        command.display_name().starts_with("xvfb"),
        "{}",
        command.display_name()
    );
    let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        command.run("xvfb leftover probe")
    }));
    let Err(payload) = caught else {
        panic!("a program that renders nothing must fail the adapter check");
    };
    let message = panic_text(payload.as_ref());
    assert!(message.contains("no AdapterInfo line"), "{message}");
    let orphans = orphaned_x_files(&before);
    assert!(orphans.is_empty(), "the Xvfb run left {orphans:?}");
}

/// Review item 4: a session directory left by an earlier run, whose `status` says 0, cannot pass
/// a failed run. The run refuses before the lock and the stale file stays untouched.
#[test]
fn a_stale_session_directory_is_refused() -> Result<(), Box<dyn std::error::Error>> {
    if gpu_run::gpu_tests_opted_out() || !kwin_is_selected("a_stale_session_directory_is_refused") {
        return Ok(());
    }
    let directory = tempfile::tempdir()?;
    let program = script(directory.path(), "exit3.sh", "exit 3")?;
    let command =
        gpu_run::virtual_gpu_command_with(&program, None, DisplayRequest::Kwin, GpuUse::Physical);
    let (_, session_directory) = command
        .kwin_session_paths()
        .ok_or("a KWin command has a KWin session")?;
    std::fs::create_dir(&session_directory)?;
    let stale = session_directory.join("status");
    std::fs::write(&stale, "0\n")?;
    let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        command.run("stale session probe")
    }));
    let still_there = std::fs::read_to_string(&stale);
    std::fs::remove_dir_all(&session_directory)?;
    let Err(payload) = caught else {
        panic!("a stale session directory must refuse the run");
    };
    let message = panic_text(payload.as_ref());
    assert!(
        message.contains("cannot write the KWin session files"),
        "{message}"
    );
    assert_eq!(still_there?, "0\n", "the stale file is left as it was");
    Ok(())
}

/// T-5: the ledger line names the display; a lock self-test has none.
#[test]
fn the_ledger_line_names_the_display() -> Result<(), Box<dyn std::error::Error>> {
    let directory = tempfile::tempdir()?;
    let lock = directory.path().join("gpu.lock");
    let mut command = GpuCommand::lock_probe(Path::new("/bin/sh"), &lock, Duration::from_secs(5));
    command.args(["-c", "true"]);
    assert_eq!(command.display_name(), "none");
    let run = command.run("display probe");
    assert!(
        run.ledger
            .starts_with("label=display probe\tdriver=none\tdisplay=none\tlock=private lock\t"),
        "{}",
        run.ledger
    );
    assert!(run.ledger.ends_with('\n'));
    Ok(())
}

/// T-5: an offscreen child logs no window, so its timeline has no app-build phase and that time
/// counts toward "startup and frames".
#[test]
fn an_offscreen_timeline_has_no_window_phase() {
    let spawned = gpu_run::log_record_time("2026-11-17T10:00:00.000000Z").expect("spawn time");
    let log = "2026-11-17T10:00:01.000000Z INFO bevy_diagnostic: SystemInfo { os: \"Linux\" }\n\
               2026-11-17T10:00:03.000000Z INFO bevy_render::renderer: AdapterInfo { name: \"AMD\" }\n\
               2026-11-17T10:00:09.500000Z INFO client::effects: effect lab done\n";
    let timeline = gpu_run::ChildTimeline::read(log, spawned, Duration::from_secs(10));
    assert_eq!(
        timeline.phases,
        [
            ("launch", Duration::from_secs(1)),
            ("render device", Duration::from_secs(2)),
            ("startup and frames", Duration::from_millis(6_500)),
            ("after the last log record", Duration::from_millis(500)),
        ]
    );
}
