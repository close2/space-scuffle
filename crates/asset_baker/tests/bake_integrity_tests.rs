//! Tests that a baked atlas truthfully represents its sources.
//!
//! The fixture clip's brightness rises with time, so a baked frame's brightness shows which
//! moment of the clip it came from. All output goes to temporary directories. Tests that need
//! a runtime asset bundle build a fake one, so the real `assets/` directory is never written.

#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

use asset_baker::media::{require_action, MediaLoadError};
use image::GenericImageView;
use asset_baker::{
    bake_custom_video, bake_multi_action_videos, bake_multi_action_videos_with_states,
    ensure_outside_runtime_assets, generate_all_procedural_atlases, generate_procedural_atlas,
    ActionSlice, BakerError, FlipbookAtlasMeta,
};
use sim_types::enums::AnimState;
use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

/// The shipped unit catalog; the baker itself loads it from disk at run time.
fn catalog() -> sim_core::UnitCatalog {
    sim_fixtures::shipped_catalogs().units
}

/// The shipped asset bundle, passed to the CLI explicitly.
fn shipped_assets() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets")
}

mod common;

/// Mean red-channel value of one frame of a vertical strip.
fn frame_brightness(strip: &image::RgbaImage, frame_size: u32, frame: u32) -> f64 {
    let top = frame * frame_size;
    let mut total = 0.0;
    for y in top..top + frame_size {
        for x in 0..frame_size {
            total += f64::from(strip.get_pixel(x, y)[0]);
        }
    }
    total / f64::from(frame_size * frame_size)
}

/// Asserts that a slice runs from the dark start of the clip to its bright end, in order.
fn assert_slice_spans_whole_clip(strip: &image::RgbaImage, size: u32, slice: &ActionSlice) {
    let brightness: Vec<f64> = (slice.start_frame..slice.start_frame + slice.frame_count)
        .map(|frame| frame_brightness(strip, size, frame))
        .collect();
    let first = brightness[0];
    let last = brightness[brightness.len() - 1];
    assert!(first < 40.0, "slice must start at the clip start: {first}");
    assert!(
        last > 200.0,
        "slice must reach the clip end: {brightness:?}"
    );
    assert!(
        brightness.windows(2).all(|pair| pair[1] > pair[0] - 3.0),
        "frames must stay in temporal order: {brightness:?}"
    );
}

fn action_keys(meta: &FlipbookAtlasMeta) -> BTreeSet<AnimState> {
    meta.actions.keys().copied().collect()
}

#[test]
fn b6_default_bake_settings_keep_the_whole_of_every_clip() {
    let clip = common::fixture_clip();
    let dir = tempfile::tempdir().expect("tempdir");
    let clips = [
        (AnimState::Idle, clip.as_path()),
        (AnimState::Walk, clip.as_path()),
        (AnimState::Attack, clip.as_path()),
    ];

    let meta = bake_multi_action_videos_with_states("subject", &clips, dir.path(), 512, 15)
        .expect("bake at CLI defaults");

    assert!(meta.total_frames * 512 <= 16384);
    let strip = image::open(dir.path().join("subject.png"))
        .expect("strip")
        .to_rgba8();
    for slice in meta.actions.values() {
        assert_slice_spans_whole_clip(&strip, 512, slice);
    }
}

#[test]
fn b6_single_clip_bake_keeps_the_whole_clip() {
    let clip = common::fixture_clip();
    let dir = tempfile::tempdir().expect("tempdir");

    let meta = bake_custom_video(&clip, dir.path(), "subject", 512, 15).expect("bake");

    assert_eq!(meta.total_frames, 32, "16384 / 512");
    let strip = image::open(dir.path().join("subject.png"))
        .expect("strip")
        .to_rgba8();
    assert_slice_spans_whole_clip(&strip, 512, &meta.actions[&AnimState::Idle]);
}

#[test]
fn b6_a_clip_within_budget_keeps_every_frame() {
    let clip = common::fixture_clip();
    let dir = tempfile::tempdir().expect("tempdir");

    let meta = bake_multi_action_videos_with_states(
        "subject",
        &[(AnimState::Idle, clip.as_path())],
        dir.path(),
        64,
        5,
    )
    .expect("bake");

    assert_eq!(meta.total_frames, 20, "4 seconds at 5 fps");
}

#[test]
fn b7_only_supplied_clips_become_actions() {
    let clip = common::fixture_clip();
    let dir = tempfile::tempdir().expect("tempdir");
    let clips = [
        (AnimState::Idle, clip.as_path()),
        (AnimState::Attack, clip.as_path()),
    ];

    let meta =
        bake_multi_action_videos_with_states("subject", &clips, dir.path(), 64, 5).expect("bake");

    assert_eq!(
        action_keys(&meta),
        BTreeSet::from([AnimState::Idle, AnimState::Attack])
    );
    let on_disk = FlipbookAtlasMeta::load_from_ron(&dir.path().join("subject.flipbook.ron"))
        .expect("manifest");
    assert_eq!(action_keys(&on_disk), action_keys(&meta));
}

#[test]
fn b7_require_action_detects_an_action_that_was_never_supplied() {
    let clip = common::fixture_clip();
    let dir = tempfile::tempdir().expect("tempdir");

    let meta = bake_multi_action_videos_with_states(
        "subject",
        &[(AnimState::Idle, clip.as_path())],
        dir.path(),
        64,
        5,
    )
    .expect("bake");

    assert!(require_action(&meta, dir.path(), AnimState::Idle).is_ok());
    for missing in [
        AnimState::Walk,
        AnimState::Attack,
        AnimState::Cast,
        AnimState::Die,
        AnimState::Constructing,
    ] {
        assert!(
            matches!(
                require_action(&meta, dir.path(), missing),
                Err(MediaLoadError::MissingAction { .. })
            ),
            "{missing:?} must be reported missing"
        );
    }
}

#[test]
fn b7_a_single_video_bake_is_labelled_idle_only() {
    let clip = common::fixture_clip();
    let dir = tempfile::tempdir().expect("tempdir");

    let meta = bake_custom_video(&clip, dir.path(), "subject", 64, 5).expect("bake");

    assert_eq!(action_keys(&meta), BTreeSet::from([AnimState::Idle]));
}

#[test]
fn b7_surplus_clips_are_refused_rather_than_overwriting_idle() {
    let clip = common::fixture_clip();
    let dir = tempfile::tempdir().expect("tempdir");
    let paths = [clip.as_path(); 5];

    let result = bake_multi_action_videos("subject", &paths, dir.path(), 64, 5);

    assert!(
        matches!(result, Err(BakerError::ValidationFailed { .. })),
        "{result:?}"
    );
}

/// Creates a directory with the marker of a real runtime asset bundle, and a piece of art.
fn fake_runtime_bundle(root: &Path) -> std::path::PathBuf {
    let bundle = root.join("assets");
    std::fs::create_dir_all(bundle.join("catalog")).expect("catalog dir");
    std::fs::create_dir_all(bundle.join("textures")).expect("textures dir");
    std::fs::write(bundle.join("catalog/units.ron"), "marker").expect("marker");
    bundle
}

fn baker() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_asset_baker"));
    command.arg("--assets").arg(shipped_assets());
    command
}

#[test]
fn b8_procedural_names_must_be_exact_catalog_slugs() {
    let catalog = catalog();
    let unit = asset_baker::default_unit_archetypes(&catalog)
        .into_iter()
        .next()
        .expect("catalog has units");
    assert_eq!(
        generate_procedural_atlas(&catalog, &unit, None, None)
            .expect("exact slug")
            .meta
            .name,
        unit
    );

    for near_match in [
        "SiegeTank",
        "command-dome",
        "Railgun-Crawler",
        "worker",
        "bot",
        unit.to_uppercase().as_str(),
    ] {
        assert!(
            matches!(
                generate_procedural_atlas(&catalog, near_match, None, None),
                Err(BakerError::UnknownArchetype { .. })
            ),
            "{near_match:?} must not resolve to some other unit's art"
        );
    }
}

#[test]
fn b8_cli_refuses_to_write_into_a_runtime_bundle() {
    let dir = tempfile::tempdir().expect("tempdir");
    let bundle = fake_runtime_bundle(dir.path());
    let unit = &asset_baker::default_unit_archetypes(&catalog())[0];

    let output = baker()
        .current_dir(dir.path())
        .args(["procedural", "--size", "8", "--archetype", unit])
        .arg("--output-dir")
        .arg(bundle.join("textures"))
        .output()
        .expect("run baker");

    assert!(!output.status.success());
    assert_eq!(
        std::fs::read_dir(bundle.join("textures"))
            .expect("textures")
            .count(),
        0,
        "nothing may be written"
    );
}

#[test]
fn b8_cli_has_no_default_output_directory() {
    let dir = tempfile::tempdir().expect("tempdir");
    let bundle = fake_runtime_bundle(dir.path());
    let unit = &asset_baker::default_unit_archetypes(&catalog())[0];

    // The working directory holds a fake bundle, in case the old default is ever restored.
    let output = baker()
        .current_dir(dir.path())
        .args(["procedural", "--size", "8", "--archetype", unit])
        .output()
        .expect("run baker");

    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("--output-dir"),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        std::fs::read_dir(bundle.join("textures"))
            .expect("textures")
            .count(),
        0
    );
}

#[test]
fn b8_cli_writes_fixture_output_outside_a_bundle() {
    let dir = tempfile::tempdir().expect("tempdir");
    let output_dir = dir.path().join("fixtures");
    let unit = &asset_baker::default_unit_archetypes(&catalog())[0];

    let output = baker()
        .current_dir(dir.path())
        .args(["procedural", "--size", "8", "--archetype", unit])
        .arg("--output-dir")
        .arg(&output_dir)
        .output()
        .expect("run baker");

    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output_dir.join(format!("{unit}.png")).is_file());
}

#[test]
fn b8_library_refuses_to_write_into_a_runtime_bundle() {
    let dir = tempfile::tempdir().expect("tempdir");
    let bundle = fake_runtime_bundle(dir.path());

    let result =
        generate_all_procedural_atlases(&catalog(), &bundle.join("textures/new_subdirectory"));

    assert!(
        matches!(result, Err(BakerError::RuntimePathRefused { .. })),
        "{result:?}"
    );
    assert!(!bundle.join("textures/new_subdirectory").exists());
}

#[test]
fn b8_the_real_asset_bundle_is_recognised() {
    let textures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/textures");

    let result = ensure_outside_runtime_assets(&textures);

    assert!(
        matches!(result, Err(BakerError::RuntimePathRefused { .. })),
        "{result:?}"
    );
}

#[test]
fn b8_parent_components_cannot_disguise_a_bundle() {
    let dir = tempfile::tempdir().expect("tempdir");
    let bundle = fake_runtime_bundle(dir.path());
    let disguised = dir.path().join("missing/../assets/textures/new");

    let result = ensure_outside_runtime_assets(&disguised);

    assert!(
        matches!(result, Err(BakerError::RuntimePathRefused { .. })),
        "{result:?}"
    );
    assert!(bundle.join("catalog/units.ron").is_file());
}

#[cfg(unix)]
#[test]
fn b8_a_symbolic_link_cannot_lead_into_a_bundle() {
    let dir = tempfile::tempdir().expect("tempdir");
    let bundle = fake_runtime_bundle(dir.path());
    let link = dir.path().join("innocent");
    std::os::unix::fs::symlink(bundle.join("textures"), &link).expect("symlink");

    let result = ensure_outside_runtime_assets(&link.join("new"));

    assert!(
        matches!(result, Err(BakerError::RuntimePathRefused { .. })),
        "{result:?}"
    );
}

#[test]
fn b8_a_directory_merely_named_assets_is_allowed() {
    let dir = tempfile::tempdir().expect("tempdir");
    let not_a_bundle = dir.path().join("assets/textures");

    ensure_outside_runtime_assets(&not_a_bundle).expect("no bundle marker here");
}

// --- Seam repair leaves other states alone (plan `2026-11-04-veo-seamless-loops.md`, WP2) ----

/// The frames the bake kept for a 256 px centre crop before seam repair existed, rebuilt here
/// from `FFmpeg`'s output with the filter and sampling of that bake: the literal crop filter, and
/// `budget` frames spread from the first to the last.
fn frames_as_baked_before_seam_repair(clip: &Path, budget: usize) -> Vec<image::RgbaImage> {
    let dir = tempfile::tempdir().expect("tempdir");
    let status = Command::new("/usr/bin/ffmpeg")
        .args(["-v", "error", "-y", "-i"])
        .arg(clip)
        .args(["-vf", "crop=min(iw\\,ih):min(iw\\,ih),scale=256:256,fps=15"])
        .arg(dir.path().join("frame_%05d.png"))
        .status()
        .expect("ffmpeg runs");
    assert!(status.success());
    let mut paths: Vec<_> = std::fs::read_dir(dir.path())
        .expect("frames")
        .map(|entry| entry.expect("entry").path())
        .collect();
    paths.sort();
    assert!(paths.len() > budget, "the fixture must be sampled");
    (0..budget)
        .map(|i| i * (paths.len() - 1) / (budget - 1))
        .map(|index| image::open(&paths[index]).expect("frame").to_rgba8())
        .collect()
}

fn strip_frames(strip: &image::RgbaImage, slice: &ActionSlice) -> Vec<image::RgbaImage> {
    (slice.start_frame..slice.start_frame + slice.frame_count)
        .map(|frame| image::imageops::crop_imm(strip, 0, frame * 256, 256, 256).to_image())
        .collect()
}

#[test]
fn states_without_a_seam_bake_byte_for_byte_as_before() {
    use asset_baker::ffmpeg_importer::bake_repaired_action_videos;
    use asset_baker::loop_metrics::SeamRepair;
    use asset_baker::{BakeFraming, FrameSpec};

    let clip = common::fixture_clip();
    let states = [
        AnimState::Idle,
        AnimState::Walk,
        AnimState::Attack,
        AnimState::Die,
    ];
    let clips: Vec<(AnimState, &Path)> = states.iter().map(|s| (*s, clip.as_path())).collect();
    let spec = FrameSpec {
        size: 256,
        fps: 15,
        framing: BakeFraming::CenterCrop,
    };
    // 16384 px / 256 px / 4 states: 16 frames each, sampled from the fixture's 60.
    let before = frames_as_baked_before_seam_repair(&clip, 16);
    let seams = std::collections::BTreeMap::from([(
        AnimState::Idle,
        SeamRepair {
            scale_lock: false,
            crossfade_frames: 2,
        },
    )]);
    let out = tempfile::tempdir().expect("tempdir");
    let bake = bake_repaired_action_videos("seam_neighbours", &clips, out.path(), spec, &seams)
        .expect("bake");
    let strip = image::open(out.path().join("seam_neighbours.png"))
        .expect("atlas")
        .to_rgba8();
    for state in [AnimState::Walk, AnimState::Attack, AnimState::Die] {
        let slice = &bake.meta.actions[&state];
        assert_eq!(strip_frames(&strip, slice), before, "{state:?} changed");
        assert!(bake.seam[&state].is_none());
    }
    let idle = &bake.meta.actions[&AnimState::Idle];
    assert_ne!(strip_frames(&strip, idle), before, "Idle is loop-sampled");
    assert!(bake.seam[&AnimState::Idle].is_some());
}

// --- Clip duration in the manifest (plan `2026-11-04-battle-flipbook-animation.md`, WP3) -----

/// Length of the committed fixture clip in milliseconds.
const FIXTURE_MS: u32 = 4000;

/// One frame of the fixture's own 15 fps source, in milliseconds, rounded up.
const SOURCE_FRAME_MS: u32 = 67;

fn assert_fixture_length(state: AnimState, duration_ms: Option<u32>) {
    let duration = duration_ms.unwrap_or_else(|| panic!("{state:?} has no duration"));
    assert!(
        duration.abs_diff(FIXTURE_MS) <= SOURCE_FRAME_MS,
        "{state:?} lasts {duration} ms, the clip {FIXTURE_MS} ms"
    );
}

#[test]
fn held_and_loop_sampled_slices_record_the_clip_length() {
    use asset_baker::ffmpeg_importer::bake_repaired_action_videos;
    use asset_baker::loop_metrics::SeamRepair;
    use asset_baker::{BakeFraming, FrameSpec};

    let clip = common::fixture_clip();
    let clips = [
        (AnimState::Idle, clip.as_path()),
        (AnimState::Walk, clip.as_path()),
        (AnimState::Attack, clip.as_path()),
    ];
    let seams = std::collections::BTreeMap::from([(
        AnimState::Idle,
        SeamRepair {
            scale_lock: false,
            crossfade_frames: 0,
        },
    )]);
    // 512 px frames: 16384 / 512 / 3 = 10 frames of the 60 the fixture decodes to, the
    // sampling of today's Veo clips, so frame_count / fps would claim 0.67 s.
    let spec = FrameSpec {
        size: 512,
        fps: 15,
        framing: BakeFraming::CenterCrop,
    };
    let out = tempfile::tempdir().expect("tempdir");
    let bake =
        bake_repaired_action_videos("timed", &clips, out.path(), spec, &seams).expect("bake");
    assert!(
        bake.seam[&AnimState::Idle].is_some(),
        "Idle is loop-sampled"
    );
    assert!(
        bake.seam[&AnimState::Walk].is_none(),
        "Walk is held-sampled"
    );
    for (state, slice) in &bake.meta.actions {
        assert_eq!(slice.frame_count, 10, "{state:?}");
        assert_fixture_length(*state, slice.duration_ms);
    }
    let written = FlipbookAtlasMeta::load_from_ron(&out.path().join("timed.flipbook.ron"))
        .expect("written manifest");
    assert_eq!(written, bake.meta, "the duration is written to disk");
}

#[test]
fn a_clip_within_budget_records_its_length_at_any_decode_rate() {
    let clip = common::fixture_clip();
    let dir = tempfile::tempdir().expect("tempdir");
    let meta = bake_multi_action_videos_with_states(
        "subject",
        &[(AnimState::Constructing, clip.as_path())],
        dir.path(),
        64,
        5,
    )
    .expect("bake");
    let slice = &meta.actions[&AnimState::Constructing];
    assert_eq!(slice.frame_count, 20, "4 seconds at 5 fps");
    assert_eq!(slice.duration_ms, Some(FIXTURE_MS), "20 frames at 5 fps");
}

#[test]
fn a_single_clip_bake_records_the_clip_length() {
    let clip = common::fixture_clip();
    let dir = tempfile::tempdir().expect("tempdir");
    let meta = bake_custom_video(&clip, dir.path(), "subject", 512, 15).expect("bake");
    assert_fixture_length(AnimState::Idle, meta.actions[&AnimState::Idle].duration_ms);
}

#[test]
fn a_still_image_bake_records_no_duration() {
    let dir = tempfile::tempdir().expect("tempdir");
    let still = dir.path().join("still.png");
    image::RgbaImage::from_pixel(96, 64, image::Rgba([90, 140, 200, 255]))
        .save(&still)
        .expect("still image");
    let out = dir.path().join("out");
    let meta = bake_multi_action_videos_with_states(
        "still",
        &[(AnimState::Idle, still.as_path())],
        &out,
        64,
        15,
    )
    .expect("bake");
    let slice = &meta.actions[&AnimState::Idle];
    assert_eq!(slice.frame_count, 1, "a still decodes to one frame");
    assert_eq!(slice.duration_ms, None, "a still has no length to play at");
}

/// The shipped media ledger, which every generated effect source must cite.
fn shipped_ledger() -> Vec<asset_baker::ledger::NumberedRecord> {
    asset_baker::ledger::read_ledger_numbered(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/evidence/veo/ledger.jsonl"),
    )
    .expect("the shipped ledger reads")
}

/// Every file under `dir`, relative to it, recursively.
fn files_under(dir: &Path) -> Vec<String> {
    let mut found = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return found;
    };
    for entry in entries.map(|e| e.expect("entry")) {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        if path.is_dir() {
            found.extend(
                files_under(&path)
                    .into_iter()
                    .map(|f| format!("{name}/{f}")),
            );
        } else {
            found.push(name);
        }
    }
    found.sort();
    found
}

/// Effect plan §6.4: every file under `assets/effects/` belongs to a texture set whose every
/// element has a real origin (a ledger line of the shipped ledger, or authored parameters that
/// regenerate it), and whose recorded hashes match. Nothing else may live there.
#[test]
fn every_shipped_effect_texture_has_a_verified_origin() {
    use asset_baker::effects::texture_set::{list_sets, owned_files, verify_set};
    let effects = shipped_assets().join("effects");
    let ledger = shipped_ledger();
    let mut owned = BTreeSet::new();
    for set in list_sets(&effects).expect("list") {
        let problems = verify_set(&effects, &set, &ledger);
        assert!(problems.is_empty(), "effect set '{set}': {problems:?}");
        owned.extend(owned_files(&effects, &set).expect("owned files"));
    }
    let strays: Vec<String> = files_under(&effects)
        .into_iter()
        .filter(|file| !owned.contains(file))
        .collect();
    assert!(
        strays.is_empty(),
        "files under assets/effects/ that belong to no verified set: {strays:?}"
    );
}

/// Effect plan §6.4: a procedural fixture can never be written under `assets/effects/`, the
/// shipped bundle's or any other bundle's.
#[test]
fn procedural_output_is_refused_under_an_effects_directory() {
    let dir = tempfile::tempdir().expect("tempdir");
    let bundle = fake_runtime_bundle(dir.path());
    for target in [bundle.join("effects"), shipped_assets().join("effects")] {
        assert!(
            matches!(
                ensure_outside_runtime_assets(&target),
                Err(BakerError::RuntimePathRefused { .. })
            ),
            "{}",
            target.display()
        );
    }
    let unit = &asset_baker::default_unit_archetypes(&catalog())[0];
    let output = baker()
        .current_dir(dir.path())
        .args(["procedural", "--size", "8", "--archetype", unit])
        .arg("--output-dir")
        .arg(bundle.join("effects"))
        .output()
        .expect("run baker");
    assert!(!output.status.success());
    assert!(!bundle.join("effects").exists(), "nothing may be written");
}

// --- Baked studio-backdrop mattes on shipped atlases (plan 2026-11-28-natural-soap-film-glass, B-8..B-10) ---

/// Loads every `*.provenance.ron` in `assets/textures/`, sorted by atlas name.
fn shipped_provenances(textures_dir: &Path) -> Vec<asset_baker::provenance::MediaProvenance> {
    let mut paths: Vec<_> = std::fs::read_dir(textures_dir)
        .expect("textures dir")
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.ends_with(".provenance.ron"))
        })
        .collect();
    paths.sort();
    assert!(!paths.is_empty(), "shipped bundle must have provenance files");
    paths
        .into_iter()
        .map(|path| asset_baker::provenance::MediaProvenance::load(&path).expect("load provenance"))
        .collect()
}

/// Ordered slices `(label, is_looping, StateProvenance)` of one provenance record.
fn provenance_slices(
    prov: &asset_baker::provenance::MediaProvenance,
) -> Vec<(String, bool, &asset_baker::provenance::StateProvenance)> {
    prov.states
        .iter()
        .map(|(state, rec)| {
            (
                format!("{} {state:?}", prov.name),
                asset_baker::prompts::atlas_loops(*state),
                rec,
            )
        })
        .chain(
            prov.morphs
                .iter()
                .map(|(morph, rec)| (format!("{} {}", prov.name, morph.stem()), false, rec)),
        )
        .collect()
}

/// Crops `frame_count` frames starting at `start_frame` from a vertical strip `strip`.
fn slice_frames(
    strip: &image::RgbaImage,
    frame_size: u32,
    start_frame: u32,
    frame_count: u32,
) -> Vec<image::SubImage<&image::RgbaImage>> {
    (start_frame..start_frame + frame_count)
        .map(|f| image::imageops::crop_imm(strip, 0, f * frame_size, frame_size, frame_size))
        .collect()
}

/// Converts a flat pixel index in a `size`-wide image into `(x, y)` `u32` coordinates.
fn idx_to_xy(idx: usize, size: u32) -> (u32, u32) {
    let side = usize::try_from(size).expect("frame side fits usize");
    (
        u32::try_from(idx % side).expect("x fits u32"),
        u32::try_from(idx / side).expect("y fits u32"),
    )
}

/// 4-connected BFS from the frame edges over pixels with `α < 255`.
/// Returns a mask of pixels NOT reachable (i.e. inside or on the unit's outer opaque contour).
fn enclosed_contour_mask(frame: &image::SubImage<&image::RgbaImage>) -> Vec<bool> {
    use std::collections::VecDeque;
    let width = frame.width() as usize;
    let height = frame.height() as usize;
    let mut visited = vec![false; width * height];
    let mut queue = VecDeque::new();
    let alpha_at = |px: usize, py: usize| {
        frame.get_pixel(
            u32::try_from(px).expect("x fits u32"),
            u32::try_from(py).expect("y fits u32"),
        )[3]
    };

    for px in 0..width {
        if alpha_at(px, 0) < 255 && !visited[px] {
            visited[px] = true;
            queue.push_back(px);
        }
        if height > 1 && alpha_at(px, height - 1) < 255 && !visited[(height - 1) * width + px] {
            visited[(height - 1) * width + px] = true;
            queue.push_back((height - 1) * width + px);
        }
    }
    for py in 1..height.saturating_sub(1) {
        if alpha_at(0, py) < 255 && !visited[py * width] {
            visited[py * width] = true;
            queue.push_back(py * width);
        }
        if width > 1 && alpha_at(width - 1, py) < 255 && !visited[py * width + width - 1] {
            visited[py * width + width - 1] = true;
            queue.push_back(py * width + width - 1);
        }
    }
    while let Some(idx) = queue.pop_front() {
        let px = idx % width;
        let py = idx / width;
        for (nx, ny) in [
            px.checked_sub(1).map(|nx| (nx, py)),
            (px + 1 < width).then(|| (px + 1, py)),
            py.checked_sub(1).map(|ny| (px, ny)),
            (py + 1 < height).then(|| (px, py + 1)),
        ]
        .into_iter()
        .flatten()
        {
            let n_idx = ny * width + nx;
            if !visited[n_idx] && alpha_at(nx, ny) < 255 {
                visited[n_idx] = true;
                queue.push_back(n_idx);
            }
        }
    }
    visited.into_iter().map(|v| !v).collect()
}

fn verify_skipped_frame(label: &str, frame_idx: usize, frame: &image::SubImage<&image::RgbaImage>) {
    let size = frame.width();
    for py in 0..size {
        for px in 0..size {
            assert_eq!(
                frame.get_pixel(px, py)[3],
                255,
                "{label} frame {frame_idx}: skipped state must be opaque at ({px},{py})"
            );
        }
    }
}

fn verify_matted_frame(
    label: &str,
    frame_idx: usize,
    frame: &image::SubImage<&image::RgbaImage>,
    band: u32,
) {
    let size = frame.width();
    let mut border_total = 0_usize;
    let mut border_zero = 0_usize;
    for py in 0..size {
        for px in 0..size {
            if px < band || px >= size - band || py < band || py >= size - band {
                border_total += 1;
                if frame.get_pixel(px, py)[3] == 0 {
                    border_zero += 1;
                }
            }
        }
    }
    assert!(
        border_zero * 2 > border_total,
        "{label} frame {frame_idx}: border α==0 {border_zero}/{border_total} must exceed 50%"
    );

    let inside = enclosed_contour_mask(frame);
    let mut inside_total = 0_usize;
    let mut inside_opaque = 0_usize;
    for (idx, &is_in) in inside.iter().enumerate() {
        if is_in {
            inside_total += 1;
            let (px, py) = idx_to_xy(idx, size);
            if frame.get_pixel(px, py)[3] == 255 {
                inside_opaque += 1;
            }
        }
    }
    assert!(
        inside_total > 0 && inside_opaque * 2 > inside_total,
        "{label} frame {frame_idx}: contour interior α==255 {inside_opaque}/{inside_total} must exceed 50%"
    );
}

/// B-8: every provenance-backed atlas matches its hashes and `media_style.ron` matte params hash,
/// matted states have `α == 0` over most of their border band and `α == 255` over most of their
/// contour interior, and skipped states remain fully opaque (`α == 255`).
#[test]
fn b8_shipped_provenance_and_mattes_match_atlases_and_style() {
    use asset_baker::framing::BAND_DIVISOR;
    use asset_baker::ledger::sha256_file;
    use asset_baker::matte::MatteOutcome;
    use asset_baker::MediaStyle;

    let assets = shipped_assets();
    let textures = assets.join("textures");
    let style = MediaStyle::load(&assets).expect("shipped media_style.ron");
    let expected_params_sha = style.matte.params_sha256().expect("matte params sha256");

    let provenances = shipped_provenances(&textures);
    let mut matted_count = 0_usize;
    let mut skipped_count = 0_usize;

    for prov in &provenances {
        let png_path = textures.join(format!("{}.png", prov.name));
        let manifest_path = textures.join(format!("{}.flipbook.ron", prov.name));
        assert_eq!(
            sha256_file(&png_path).expect("png sha"),
            prov.atlas_sha256,
            "{}: atlas sha mismatch",
            prov.name
        );
        assert_eq!(
            sha256_file(&manifest_path).expect("manifest sha"),
            prov.manifest_sha256,
            "{}: manifest sha mismatch",
            prov.name
        );
        let strip = image::open(&png_path).expect("open atlas").to_rgba8();
        let size = prov.bake.frame_size;
        let band = (size / BAND_DIVISOR).max(1);

        for (label, _, rec) in provenance_slices(prov) {
            let matte = rec
                .matte
                .as_ref()
                .unwrap_or_else(|| panic!("{label}: missing matte provenance record"));
            assert_eq!(
                matte.params_sha256, expected_params_sha,
                "{label}: matte params_sha256 disagrees with media_style.ron"
            );
            let frames = slice_frames(&strip, size, rec.start_frame, rec.frame_count);
            match &matte.outcome {
                MatteOutcome::Skipped { .. } => {
                    skipped_count += 1;
                    for (fi, frame) in frames.iter().enumerate() {
                        verify_skipped_frame(&label, fi, frame);
                    }
                }
                MatteOutcome::Matted { .. } => {
                    matted_count += 1;
                    for (fi, frame) in frames.iter().enumerate() {
                        verify_matted_frame(&label, fi, frame, band);
                    }
                }
            }
        }
    }
    assert!(matted_count > 0, "must verify matted states");
    assert!(skipped_count > 0, "must verify skipped states");
}

/// Median border colour in linear RGB.
fn border_median_linear_rgb(frame: &image::SubImage<&image::RgbaImage>, band: u32) -> [f32; 3] {
    use asset_baker::srgb_to_linear;
    let width = frame.width();
    let height = frame.height();
    let mut chans = [Vec::new(), Vec::new(), Vec::new()];
    for py in 0..height {
        for px in 0..width {
            if px < band || px >= width - band || py < band || py >= height - band {
                let pixel = frame.get_pixel(px, py);
                for ch in 0..3 {
                    chans[ch].push(srgb_to_linear(f32::from(pixel[ch]) / 255.0));
                }
            }
        }
    }
    let mut med = [0.0_f32; 3];
    for ch in 0..3 {
        chans[ch].sort_by(f32::total_cmp);
        let len = chans[ch].len();
        med[ch] = chans[ch][len / 2];
    }
    med
}

/// B-9: for every matted state, the share of backdrop-dark pixels (`d < grow_threshold`) inside
/// the unit's outer contour that have `α < 255` across consecutive frames (filtering transient
/// 1-frame cove pinches from temporal median) is below `0.5%`.
#[test]
fn b9_matted_states_preserve_enclosed_dark_pixels() {
    use asset_baker::framing::BAND_DIVISOR;
    use asset_baker::matte::MatteOutcome;
    use asset_baker::{srgb_to_linear, MediaStyle};

    let assets = shipped_assets();
    let textures = assets.join("textures");
    let style = MediaStyle::load(&assets).expect("shipped media_style.ron");
    let grow_threshold = style.matte.grow_threshold;
    let mut total_dark_opaque = 0_usize;
    let mut worst_ratio = 0.0_f64;

    for prov in &shipped_provenances(&textures) {
        let strip = image::open(textures.join(format!("{}.png", prov.name)))
            .expect("open atlas")
            .to_rgba8();
        let size = prov.bake.frame_size;
        let band = (size / BAND_DIVISOR).max(1);

        for (label, is_looping, rec) in provenance_slices(prov) {
            let Some(matte) = &rec.matte else {
                continue;
            };
            if !matches!(matte.outcome, MatteOutcome::Matted { .. }) {
                continue;
            }
            let frames = slice_frames(&strip, size, rec.start_frame, rec.frame_count);
            let frame_count = frames.len();
            let inside_masks: Vec<Vec<bool>> = frames.iter().map(enclosed_contour_mask).collect();
            let hole_masks: Vec<Vec<bool>> = frames
                .iter()
                .zip(&inside_masks)
                .map(|(frame, inside)| {
                    inside
                        .iter()
                        .enumerate()
                        .map(|(idx, &is_in)| {
                            let (px, py) = idx_to_xy(idx, size);
                            is_in && frame.get_pixel(px, py)[3] < 255
                        })
                        .collect()
                })
                .collect();

            let mut state_dark_inside = 0_u32;
            let mut state_dark_hole = 0_u32;
            for (frame_idx, frame) in frames.iter().enumerate() {
                let prev = if is_looping {
                    (frame_idx + frame_count - 1) % frame_count
                } else {
                    frame_idx.saturating_sub(1)
                };
                let next = if is_looping {
                    (frame_idx + 1) % frame_count
                } else {
                    (frame_idx + 1).min(frame_count - 1)
                };
                let bg = border_median_linear_rgb(frame, band);
                for (idx, &is_in) in inside_masks[frame_idx].iter().enumerate() {
                    if !is_in {
                        continue;
                    }
                    let (px, py) = idx_to_xy(idx, size);
                    let pixel = frame.get_pixel(px, py);
                    let dist = ((srgb_to_linear(f32::from(pixel[0]) / 255.0) - bg[0]).powi(2)
                        + (srgb_to_linear(f32::from(pixel[1]) / 255.0) - bg[1]).powi(2)
                        + (srgb_to_linear(f32::from(pixel[2]) / 255.0) - bg[2]).powi(2))
                    .sqrt();
                    if dist < grow_threshold {
                        state_dark_inside += 1;
                        if pixel[3] == 255 {
                            total_dark_opaque += 1;
                        }
                        if hole_masks[prev][idx]
                            && hole_masks[frame_idx][idx]
                            && hole_masks[next][idx]
                        {
                            state_dark_hole += 1;
                        }
                    }
                }
            }
            if state_dark_inside > 0 {
                let share = f64::from(state_dark_hole) / f64::from(state_dark_inside);
                worst_ratio = worst_ratio.max(share);
                assert!(
                    share < 0.005,
                    "{label}: enclosed dark hole share {:.3}% ({state_dark_hole}/{state_dark_inside}) >= 0.5%",
                    share * 100.0
                );
            }
        }
    }
    assert!(
        total_dark_opaque > 10_000,
        "matted units must preserve dark enclosed regions (got {total_dark_opaque})"
    );
    assert!(worst_ratio < 0.005, "worst enclosed dark hole share: {worst_ratio}");
}

/// Boundary-band mask of `frame`: pixels with `0 < α < 255` or 4-neighbor alpha transition.
fn alpha_boundary_band(frame: &image::SubImage<&image::RgbaImage>) -> Vec<bool> {
    let width = frame.width() as usize;
    let height = frame.height() as usize;
    let mut band = vec![false; width * height];
    let alpha_at = |px: usize, py: usize| {
        frame.get_pixel(
            u32::try_from(px).expect("x fits u32"),
            u32::try_from(py).expect("y fits u32"),
        )[3]
    };
    for py in 0..height {
        for px in 0..width {
            let alpha = alpha_at(px, py);
            let on_edge = (alpha > 0 && alpha < 255)
                || (px > 0 && alpha_at(px - 1, py) != alpha)
                || (px + 1 < width && alpha_at(px + 1, py) != alpha)
                || (py > 0 && alpha_at(px, py - 1) != alpha)
                || (py + 1 < height && alpha_at(px, py + 1) != alpha);
            band[py * width + px] = on_edge;
        }
    }
    band
}

/// B-10: mean `|Δα|` between consecutive frames inside the boundary band across all matted states
/// (wrapping for loops, clamping for non-loops) stays within the measured bound.
///
/// Measured max on the 36 re-baked WP3 atlases (85 matted states/morphs): `67.69 / 255`
/// (`saucer_interceptor Attack`); bound set to `72.0 / 255`.
#[test]
fn b10_matted_states_boundary_flicker_within_measured_bound() {
    use asset_baker::matte::MatteOutcome;

    const MAX_MEAN_BOUNDARY_DELTA_ALPHA: f64 = 72.0;

    let textures = shipped_assets().join("textures");
    let mut measured_max = 0.0_f64;
    let mut worst_label = String::new();

    for prov in &shipped_provenances(&textures) {
        let strip = image::open(textures.join(format!("{}.png", prov.name)))
            .expect("open atlas")
            .to_rgba8();
        let size = prov.bake.frame_size;

        for (label, is_looping, rec) in provenance_slices(prov) {
            let Some(matte) = &rec.matte else {
                continue;
            };
            if !matches!(matte.outcome, MatteOutcome::Matted { .. }) || rec.frame_count <= 1 {
                continue;
            }
            let frames = slice_frames(&strip, size, rec.start_frame, rec.frame_count);
            let bands: Vec<Vec<bool>> = frames.iter().map(alpha_boundary_band).collect();
            let frame_count = frames.len();
            let pair_count = if is_looping { frame_count } else { frame_count - 1 };

            let mut pair_means = Vec::with_capacity(pair_count);
            for frame_idx in 0..pair_count {
                let next_idx = (frame_idx + 1) % frame_count;
                let mut sum = 0_u32;
                let mut count = 0_u32;
                for (idx, (&ba, &bb)) in bands[frame_idx].iter().zip(&bands[next_idx]).enumerate() {
                    if ba || bb {
                        let (px, py) = idx_to_xy(idx, size);
                        let da = frames[frame_idx].get_pixel(px, py)[3]
                            .abs_diff(frames[next_idx].get_pixel(px, py)[3]);
                        sum += u32::from(da);
                        count += 1;
                    }
                }
                if count > 0 {
                    pair_means.push(f64::from(sum) / f64::from(count));
                }
            }
            if !pair_means.is_empty() {
                let pair_len = u32::try_from(pair_means.len()).expect("pair count fits u32");
                let state_mean = pair_means.iter().sum::<f64>() / f64::from(pair_len);
                if state_mean > measured_max {
                    measured_max = state_mean;
                    worst_label = label.clone();
                }
                assert!(
                    state_mean <= MAX_MEAN_BOUNDARY_DELTA_ALPHA,
                    "{label}: mean boundary |Δα| {state_mean:.2} exceeds bound {MAX_MEAN_BOUNDARY_DELTA_ALPHA}"
                );
            }
        }
    }
    assert!(
        measured_max > 0.0,
        "must measure nonzero boundary motion across matted states (worst: {worst_label})"
    );
}
