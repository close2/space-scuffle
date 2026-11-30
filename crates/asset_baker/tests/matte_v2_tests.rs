//! Matte v2 end to end (plan `docs/plans/2026-11-30-unit-matte-v2-and-glass-landing.md`, §6).
//!
//! T-1 runs the production bake with the shipped `media_style.ron` spec on today's real clips
//! of the review's hard units (`assets/videos/`, the runtime path the baker reads), which are
//! shot on dark backdrops, and shows that matte v2 refuses every one of them: no hollow atlas
//! can come out of these clips. The other tests bake synthetic clips on the declared key,
//! written to temporary directories, through the `bake-unit-videos` command and the library.
//! Nothing under `assets/` is written.

#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

use asset_baker::ffmpeg_importer::{bake_slices_with_matte, FrameSpec};
use asset_baker::matte::{ClipMatte, KeySpec, MatteError, MatteSpec};
use asset_baker::prompts::SeamRepair;
use asset_baker::provenance::MediaProvenance;
use asset_baker::{BakerError, MediaStyle, SliceKey};
use sim_types::enums::AnimState;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

mod common;

/// The shipped asset bundle.
fn shipped_assets() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets")
}

/// The shipped `media_style.ron`, checked against the shipped catalog.
fn shipped_style() -> MediaStyle {
    let catalog = sim_fixtures::shipped_catalogs().units;
    MediaStyle::load_for_catalog(&shipped_assets(), &catalog).expect("the shipped style loads")
}

/// The units the review found hollow, skeletal or unmatted on the branch's atlases (review
/// `2026-11-29-raised-bubble-mist-pillar-review.md`; plan §6 T-1 and T-2).
const REVIEW_HARD_UNITS: [&str; 8] = [
    "cloak_gunship",
    "shock_golem",
    "pulse_bot",
    "napalm_wheeler",
    "jet_jumper",
    "brood_mite",
    "sky_bastion",
    "fusion_reactor_dome",
];

/// The clips of plan §1's uniformity table whose border p99 is 0.072 to 0.280: with their own
/// measured dark key declared, each must be refused by R-2.
const NON_UNIFORM_CLIPS: [&str; 6] = [
    "cloak_gunship_idle",
    "shock_golem_idle",
    "pulse_bot_idle",
    "sky_bastion_idle",
    "napalm_wheeler_walk",
    "fusion_reactor_dome_idle",
];

/// Bakes one clip of `record` into a temporary directory through the production bake
/// (`bake_slices_with_matte`) with the record's frame size, rate, framing and seam repair, as
/// the atlas was baked (a scale lock where the record shows one).
fn bake_one(
    record: &MediaProvenance,
    state: AnimState,
    matte: &MatteSpec,
) -> Result<(), BakerError> {
    let clip = shipped_assets()
        .join("videos")
        .join(&record.states[&state].clip);
    let spec = FrameSpec {
        size: record.bake.frame_size,
        fps: record.bake.fps,
        framing: record.bake.framing,
    };
    let seams: BTreeMap<AnimState, SeamRepair> = record.states[&state]
        .seam
        .map(|seam| SeamRepair {
            scale_lock: seam.scale_permille > 0,
            crossfade_frames: seam.crossfade_frames,
        })
        .map(|seam| (state, seam))
        .into_iter()
        .collect();
    let out = tempfile::tempdir().expect("tempdir");
    bake_slices_with_matte(
        &record.name,
        &[(SliceKey::Action(state), clip.as_path())],
        out.path(),
        spec,
        &seams,
        Some(matte),
    )
    .map(|_| ())
}

/// The matte error inside a bake error, or a panic naming what came instead.
fn matte_error(result: Result<(), BakerError>, clip: &str) -> MatteError {
    match result {
        Err(BakerError::Matte(error)) => *error,
        Err(other) => panic!("{clip}: refused for another reason: {other}"),
        Ok(()) => panic!("{clip}: was keyed, but today's clips must be refused"),
    }
}

/// T-1: every clip of every review hard unit is refused with R-1 under the house key. With
/// each clip's own measured dark key declared instead, the clips of plan §1's table are
/// refused with R-2, and every other clip is refused too (its rule is printed); no clip of
/// these units yields an atlas.
#[test]
fn t1_matte_v2_refuses_every_review_hard_unit_on_todays_clips() {
    let style = shipped_style();
    let house = &style.matte;
    let mut report = Vec::new();
    for unit in REVIEW_HARD_UNITS {
        let path = shipped_assets()
            .join("textures")
            .join(format!("{unit}.provenance.ron"));
        let record = MediaProvenance::load(&path).expect("the hard unit has a record");
        for (state, entry) in &record.states {
            let stem = entry.clip.trim_end_matches(".mp4").to_string();
            let refused = matte_error(bake_one(&record, *state, house), &stem);
            let MatteError::KeyMismatch {
                measured_srgb,
                distance,
                ..
            } = refused
            else {
                panic!("{stem}: under the house key, R-1 must refuse first: {refused}");
            };
            let mut own = house.clone();
            own.per_clip.insert(
                stem.clone(),
                ClipMatte::Key(KeySpec {
                    srgb: measured_srgb,
                    declared_tolerance: house.key.declared_tolerance,
                }),
            );
            let second = matte_error(bake_one(&record, *state, &own), &stem);
            assert!(
                !matches!(second, MatteError::KeyMismatch { .. }),
                "{stem}: its own measured key must pass R-1: {second}"
            );
            if unit == "brood_mite" {
                // Plan §6 T-1 expected R-4 for its dark chitin on a clean dark backdrop
                // (border p99 0.027), marked verify; WP-M2 measured it on all three clips.
                assert!(
                    matches!(second, MatteError::KeyInUnit { .. }),
                    "{stem}: dark chitin on a dark backdrop must be refused by R-4: {second}"
                );
            }
            if NON_UNIFORM_CLIPS.contains(&stem.as_str()) {
                assert!(
                    matches!(second, MatteError::BackdropNotUniform { .. }),
                    "{stem}: plan §1 measured a non-uniform border; R-2 must refuse: {second}"
                );
            }
            report.push(format!(
                "{stem}: house key R-1 (backdrop #{:02x}{:02x}{:02x}, {distance:.3} from the key); own key: {second}",
                measured_srgb[0], measured_srgb[1], measured_srgb[2]
            ));
        }
    }
    for line in &report {
        println!("T-1 {line}");
    }
}

// --- Synthetic clips on the declared key, through the production commands ---------------------

/// A commit that added clips, for `--legacy-veo` (the fixture's origin is not under test).
const LEGACY_COMMIT: &str = "3d9a9c4428803292e470bb339454c892566dd44f";

/// The shipped house key, read from the shipped style (no colour is written in this file).
fn house_key() -> [u8; 3] {
    shipped_style().matte.key.srgb
}

/// Writes a lossless 4:2:0 H.264 clip of `frames` frames, `width`×`height`, of `backdrop` with
/// a grey box of `box_side` pixels in the middle that moves one pixel right per frame.
fn box_clip(dir: &Path, name: &str, (width, height): (u32, u32), backdrop: [u8; 3]) -> PathBuf {
    let box_side = height / 3;
    let frames: Vec<image::RgbaImage> = (0..8)
        .map(|frame| {
            let left = (width - box_side) / 2 + frame;
            let top = (height - box_side) / 2;
            image::RgbaImage::from_fn(width, height, |x, y| {
                let inside =
                    (left..left + box_side).contains(&x) && (top..top + box_side).contains(&y);
                let [r, g, b] = if inside { [128, 128, 128] } else { backdrop };
                image::Rgba([r, g, b, 255])
            })
        })
        .collect();
    common::loop_clip::encode_clip(dir, name, &frames)
}

/// Runs `bake-unit-videos` in `bundle` for `slug` with `clip` as its Idle clip at 64 px.
fn bake_idle_cli(bundle: &Path, slug: &str, clip: &Path, root: &Path) -> std::process::Output {
    common::cli::baker_with_assets(bundle)
        .args(["bake-unit-videos", "--unit", slug, "--idle"])
        .arg(clip)
        .arg("--videos-dir")
        .arg(root.join("videos"))
        .arg("--output-dir")
        .arg(root.join("textures"))
        .args(["--legacy-veo", &format!("idle={LEGACY_COMMIT}")])
        .args(["--size", "64", "--fps", "8"])
        .output()
        .expect("run baker")
}

fn atlas(root: &Path, slug: &str) -> image::RgbaImage {
    image::open(root.join("textures").join(format!("{slug}.png")))
        .expect("atlas decodes")
        .to_rgba8()
}

fn record(root: &Path, slug: &str) -> MediaProvenance {
    MediaProvenance::load(&root.join("textures").join(format!("{slug}.provenance.ron")))
        .expect("record loads")
}

/// A temporary bundle root with `videos` and `textures` directories.
fn work_root() -> tempfile::TempDir {
    let root = tempfile::tempdir().expect("tempdir");
    for sub in ["videos", "textures"] {
        std::fs::create_dir_all(root.path().join(sub)).expect("dir");
    }
    root
}

/// D-3 to D-10 through `bake-unit-videos`: a clip shot on the declared key bakes keyed, its
/// backdrop canonical `(0, 0, 0, 0)`, its unit opaque, and its record is format 3 with
/// `Keyed` and the spec hash of the shipped style.
#[test]
fn bake_unit_videos_keys_a_clip_shot_on_the_declared_key() {
    let slug = common::cli::combat_unit(&common::cli::shipped_catalog());
    let root = work_root();
    let clip = box_clip(
        &root.path().join("videos"),
        &format!("{slug}_idle.mp4"),
        (320, 180),
        house_key(),
    );
    let output = bake_idle_cli(&shipped_assets(), &slug, &clip, root.path());
    assert!(output.status.success(), "{}", common::cli::text(&output));
    assert!(
        String::from_utf8_lossy(&output.stdout).contains("idle: keyed"),
        "{}",
        common::cli::text(&output)
    );
    let strip = atlas(root.path(), &slug);
    assert_eq!(*strip.get_pixel(1, 1), image::Rgba([0, 0, 0, 0]));
    let centre = strip.get_pixel(32, 32);
    assert_eq!(centre[3], 255);
    assert!(
        centre[0].abs_diff(128) <= 3 && centre[1].abs_diff(128) <= 3,
        "{centre:?}"
    );

    let record = record(root.path(), &slug);
    assert_eq!(record.format_version, 3);
    let style = shipped_style();
    match &record.states[&AnimState::Idle].matte {
        Some(asset_baker::StateMatte::Keyed {
            spec_sha256,
            coverage_permille,
            noise_milli,
            ..
        }) => {
            assert_eq!(*spec_sha256, style.matte.clip_sha256(&style.matte.key));
            assert!((50..200).contains(coverage_permille), "{coverage_permille}");
            assert!(*noise_milli <= 35, "{noise_milli}");
        }
        other => panic!("the Idle state is not keyed: {other:?}"),
    }
    assert_eq!(record.states[&AnimState::Idle].bar_rgb, None);
}

/// D-9: a clip on another backdrop ends the bake with its rule and the owner's remedy, and
/// writes nothing; declared `per_clip: Opaque` in data, the same clip bakes opaque and its
/// record says why.
#[test]
fn a_clip_off_the_key_is_refused_unless_data_declares_it_opaque() {
    let slug = common::cli::combat_unit(&common::cli::shipped_catalog());
    let root = work_root();
    let clip = box_clip(
        &root.path().join("videos"),
        &format!("{slug}_idle.mp4"),
        (320, 180),
        [0x2a, 0x30, 0x45],
    );
    let refused = bake_idle_cli(&shipped_assets(), &slug, &clip, root.path());
    assert!(!refused.status.success(), "{}", common::cli::text(&refused));
    let stderr = String::from_utf8_lossy(&refused.stderr);
    assert!(stderr.contains("R-1 KeyMismatch"), "{stderr}");
    assert!(stderr.contains("re-create this video"), "{stderr}");
    assert!(!root.path().join(format!("textures/{slug}.png")).exists());
    assert!(!root
        .path()
        .join(format!("textures/{slug}.provenance.ron"))
        .exists());

    let bundle = common::cli::bundle_with_opaque_clips(&[&slug]);
    let opaque = bake_idle_cli(bundle.path(), &slug, &clip, root.path());
    assert!(opaque.status.success(), "{}", common::cli::text(&opaque));
    assert!(atlas(root.path(), &slug).pixels().all(|p| p[3] == 255));
    assert_eq!(
        record(root.path(), &slug).states[&AnimState::Idle].matte,
        Some(asset_baker::StateMatte::Opaque {
            reason: asset_baker::matte::OpaqueReason::PerClipOpaque
        })
    );
}

/// A letterboxed keyed clip gets transparent bars, never the bar colour (D-3).
#[test]
fn a_letterboxed_keyed_clip_has_transparent_bars() {
    let root = work_root();
    let clip = box_clip(
        &root.path().join("videos"),
        "wide.mp4",
        (320, 180),
        house_key(),
    );
    let spec = FrameSpec {
        size: 64,
        fps: 8,
        framing: asset_baker::BakeFraming::Letterbox {
            feather_permille: 30,
        },
    };
    let style = shipped_style();
    let baked = bake_slices_with_matte(
        "wide",
        &[(SliceKey::Action(AnimState::Idle), clip.as_path())],
        &root.path().join("textures"),
        spec,
        &BTreeMap::new(),
        Some(&style.matte),
    )
    .expect("the clip keys");
    assert_eq!(baked.bar_rgb[&SliceKey::Action(AnimState::Idle)], None);
    let strip = atlas(root.path(), "wide");
    // 320×180 at 64 px is 64×36 content: 14 bar rows above and below.
    for frame in 0..strip.height() / 64 {
        for y in (0..14).chain(50..64) {
            for x in 0..64 {
                assert_eq!(
                    *strip.get_pixel(x, frame * 64 + y),
                    image::Rgba([0, 0, 0, 0]),
                    "frame {frame} ({x}, {y})"
                );
            }
        }
    }
}

/// D-10 and §8 policy 2: `rebake --changed-only` leaves an atlas with unchanged inputs alone,
/// a full `rebake` of unchanged inputs gives the same bytes (T-9's byte identity on a keyed
/// bake), and a matte parameter change re-bakes it with a new spec hash.
#[test]
fn rebake_changed_only_follows_the_inputs() {
    let slug = common::cli::combat_unit(&common::cli::shipped_catalog());
    let bundle = common::cli::bundle_with_opaque_clips(&[]);
    let root = work_root();
    let clip = box_clip(
        &root.path().join("videos"),
        &format!("{slug}_idle.mp4"),
        (320, 180),
        house_key(),
    );
    let baked = bake_idle_cli(bundle.path(), &slug, &clip, root.path());
    assert!(baked.status.success(), "{}", common::cli::text(&baked));
    let png = root.path().join(format!("textures/{slug}.png"));
    let first = std::fs::read(&png).expect("atlas bytes");
    let rebake = |changed_only: bool| {
        let mut command = common::cli::baker_with_assets(bundle.path());
        command
            .arg("rebake")
            .arg("--provenance-dir")
            .arg(root.path().join("textures"))
            .arg("--videos-dir")
            .arg(root.path().join("videos"))
            .arg("--output-dir")
            .arg(root.path().join("textures"))
            .args(["--atlas", &slug]);
        if changed_only {
            command.arg("--changed-only");
        }
        let output = command.output().expect("run baker");
        assert!(output.status.success(), "{}", common::cli::text(&output));
        String::from_utf8_lossy(&output.stdout).into_owned()
    };
    // The Idle-only bake records the budget of one state; the rebake keeps its slices.
    let unchanged = rebake(true);
    assert!(unchanged.contains("unchanged; not re-baked"), "{unchanged}");
    rebake(false);
    assert_eq!(
        std::fs::read(&png).expect("atlas bytes"),
        first,
        "same inputs, same bytes"
    );

    let style = bundle.path().join(asset_baker::prompts::MEDIA_STYLE_FILE);
    let text = std::fs::read_to_string(&style).expect("style");
    std::fs::write(&style, text.replacen("pad_px: 4,", "pad_px: 5,", 1)).expect("write style");
    let changed = rebake(true);
    assert!(changed.contains("matte changed"), "{changed}");
    assert!(changed.contains("Re-baked 1 atlas"), "{changed}");
    let after = record(root.path(), &slug);
    let Some(asset_baker::StateMatte::Keyed { spec_sha256, .. }) =
        &after.states[&AnimState::Idle].matte
    else {
        panic!("still keyed");
    };
    let edited = MediaStyle::load(bundle.path()).expect("edited style");
    assert_eq!(*spec_sha256, edited.matte.clip_sha256(&edited.matte.key));
}
