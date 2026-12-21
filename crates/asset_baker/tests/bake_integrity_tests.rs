//! Tests that a baked atlas truthfully represents its sources.
//!
//! The fixture clip's brightness rises with time, so a baked frame's brightness shows which
//! moment of the clip it came from. All output goes to temporary directories. Tests that need
//! a runtime asset bundle build a fake one, so the real `assets/` directory is never written.

#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

use asset_baker::media::{require_action, MediaLoadError};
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

    let budget = common::shipped_budget();
    let meta =
        bake_multi_action_videos_with_states("subject", &clips, dir.path(), 512, (15, budget))
            .expect("bake at CLI defaults");

    assert!(meta.total_frames as usize <= 3 * budget.frames_per_state(3));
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

    // The layer limit (256, plan 2026-12-16-flipbook-media-memory D-1) no longer binds: the
    // 4 s fixture at 15 fps keeps all 60 frames.
    assert_eq!(meta.total_frames, 60, "4 seconds at 15 fps");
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
        (5, common::shipped_budget()),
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

    let meta = bake_multi_action_videos_with_states(
        "subject",
        &clips,
        dir.path(),
        64,
        (5, common::shipped_budget()),
    )
    .expect("bake");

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
        (5, common::shipped_budget()),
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

    let result = bake_multi_action_videos(
        "subject",
        &paths,
        dir.path(),
        64,
        (5, common::shipped_budget()),
    );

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

/// The frames a 256 px centre crop keeps without a seam repair: the bake's own decode
/// ([`decode_framed_clip`](asset_baker::ffmpeg_importer::decode_framed_clip)), `budget` frames
/// spread from the first to the last. Before the canonical decode (plan
/// `2026-11-30-unit-matte-v2-and-glass-landing`, D-1) this was `FFmpeg`'s literal crop filter; the
/// property tested is the same: a seam on one state leaves the others as an unrepaired bake.
fn frames_as_baked_without_a_seam(clip: &Path, budget: usize) -> Vec<image::RgbaImage> {
    let spec = asset_baker::FrameSpec {
        size: 256,
        fps: 15,
        framing: asset_baker::BakeFraming::CenterCrop,
        budget: asset_baker::frame_budget::AtlasFrameBudget::LAYER_LIMIT_ONLY,
    };
    let framed = asset_baker::ffmpeg_importer::decode_framed_clip(
        Path::new("/usr/bin/ffmpeg"),
        clip,
        spec,
        budget,
        "without a seam",
    )
    .expect("decode");
    assert_eq!(framed.frames.len(), budget, "the fixture must be sampled");
    framed.frames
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
        budget: common::shipped_budget(),
    };
    // The shipped budget for 4 states (plan 2026-12-16-flipbook-media-memory D-6), sampled
    // from the fixture's 60 frames.
    let before = frames_as_baked_without_a_seam(&clip, spec.budget.frames_per_state(4));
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
    // The shipped budget for 3 states (24 of the 60 frames the fixture decodes to, as a bake
    // keeps 24 of a Veo clip's 96), so frame_count / fps would claim 1.6 s.
    let spec = FrameSpec {
        size: 512,
        fps: 15,
        framing: BakeFraming::CenterCrop,
        budget: common::shipped_budget(),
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
        assert_eq!(
            slice.frame_count as usize,
            spec.budget.frames_per_state(3),
            "{state:?}"
        );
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
        (5, common::shipped_budget()),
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
        (15, common::shipped_budget()),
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

/// D-1 and stop rule S-1 (plan `2026-11-30-unit-matte-v2-and-glass-landing.md`, WP-M3): for
/// every shipped atlas whose record holds a canonical decode, a fresh decode of one of its
/// clips on this host matches the recorded `decoded_sha256`; a mismatch names both decoders
/// and is never re-baked over. Records from before the canonical decode (every record on
/// `main` until WP-M4's re-bake) hold no decode: they are listed, never passed silently. An
/// atlas whose every state names its media in the media repository (plan
/// `2026-12-09-grey-backdrop-ml-matting.md` Amendment 7) is decoded by `verify-media` instead,
/// and listed as such. Since the owner removed `assets/videos/` (2026-12-16) no shipped state
/// both holds a decode and names no media; one that did would fail here on its missing clip,
/// never pass.
#[test]
fn one_clip_per_atlas_decodes_to_its_recorded_hash() {
    let textures = shipped_assets().join("textures");
    let mut records: Vec<std::path::PathBuf> = std::fs::read_dir(&textures)
        .expect("textures")
        .map(|entry| entry.expect("entry").path())
        .filter(|path| path.to_string_lossy().ends_with(".provenance.ron"))
        .collect();
    records.sort();
    assert!(
        !records.is_empty(),
        "the shipped bundle has provenance records"
    );
    let (mut verified, mut by_media_verify, mut listed) = (Vec::new(), Vec::new(), Vec::new());
    for path in &records {
        let record = asset_baker::provenance::MediaProvenance::load(path).expect("record loads");
        let mut states = record.states.values().chain(record.morphs.values());
        // A state whose record names its media has no clip in the bundle: its decode is
        // checked by `verify-media` against the pinned media commit (Amendment 7 §A7.5).
        if states.clone().all(|state| state.media.is_some()) {
            by_media_verify.push(record.name.clone());
            continue;
        }
        let decoded = states.find_map(|state| {
            state
                .decode
                .as_ref()
                .filter(|_| state.media.is_none())
                .map(|decode| (state, decode))
        });
        let Some((state, decode)) = decoded else {
            listed.push(record.name.clone());
            continue;
        };
        let clip = shipped_assets().join("videos").join(&state.clip);
        asset_baker::canonical_decode::verify_decoded(
            Path::new(asset_baker::clip_review::DEFAULT_FFMPEG_PATH),
            &clip,
            decode,
        )
        .unwrap_or_else(|error| panic!("{}: {error}", record.name));
        verified.push(record.name.clone());
    }
    println!(
        "S-1: {} atlas(es) re-decoded to their recorded hash; {} decoded by media-verify (every \
         state names its media), listed: {by_media_verify:?}; {} record(s) hold no canonical \
         decode of a clip outside the media repository (baked before WP-M1), listed: {listed:?}",
        verified.len(),
        by_media_verify.len(),
        listed.len()
    );
    assert_eq!(
        verified.len() + by_media_verify.len() + listed.len(),
        records.len()
    );
}

// --- GPU texture files (plan `2026-12-16-flipbook-media-memory.md`, D-1, D-2, D-7, WP1) -----

/// Writes a straight-alpha atlas of `frames` square frames of `size` pixels into `dir` as
/// `<name>.png` and `<name>.flipbook.ron`: a soft disc (Gaussian alpha) whose colour and place
/// change with the frame, generated here (a temporary test fixture, never under `assets/`).
fn write_disc_atlas(dir: &Path, name: &str, size: u32, frames: u32) {
    write_fixture_atlas(dir, name, size, frames, |x, y, frame| {
        let centre = f64::from(size) * (0.4 + 0.2 * f64::from(frame) / f64::from(frames));
        let (dx, dy) = (f64::from(x) - centre, f64::from(y) - f64::from(size) / 2.0);
        let sigma = f64::from(size) / 12.0;
        let byte = |v: f64| {
            let clamped = v.round().clamp(0.0, 255.0);
            (0..=u8::MAX)
                .find(|b| f64::from(*b) >= clamped)
                .unwrap_or(u8::MAX)
        };
        let a = byte(255.0 * (-(dx * dx + dy * dy) / (2.0 * sigma * sigma)).exp());
        let shade = byte(f64::from(x) / f64::from(size) * 200.0);
        let blue = u8::try_from(frame * 40 % 256).unwrap_or(0);
        if a == 0 {
            image::Rgba([0, 0, 0, 0])
        } else {
            image::Rgba([shade, 255 - shade, blue, a])
        }
    });
}

/// Writes an atlas of `frames` square frames of `size` pixels into `dir`: opaque, smooth colour
/// ramps. BC7 keeps it within D-7′; a transparent field would not, since the smallest levels
/// measured hold blocks that mix alpha 0 and 255, which BC7 stores with less colour precision
/// (a temporary test fixture, never under `assets/`).
fn write_slab_atlas(dir: &Path, name: &str, size: u32, frames: u32) {
    write_fixture_atlas(dir, name, size, frames, |x, y, frame| {
        let ramp = |v: u32, scale: u32, base: u32| {
            u8::try_from(base + v * scale / size).unwrap_or(u8::MAX)
        };
        image::Rgba([
            ramp(x, 120, 60),
            ramp(y, 100, 90),
            ramp(frame * size / 8, 40, 80),
            255,
        ])
    });
}

/// Writes an atlas of `frames` square frames of `size` pixels into `dir` as `<name>.png` and
/// `<name>.flipbook.ron`, one looping Idle slice, texel `(x, y)` of frame `f` from
/// `texel(x, y, f)` (a temporary test fixture, never under `assets/`).
fn write_fixture_atlas(
    dir: &Path,
    name: &str,
    size: u32,
    frames: u32,
    texel: impl Fn(u32, u32, u32) -> image::Rgba<u8>,
) {
    use asset_baker::manifest::{ActionSlice, AtlasAlpha, FlipbookLayout};
    let strip = image::RgbaImage::from_fn(size, size * frames, |x, y| texel(x, y % size, y / size));
    strip
        .save(dir.join(format!("{name}.png")))
        .expect("fixture strip");
    let meta = FlipbookAtlasMeta {
        name: name.into(),
        frame_width: size,
        frame_height: size,
        fps: 6,
        total_frames: frames,
        layout: FlipbookLayout::VerticalStrip,
        actions: std::collections::BTreeMap::from([(
            AnimState::Idle,
            ActionSlice {
                start_frame: 0,
                frame_count: frames,
                looping: true,
                hold_last_frame: false,
                duration_ms: None,
            },
        )]),
        damaged: std::collections::BTreeMap::new(),
        morphs: std::collections::BTreeMap::new(),
        alpha: AtlasAlpha::Straight,
    };
    meta.save_to_ron(&dir.join(format!("{name}.flipbook.ron")))
        .expect("fixture manifest");
}

/// Encode options for the tests: two threads, the shipped supercompression, trim margin and
/// layer cap, measuring.
fn gpu_options() -> asset_baker::gpu_texture::EncodeOptions {
    asset_baker::gpu_texture::EncodeOptions::of_budget(
        &common::shipped_budget(),
        std::num::NonZeroUsize::new(2).expect("invariant: 2 is not zero"),
    )
}

/// The shipped default: no identity named for RGBA8 (Amendment 2 §A2.3).
fn bc7_everywhere() -> asset_baker::gpu_texture::GpuFormatPolicy {
    asset_baker::gpu_texture::GpuFormatPolicy::default()
}

/// The owner names `atlases` for RGBA8.
fn owner_names(atlases: &[&str]) -> asset_baker::gpu_texture::GpuFormatPolicy {
    asset_baker::gpu_texture::GpuFormatPolicy {
        rgba8: atlases.iter().map(ToString::to_string).collect(),
    }
}

#[test]
fn the_shipped_frame_budget_keeps_48_frames_with_a_companion_inside_the_cap() {
    let budget = common::shipped_budget();
    assert_eq!(budget.per_slice, 48, "Amendment 2 §A2.1, Q0237 (b)");
    assert_eq!(budget.max_per_atlas, 256);
    // 4 slices and a damaged companion: 5 × 48 = 240 layers.
    assert_eq!(budget.composed_frames_per_state(4, 1), 48);
    assert_eq!(budget.composed_layers(&[192, 48]), Ok(240));
    // The shipped style names no identity for RGBA8.
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let style = asset_baker::prompts::MediaStyle::load(&root).expect("shipped style");
    assert_eq!(style.gpu_format, bc7_everywhere());
}

#[test]
fn encode_gpu_writes_a_bc7_ktx2_keyed_by_the_masters_sha256() {
    use asset_baker::gpu_texture::{self, ktx2_file};
    let dir = tempfile::tempdir().expect("tempdir");
    write_slab_atlas(dir.path(), "disc", 64, 3);
    let policy = bc7_everywhere();
    let outcome =
        gpu_texture::encode_atlas(dir.path(), "disc", gpu_options(), &policy).expect("encode");
    assert_eq!(outcome.layers, 3);
    assert_eq!(
        outcome.format,
        ktx2_file::TextureFormat::Bc7Srgb,
        "{outcome:?}"
    );
    assert_eq!(outcome.fallback, None);
    // Levels 64, 32, 16, 8, 4: 256 + 64 + 16 + 4 + 1 blocks of 16 bytes, 3 layers.
    assert_eq!(outcome.level_bytes, 341 * 16 * 3);
    // An opaque atlas has nothing to trim (WP5's trim: `encode_gpu_trims_an_identity_…`).
    assert_eq!(outcome.trim.width * outcome.trim.height, 64 * 64);
    let checked = gpu_texture::check_atlas(dir.path(), "disc", &policy, true).expect("check");
    let report = checked
        .report
        .expect("measured")
        .perceptual
        .expect("BC7 is measured");
    // Levels 0 to 4 of a 64-px frame, three backdrops each; P3 at its four sizes; one change
    // per frame.
    assert_eq!(
        (
            report.p1.len(),
            report.p2.len(),
            report.p3.len(),
            report.changes.len()
        ),
        (15, 15, 4, 3)
    );
    assert_eq!(report, outcome.perceptual, "encode and check measure alike");

    // The parser and Zstandard decoder Bevy's loader uses read the same file.
    let bytes = std::fs::read(&outcome.path).expect("ktx2");
    let reader = ktx2::Reader::new(&bytes[..]).expect("ktx2 crate parses the file");
    let header = reader.header();
    assert_eq!(header.format, Some(ktx2::Format::BC7_SRGB_BLOCK));
    assert_eq!((header.pixel_width, header.pixel_height), (64, 64));
    assert_eq!((header.layer_count, header.level_count), (3, 5));
    assert_eq!(
        header.supercompression_scheme,
        Some(ktx2::SupercompressionScheme::Zstandard)
    );
    let ours = ktx2_file::read(&bytes).expect("our reader");
    for (level, stored) in reader.levels().enumerate() {
        let mut decoder = ruzstd::StreamingDecoder::new(stored).expect("zstd frame");
        let mut data = Vec::new();
        std::io::Read::read_to_end(&mut decoder, &mut data).expect("zstd data");
        assert_eq!(data, ours.levels[level], "level {level}");
    }
    let descriptor = reader
        .data_format_descriptors()
        .next()
        .expect("one descriptor");
    let basic = ktx2::BasicDataFormatDescriptor::parse(descriptor.data).expect("basic descriptor");
    assert_eq!(basic.color_model, Some(ktx2::ColorModel::BC7));
    assert_eq!(basic.transfer_function, Some(ktx2::TransferFunction::SRGB));
    let keys = ktx2_file::read_header(&bytes).expect("header").key_values;
    assert_eq!(keys["ss.format"], "1");
    assert_eq!(
        keys["ss.content_rect"], "0 0 64 64",
        "an opaque atlas keeps the whole frame"
    );
    assert_eq!(keys["ss.mip_filter"], "box-premultiplied-linear");
    assert!(
        !keys.contains_key("ss.fallback"),
        "a BC7 file has no fallback key"
    );
    // §A2.4: the key is the master's SHA-256, the provenance's `atlas_sha256`; no BLAKE3 key.
    let png = std::fs::read(dir.path().join("disc.png")).expect("png");
    assert_eq!(gpu_texture::KEY_SOURCE_PNG, "ss.source_png_sha256");
    assert_eq!(
        keys["ss.source_png_sha256"],
        asset_baker::ledger::sha256_hex(&png)
    );
    assert!(!keys.contains_key("ss.source_png_blake3"));

    // The encoder is deterministic: a second encode gives the same bytes.
    assert!(
        gpu_texture::encode_atlas_bytes_match(dir.path(), "disc", gpu_options(), &policy)
            .expect("re-encode")
    );
}

#[test]
fn encode_gpu_check_refuses_a_stale_digest_and_a_wrong_layer_count() {
    use asset_baker::gpu_texture::{self, GpuTextureError};
    let dir = tempfile::tempdir().expect("tempdir");
    let policy = bc7_everywhere();
    write_disc_atlas(dir.path(), "disc", 32, 2);
    gpu_texture::encode_atlas(dir.path(), "disc", gpu_options(), &policy).expect("encode");
    let ktx2 = std::fs::read(dir.path().join("disc.ktx2")).expect("ktx2");

    // The PNG changes after encoding: the recorded SHA-256 is stale.
    let png = dir.path().join("disc.png");
    let mut strip = image::open(&png).expect("png").to_rgba8();
    strip.put_pixel(0, 0, image::Rgba([1, 2, 3, 4]));
    strip.save(&png).expect("edited png");
    let stale = gpu_texture::check_atlas(dir.path(), "disc", &policy, false);
    assert!(
        matches!(&stale, Err(GpuTextureError::Mismatch { reason, .. }) if reason.contains("ss.source_png_sha256")),
        "{stale:?}"
    );

    // A file of another atlas with a different frame count is refused by its layer count.
    write_disc_atlas(dir.path(), "disc", 32, 3);
    gpu_texture::encode_atlas(dir.path(), "disc", gpu_options(), &policy).expect("encode");
    write_disc_atlas(dir.path(), "disc", 32, 2);
    let digest_ok = std::fs::read(dir.path().join("disc.ktx2")).expect("ktx2");
    assert_ne!(digest_ok, ktx2);
    let layers = gpu_texture::check_atlas(dir.path(), "disc", &policy, false);
    assert!(
        matches!(layers, Err(GpuTextureError::Mismatch { .. })),
        "{layers:?}"
    );

    // A missing file is an error, never a pass.
    std::fs::remove_file(dir.path().join("disc.ktx2")).expect("remove");
    assert!(gpu_texture::check_atlas(dir.path(), "disc", &policy, false).is_err());
}

/// Writes a sharp-edged blob atlas: an opaque disc of radius 10 px centred at `(cx, cy)`,
/// moving 4 px right per frame, transparent elsewhere (a temporary test fixture, never under
/// `assets/`).
fn write_blob_atlas(dir: &Path, name: &str, size: u32, frames: u32, (cx, cy): (u32, u32)) {
    write_fixture_atlas(dir, name, size, frames, |x, y, frame| {
        let dx = f64::from(x) - f64::from(cx + 4 * frame);
        let dy = f64::from(y) - f64::from(cy);
        if dx * dx + dy * dy < 100.0 {
            let shade = u8::try_from(x * 2 % 256).unwrap_or(0);
            image::Rgba([shade, 255 - shade, u8::try_from(y % 256).unwrap_or(0), 255])
        } else {
            image::Rgba([0, 0, 0, 0])
        }
    });
}

/// Plan WP5 (D-3): an identity's files hold only the union rectangle of all its atlases' visible
/// texels (grown by the margin and rounded to blocks of the margin's level), every level of it;
/// down to the margin's level they decode to exactly the texels an untrimmed encode would hold;
/// the check refuses a rectangle that would drop a visible texel or is not whole blocks.
#[test]
fn encode_gpu_trims_an_identity_to_its_content_rectangle() {
    use asset_baker::gpu_texture::{self, ktx2_file, mips::ContentRect, GpuTextureError};
    let dir = tempfile::tempdir().expect("tempdir");
    let policy = bc7_everywhere();
    write_blob_atlas(dir.path(), "blob", 128, 2, (70, 50));
    write_blob_atlas(dir.path(), "blob.damaged", 128, 2, (40, 60));
    let outcomes =
        gpu_texture::encode_identity(dir.path(), "blob", gpu_options(), &policy).expect("encode");
    // Union 31..=83 x 41..=69; margin 8: 23..=91 x 33..=77; granule 32: 0..96 x 32..96.
    let rect = ContentRect {
        x: 0,
        y: 32,
        width: 96,
        height: 64,
    };
    for outcome in &outcomes {
        assert_eq!(outcome.trim, rect, "{}", outcome.atlas);
        assert_eq!(ktx2_keys(&outcome.path)["ss.content_rect"], "0 32 96 64");
        let bytes = std::fs::read(&outcome.path).expect("ktx2");
        let header = ktx2_file::read_header(&bytes).expect("header");
        // Level 0 is the rectangle; the chain runs to 4 texels on its longer side.
        assert_eq!(
            (header.width, header.height, header.level_count),
            (96, 64, 6)
        );
        gpu_texture::check_atlas(dir.path(), &outcome.atlas, &policy, true).expect("check");
    }
    // Levels 96x64 … 3x2: (24·16 + 12·8 + 6·4 + 3·2 + 2·1 + 1) blocks of 16 bytes, 2 layers.
    assert_eq!(
        outcomes[0].level_bytes,
        (384 + 96 + 24 + 6 + 2 + 1) * 16 * 2
    );

    // Placed back into the frame, every level down to the margin's (3) is exactly the BC7 of
    // the untrimmed chain, texel for texel: the same blocks were encoded.
    let frames = [0, 1];
    let (_, shipped) =
        gpu_texture::reference_and_shipped_chains(dir.path(), "blob", &frames, &policy)
            .expect("shipped chains");
    let threads = std::num::NonZeroUsize::new(2).expect("invariant: 2 is not zero");
    let (_, untrimmed) =
        gpu_texture::reference_and_bc7_chains(dir.path(), "blob", &frames, threads)
            .expect("untrimmed chains");
    for ((_, trimmed), (_, whole)) in shipped.iter().zip(&untrimmed) {
        for level in 0..=3 {
            assert_eq!(trimmed[level], whole[level], "level {level}");
        }
    }

    // A file whose rectangle drops a visible texel, or is not whole blocks, is refused.
    let path = dir.path().join("blob.ktx2");
    let bytes = std::fs::read(&path).expect("ktx2");
    let texture = ktx2_file::read(&bytes).expect("texture");
    for (value, needle) in [
        ("64 32 32 64", "drops the visible texel"),
        ("2 32 96 64", "whole blocks"),
    ] {
        let mut edited = texture.clone();
        edited
            .key_values
            .insert("ss.content_rect".into(), value.into());
        let written =
            ktx2_file::write(&edited, gpu_texture::SUPERCOMPRESSION).expect("edited file");
        std::fs::write(&path, written).expect("write");
        let refused = gpu_texture::check_atlas(dir.path(), "blob", &policy, false);
        assert!(
            matches!(&refused, Err(GpuTextureError::Mismatch { reason, .. }) if reason.contains(needle)),
            "{value}: {refused:?}"
        );
    }
}

/// Reads a KTX2 file's key/value data.
fn ktx2_keys(path: &Path) -> std::collections::BTreeMap<String, String> {
    let bytes = std::fs::read(path).expect("ktx2");
    asset_baker::gpu_texture::ktx2_file::read_header(&bytes)
        .expect("header")
        .key_values
}

/// A seeded pseudo-random byte stream (a 64-bit LCG's high byte), for a noise fixture.
fn noise_byte(x: u32, y: u32, frame: u32, channel: u32) -> u8 {
    let mut state =
        u64::from(x) << 40 | u64::from(y) << 20 | u64::from(frame) << 4 | u64::from(channel);
    for _ in 0..3 {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
    }
    state.to_be_bytes()[0]
}

/// Writes a texel-noise atlas of random colour and alpha, which no 4×4 block format keeps (a
/// temporary test fixture, never under `assets/`).
fn write_noise_atlas(dir: &Path, name: &str, size: u32, frames: u32) {
    write_fixture_atlas(dir, name, size, frames, |x, y, f| {
        image::Rgba(std::array::from_fn(|c| {
            noise_byte(x, y, f, u32::try_from(c).unwrap_or(0))
        }))
    });
}

#[test]
fn an_unlisted_identity_is_bc7_whatever_d7_prime_says() {
    use asset_baker::gpu_texture::{self, ktx2_file::TextureFormat, perceptual::D7_PRIME_BARS};
    let dir = tempfile::tempdir().expect("tempdir");
    write_noise_atlas(dir.path(), "noise", 32, 2);
    // A hard-edged square of saturated stripes moving one texel a frame, too.
    write_fixture_atlas(dir.path(), "edge", 64, 4, |x, y, frame| {
        let inside = (12 + frame..44 + frame).contains(&x) && (16..48).contains(&y);
        match (inside, (x + y) / 3 % 2) {
            (false, _) => image::Rgba([0, 0, 0, 0]),
            (true, 0) => image::Rgba([255, 0, 0, 255]),
            (true, _) => image::Rgba([0, 0, 255, 255]),
        }
    });
    let policy = bc7_everywhere();
    for atlas in ["noise", "edge"] {
        let outcome =
            gpu_texture::encode_atlas(dir.path(), atlas, gpu_options(), &policy).expect("encode");
        assert_eq!(outcome.format, TextureFormat::Bc7Srgb, "{atlas}");
        assert_eq!(outcome.fallback, None);
        assert!(!ktx2_keys(&outcome.path).contains_key("ss.fallback"));
        // The check measures and reports, and fails on nothing it measured.
        let checked = gpu_texture::check_atlas(dir.path(), atlas, &policy, true).expect("check");
        let report = checked.report.expect("measured");
        assert_eq!(report.format, TextureFormat::Bc7Srgb);
        if atlas == "noise" {
            let misses = D7_PRIME_BARS.misses(report.perceptual.as_ref().expect("BC7"));
            assert!(!misses.is_empty(), "noise misses the retired bars");
        }
    }
}

#[test]
fn an_owner_named_identity_is_rgba8_as_a_whole() {
    use asset_baker::gpu_texture::{self, ktx2_file, GpuTextureError};
    let dir = tempfile::tempdir().expect("tempdir");
    write_slab_atlas(dir.path(), "disc", 32, 2);
    write_noise_atlas(dir.path(), "disc.damaged", 32, 2);
    // A mode atlas is its own identity and is not touched.
    write_slab_atlas(dir.path(), "disc-siege", 32, 2);
    // The owner names the companion; the whole identity follows.
    let policy = owner_names(&["disc.damaged"]);
    let outcomes =
        gpu_texture::encode_identity(dir.path(), "disc", gpu_options(), &policy).expect("encode");
    let names: Vec<&str> = outcomes.iter().map(|o| o.atlas.as_str()).collect();
    assert_eq!(names, ["disc", "disc.damaged"]);
    assert!(!dir.path().join("disc-siege.ktx2").exists());
    for outcome in &outcomes {
        assert_eq!(
            outcome.format,
            ktx2_file::TextureFormat::Rgba8Srgb,
            "{}",
            outcome.atlas
        );
        assert_eq!(outcome.fallback.as_deref(), Some("owner"));
        assert_eq!(
            ktx2_keys(&outcome.path)
                .get("ss.fallback")
                .map(String::as_str),
            Some("owner")
        );
        gpu_texture::check_atlas(dir.path(), &outcome.atlas, &policy, true)
            .expect("RGBA8 is the master's chain");
    }
    // The parser Bevy's loader uses reads the RGBA8 file as R8G8B8A8_SRGB with an RGBSDA
    // descriptor.
    let bytes = std::fs::read(&outcomes[0].path).expect("ktx2");
    let reader = ktx2::Reader::new(&bytes[..]).expect("ktx2 crate parses the file");
    assert_eq!(reader.header().format, Some(ktx2::Format::R8G8B8A8_SRGB));
    let descriptor = reader
        .data_format_descriptors()
        .next()
        .expect("one descriptor");
    let basic = ktx2::BasicDataFormatDescriptor::parse(descriptor.data).expect("basic descriptor");
    assert_eq!(basic.color_model, Some(ktx2::ColorModel::RGBSDA));
    assert_eq!(basic.transfer_function, Some(ktx2::TransferFunction::SRGB));
    assert!(
        gpu_texture::encode_atlas_bytes_match(dir.path(), "disc", gpu_options(), &policy)
            .expect("re-encode"),
        "the format is re-derived from the list"
    );

    // Once the owner takes the name off the list, the RGBA8 files are refused.
    let unlisted = gpu_texture::check_atlas(dir.path(), "disc", &bc7_everywhere(), false);
    assert!(
        matches!(&unlisted, Err(GpuTextureError::Mismatch { reason, .. }) if reason.contains("does not name")),
        "{unlisted:?}"
    );
    // A BC7 file of a named identity is refused as well.
    gpu_texture::encode_atlas(dir.path(), "disc-siege", gpu_options(), &bc7_everywhere())
        .expect("encode");
    let named = gpu_texture::check_atlas(
        dir.path(),
        "disc-siege",
        &owner_names(&["disc-siege"]),
        false,
    );
    assert!(
        matches!(&named, Err(GpuTextureError::Mismatch { reason, .. }) if reason.contains("names its identity")),
        "{named:?}"
    );

    // Without the companion the unlisted disc is BC7; putting the companion's RGBA8 file back
    // makes the identity mixed, which the check refuses.
    let keep: Vec<(std::path::PathBuf, Vec<u8>)> = ["png", "flipbook.ron", "ktx2"]
        .iter()
        .map(|ext| {
            let path = dir.path().join(format!("disc.damaged.{ext}"));
            let bytes = std::fs::read(&path).expect("companion file");
            std::fs::remove_file(&path).expect("remove");
            (path, bytes)
        })
        .collect();
    let alone = gpu_texture::encode_atlas(dir.path(), "disc", gpu_options(), &bc7_everywhere())
        .expect("encode");
    assert_eq!(alone.format, ktx2_file::TextureFormat::Bc7Srgb);
    for (path, bytes) in keep {
        std::fs::write(path, bytes).expect("restore");
    }
    let mixed = gpu_texture::check_atlas(dir.path(), "disc", &bc7_everywhere(), false);
    assert!(
        matches!(&mixed, Err(GpuTextureError::Mismatch { reason, .. }) if reason.contains("mixes formats")),
        "{mixed:?}"
    );
}

#[test]
fn encode_gpu_check_refuses_an_rgba8_file_without_the_owner_fallback_and_a_bc7_file_with_it() {
    use asset_baker::gpu_texture::{self, ktx2_file, GpuTextureError, SUPERCOMPRESSION};
    let dir = tempfile::tempdir().expect("tempdir");
    write_noise_atlas(dir.path(), "noise", 16, 1);
    let named = owner_names(&["noise"]);
    let outcome =
        gpu_texture::encode_atlas(dir.path(), "noise", gpu_options(), &named).expect("encode");
    assert_eq!(outcome.format, ktx2_file::TextureFormat::Rgba8Srgb);
    let rewrite = |edit: &dyn Fn(&mut ktx2_file::TextureArray),
                   policy: &gpu_texture::GpuFormatPolicy| {
        let bytes = std::fs::read(&outcome.path).expect("ktx2");
        let mut texture = ktx2_file::read(&bytes).expect("read");
        edit(&mut texture);
        let path = dir.path().join("noise.ktx2");
        std::fs::write(
            &path,
            ktx2_file::write(&texture, SUPERCOMPRESSION).expect("write"),
        )
        .expect("store");
        gpu_texture::check_atlas(dir.path(), "noise", policy, false)
    };
    let bare = rewrite(
        &|t| {
            t.key_values.remove("ss.fallback");
        },
        &named,
    );
    assert!(
        matches!(&bare, Err(GpuTextureError::Mismatch { reason, .. }) if reason.contains("without ss.fallback")),
        "{bare:?}"
    );
    // Amendment 1's bar labels are no longer a reason: only "owner" is.
    let old_reason = rewrite(
        &|t| {
            t.key_values
                .insert("ss.fallback".into(), "P1 l=0 B=0".into());
        },
        &named,
    );
    assert!(
        matches!(&old_reason, Err(GpuTextureError::Mismatch { reason, .. }) if reason.contains("expected \"owner\"")),
        "{old_reason:?}"
    );
    // A BC7 file that claims a fallback is refused as well.
    gpu_texture::encode_atlas(dir.path(), "noise", gpu_options(), &bc7_everywhere())
        .expect("encode");
    let claimed = rewrite(
        &|t| {
            t.key_values.insert("ss.fallback".into(), "owner".into());
        },
        &bc7_everywhere(),
    );
    // `rewrite` re-reads the first (RGBA8) outcome's path, now the BC7 file.
    assert!(
        matches!(&claimed, Err(GpuTextureError::Mismatch { reason, .. }) if reason.contains("BC7 file with")),
        "{claimed:?}"
    );
}

#[test]
fn the_gpu_encode_refuses_an_identity_over_the_composed_layer_cap() {
    use asset_baker::frame_budget::FrameBudgetError;
    use asset_baker::gpu_texture::{self, GpuTextureError};
    let dir = tempfile::tempdir().expect("tempdir");
    let options = gpu_texture::EncodeOptions {
        measure: false,
        ..gpu_options()
    };
    // 4 slices of 48 frames and a 48-frame damaged companion: 240 layers, accepted.
    write_slab_atlas(dir.path(), "cap", 8, 4 * 48);
    write_slab_atlas(dir.path(), "cap.damaged", 8, 48);
    let outcomes = gpu_texture::encode_identity(dir.path(), "cap", options, &bc7_everywhere())
        .expect("240 layers fit");
    assert_eq!(
        outcomes.iter().map(|o| o.layers).sum::<u32>(),
        240,
        "{outcomes:?}"
    );
    // A companion of 72 frames makes 264 composed layers: refused, nothing written.
    write_slab_atlas(dir.path(), "cap.damaged", 8, 72);
    std::fs::remove_file(dir.path().join("cap.damaged.ktx2")).expect("remove");
    let refused = gpu_texture::encode_identity(dir.path(), "cap", options, &bc7_everywhere());
    assert!(
        matches!(
            &refused,
            Err(GpuTextureError::Budget {
                identity,
                source: FrameBudgetError::ComposedLayers { layers: 264, max: 256 },
            }) if identity == "cap"
        ),
        "{refused:?}"
    );
    assert!(!dir.path().join("cap.damaged.ktx2").exists());
}

#[test]
fn a_96_frame_strip_bakes_within_the_layer_limit() {
    use asset_baker::frame_budget::MAX_ATLAS_FRAMES;
    let clip = common::fixture_clip();
    let dir = tempfile::tempdir().expect("tempdir");
    // The 4 s fixture decoded at 24 fps gives 96 frames, as a Veo clip has; a budget of 96 per
    // slice keeps every one (D-1: the strip height no longer bounds an atlas).
    let budget = common::shipped_budget().with_per_slice(96);
    let meta = bake_multi_action_videos_with_states(
        "ninety_six",
        &[(AnimState::Idle, clip.as_path())],
        dir.path(),
        512,
        (24, budget),
    )
    .expect("bake 96 frames");
    assert_eq!(meta.total_frames, 96);
    assert!(meta.total_frames <= MAX_ATLAS_FRAMES);
    // A 512 x 49,152 px PNG decodes within the image crate's default limits.
    let strip = image::open(dir.path().join("ninety_six.png")).expect("decode the tall strip");
    assert_eq!((strip.width(), strip.height()), (512, 512 * 96));
}

/// A bake bundle for the damaged-clip tests (plan `2026-12-16-damaged-media-state.md` WP2): the
/// shipped data with `slug` declared opaque (the fixture is not shot on the matte key), a
/// `videos` directory holding the fixture as `slug`'s Idle and damaged clips, and an
/// `ExternalClip` origin file for the damaged clip.
struct DamagedBake {
    bundle: tempfile::TempDir,
    slug: String,
}

impl DamagedBake {
    fn new() -> Self {
        let catalog = catalog();
        let slug =
            common::cli::identity_with_actions(&catalog, &[AnimState::Idle], false, |_| true);
        let bundle = common::cli::bundle_with_opaque_clips(&[&slug]);
        let videos = bundle.path().join("videos");
        std::fs::create_dir_all(&videos).expect("videos dir");
        for stem in ["idle", "damaged"] {
            std::fs::copy(
                common::fixture_clip(),
                videos.join(format!("{slug}_{stem}.mp4")),
            )
            .expect("copy fixture clip");
        }
        std::fs::write(
            bundle.path().join("origin.ron"),
            ron::to_string(&asset_baker::provenance::ClipOrigin::ExternalClip {
                generator: "Google Flow".into(),
                model: "Omni 1.2 Flash".into(),
                prompt_sha256: None,
                prompt_variant: Some("damaged-clip fixture".into()),
                keyframe_sha256: None,
                last_frame_sha256: None,
                style_version: None,
                ledger_line: None,
            })
            .expect("origin encodes"),
        )
        .expect("write origin");
        Self { bundle, slug }
    }

    fn path(&self, sub: &str) -> std::path::PathBuf {
        self.bundle.path().join(sub)
    }

    fn clip(&self, stem: &str) -> std::path::PathBuf {
        self.path("videos")
            .join(format!("{}_{stem}.mp4", self.slug))
    }

    /// Runs `bake-unit-videos` into `textures` with `args` after the common ones.
    fn bake(&self, textures: &Path, args: &[&std::ffi::OsStr]) -> std::process::Output {
        std::fs::create_dir_all(textures).expect("textures dir");
        let mut command = common::cli::baker_with_assets(self.bundle.path());
        command
            .args(["bake-unit-videos", "--unit", &self.slug])
            .arg("--videos-dir")
            .arg(self.path("videos"))
            .arg("--output-dir")
            .arg(textures)
            .args(["--size", "64", "--fps", "8"])
            .args(args);
        // An Idle clip gets a `--legacy-veo` origin; an origin for a clip not given is refused.
        if args.contains(&std::ffi::OsStr::new("--idle")) {
            command.args([
                "--legacy-veo",
                "idle=0123456789abcdef0123456789abcdef01234567",
            ]);
        }
        command.output().expect("run baker")
    }

    fn damaged_args(&self) -> Vec<std::ffi::OsString> {
        vec![
            "--damaged".into(),
            self.clip("damaged").into_os_string(),
            "--external-origin".into(),
            format!("damaged={}", self.path("origin.ron").display()).into(),
        ]
    }
}

fn os(args: &[std::ffi::OsString]) -> Vec<&std::ffi::OsStr> {
    args.iter().map(std::ffi::OsString::as_os_str).collect()
}

/// WP2 (§6): `bake-unit-videos --damaged` packs the actions, then the damaged slice, divides
/// the frame budget over every slice, records the damaged slice's provenance, and `rebake`
/// reproduces the atlas byte for byte.
#[test]
fn a_damaged_bake_packs_the_damaged_slice_after_the_states_and_rebakes_identically() {
    let work = DamagedBake::new();
    let textures = work.path("textures");
    let mut args = vec!["--idle".into(), work.clip("idle").into_os_string()];
    args.extend(work.damaged_args());
    let output = work.bake(&textures, &os(&args));
    assert!(output.status.success(), "{}", common::cli::text(&output));
    let slug = &work.slug;
    let meta = FlipbookAtlasMeta::load_from_ron(&textures.join(format!("{slug}.flipbook.ron")))
        .expect("manifest loads");
    let idle = meta.actions[&AnimState::Idle];
    let damaged = meta.damaged[&AnimState::Idle];
    assert_eq!(idle.start_frame, 0);
    assert_eq!(
        damaged.start_frame, idle.frame_count,
        "damaged after the states"
    );
    assert_eq!(meta.total_frames, idle.frame_count + damaged.frame_count);
    assert_eq!(damaged.looping, idle.looping, "Idle's loop treatment");
    let per_slice = common::shipped_budget().frames_per_state(2);
    assert!(idle.frame_count as usize <= per_slice && damaged.frame_count as usize <= per_slice);
    let record = asset_baker::provenance::MediaProvenance::load(
        &textures.join(format!("{slug}.provenance.ron")),
    )
    .expect("record loads");
    assert_eq!(record.bake.max_frames_per_state as usize, per_slice);
    let entry = &record.damaged[&AnimState::Idle];
    assert_eq!(entry.clip, format!("{slug}_damaged.mp4"));
    assert_eq!(
        (entry.start_frame, entry.frame_count),
        (damaged.start_frame, damaged.frame_count)
    );
    assert!(matches!(
        entry.origin,
        asset_baker::provenance::ClipOrigin::ExternalClip { .. }
    ));
    let png = std::fs::read(textures.join(format!("{slug}.png"))).expect("atlas");

    let rebaked = work.path("rebaked");
    std::fs::create_dir_all(&rebaked).expect("rebake dir");
    let output = common::cli::baker_with_assets(work.bundle.path())
        .arg("rebake")
        .arg("--provenance-dir")
        .arg(&textures)
        .arg("--videos-dir")
        .arg(work.path("videos"))
        .arg("--output-dir")
        .arg(&rebaked)
        .args(["--atlas", slug])
        .output()
        .expect("run baker");
    assert!(output.status.success(), "{}", common::cli::text(&output));
    assert_eq!(
        std::fs::read(rebaked.join(format!("{slug}.png"))).expect("re-baked atlas"),
        png,
        "the re-bake reproduces the atlas byte for byte"
    );
    assert_eq!(
        std::fs::read(rebaked.join(format!("{slug}.flipbook.ron"))).expect("re-baked manifest"),
        std::fs::read(textures.join(format!("{slug}.flipbook.ron"))).expect("manifest"),
    );
}

/// WP2 (Amendment 1): `--companion damaged` bakes the damaged clip alone into `<slug>.damaged`
/// beside the identity's untouched atlas, valid as its companion, and the GPU encode writes
/// both members of the identity with one content rectangle.
#[test]
fn a_companion_bake_writes_the_damaged_companion_beside_an_untouched_atlas() {
    let work = DamagedBake::new();
    let textures = work.path("textures");
    let slug = &work.slug;
    let companion = asset_baker::manifest::damaged_companion_name(slug);
    let mut args: Vec<std::ffi::OsString> = vec!["--companion".into(), "damaged".into()];
    args.extend(work.damaged_args());

    let refused = work.bake(&textures, &os(&args));
    assert!(!refused.status.success(), "no identity atlas yet");
    assert!(
        common::cli::text(&refused).contains("bake its states first"),
        "{}",
        common::cli::text(&refused)
    );

    let idle = work.bake(&textures, &os(&["--idle".into(), work.clip("idle").into()]));
    assert!(idle.status.success(), "{}", common::cli::text(&idle));
    let atlas = std::fs::read(textures.join(format!("{slug}.png"))).expect("atlas");
    let output = work.bake(&textures, &os(&args));
    assert!(output.status.success(), "{}", common::cli::text(&output));
    assert_eq!(
        std::fs::read(textures.join(format!("{slug}.png"))).expect("atlas"),
        atlas,
        "the identity's atlas is not re-baked"
    );
    let identity = FlipbookAtlasMeta::load_from_ron(&textures.join(format!("{slug}.flipbook.ron")))
        .expect("identity manifest");
    let meta =
        FlipbookAtlasMeta::load_from_ron(&textures.join(format!("{companion}.flipbook.ron")))
            .expect("companion manifest");
    meta.validate_companion(&identity)
        .expect("a valid companion");
    assert!(meta.actions.is_empty());
    assert_eq!(meta.damaged[&AnimState::Idle].start_frame, 0);
    let record = asset_baker::provenance::MediaProvenance::load(
        &textures.join(format!("{companion}.provenance.ron")),
    )
    .expect("companion record");
    assert_eq!(record.name, companion);
    assert_eq!(
        record.bake.max_frames_per_state as usize,
        common::shipped_budget().composed_frames_per_state(1, 1)
    );
    for member in [slug.as_str(), companion.as_str()] {
        let ktx2 = textures.join(format!("{member}.ktx2"));
        assert!(ktx2.is_file(), "{member} has a GPU texture");
    }
    let rect = |member: &str| {
        ktx2_keys(&textures.join(format!("{member}.ktx2")))
            .get("ss.content_rect")
            .cloned()
    };
    assert_eq!(rect(slug), rect(&companion), "one rectangle per identity");
}

/// WP2: a packed damaged clip needs its state in the same bake; a state with no damaged
/// variant and a morph are refused, and a mode bake refuses a damaged slice.
#[test]
fn damaged_slices_a_bake_cannot_show_are_refused() {
    let work = DamagedBake::new();
    let textures = work.path("textures");
    let alone = work.bake(&textures, &os(&work.damaged_args()));
    assert!(!alone.status.success());
    assert!(
        common::cli::text(&alone).contains("needs at least one state clip"),
        "{}",
        common::cli::text(&alone)
    );
    let constructing = work.bake(
        &textures,
        &os(&[
            "--idle".into(),
            work.clip("idle").into(),
            "--damaged-variant".into(),
            format!("constructing={}", work.clip("damaged").display()).into(),
        ]),
    );
    assert!(!constructing.status.success());
    assert!(
        common::cli::text(&constructing).contains("has no damaged variant"),
        "{}",
        common::cli::text(&constructing)
    );
    let morph = work.bake(
        &textures,
        &os(&[
            "--idle".into(),
            work.clip("idle").into(),
            "--plates".into(),
            "enter=/nonexistent".into(),
        ]),
    );
    assert!(!morph.status.success());
    assert!(
        common::cli::text(&morph).contains("a slice of a mode atlas"),
        "{}",
        common::cli::text(&morph)
    );
    assert!(
        std::fs::read_dir(&textures)
            .expect("textures")
            .next()
            .is_none(),
        "a refused bake writes nothing"
    );
    assert!(matches!(
        asset_baker::mode_media::parse_mode_slice("damaged"),
        Err(asset_baker::mode_media::ModeSliceError::Damaged { .. })
    ));
}
