//! Matte v2 end to end (plan `docs/plans/2026-11-30-unit-matte-v2-and-glass-landing.md`, §6).
//!
//! T-1 runs the production bake with the shipped `media_style.ron` spec on today's real clips
//! of the review's hard units (`assets/videos/`, the runtime path the baker reads), which are
//! shot on dark backdrops, and shows that matte v2 refuses every one of them: no hollow atlas
//! can come out of these clips. The other tests bake synthetic clips on the declared key,
//! written to temporary directories, through the `bake-unit-videos` command and the library.
//! Nothing under `assets/` is written.
//!
//! T-2 to T-8 (WP-M3) judge the production matte of every keyed state by the independent
//! colour-difference reference (`asset_baker::matte_reference`, D-11): on the shipped atlases,
//! where a state that is not keyed is listed with its reason and checked to be opaque, and on a
//! synthetic keyed atlas, where each failure of the review, done to the atlas by hand, must be
//! caught. The `matte-sheet` command is run on the synthetic atlas.

#![allow(
    clippy::expect_used,
    clippy::panic,
    clippy::unwrap_used,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    clippy::doc_markdown
)]

use asset_baker::ffmpeg_importer::{bake_slices_with_matte, FrameSpec};
use asset_baker::matte::{ClipMatte, KeySpec, MatteError, MatteSpec};
use asset_baker::matte_check::{
    check_state, load_atlas, load_keyed_state, survey, Finding, KeyedState, StateSource, Survey,
    SurveyEntry,
};
use asset_baker::matte_reference::ReferenceFrame;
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

// --- T-2 to T-8: the production matte against the independent reference (D-11) -------------

/// The shipped atlas directory.
fn shipped_textures() -> PathBuf {
    shipped_assets().join("textures")
}

/// Loads and checks every keyed state of `survey` in `textures`, printing each state's numbers
/// (per frame for the review's hard units, plan §6 T-2), and returns the states with findings.
fn check_every_keyed_state(
    survey: &Survey,
    textures: &Path,
    videos: &Path,
    style: &MediaStyle,
) -> Vec<(String, Vec<Finding>)> {
    let mut failing = Vec::new();
    let mut atlases: BTreeMap<&str, Vec<SliceKey>> = BTreeMap::new();
    for entry in survey.keyed() {
        atlases
            .entry(&entry.atlas)
            .or_default()
            .push(entry.slot.expect("a keyed entry names its slice"));
    }
    for (atlas, slots) in atlases {
        let record = MediaProvenance::load(&textures.join(format!("{atlas}.provenance.ron")))
            .expect("record loads");
        let png = load_atlas(textures, atlas).expect("atlas decodes");
        for slot in slots {
            let state = load_keyed_state(StateSource {
                record: &record,
                slot,
                atlas: &png,
                videos_dir: videos,
                style,
            })
            .unwrap_or_else(|error| panic!("{atlas} {slot}: {error}"));
            let check = check_state(&state).expect("the reference computes");
            println!(
                "{}",
                asset_baker::matte_sheet::summary_text(
                    &Survey::default(),
                    std::slice::from_ref(&check)
                )
                .lines()
                .nth(3)
                .unwrap_or_default()
            );
            if REVIEW_HARD_UNITS.contains(&atlas) {
                for frame in &check.frames {
                    println!(
                        "    T-2 {atlas} {slot} frame {}: {:.4} of {} interior px opaque",
                        frame.frame,
                        frame.interior_opaque_share(),
                        frame.interior_px
                    );
                }
            }
            let findings = check.findings();
            if !findings.is_empty() {
                failing.push((format!("{atlas} {slot}"), findings));
            }
        }
    }
    failing
}

/// T-2 to T-8 on the shipped atlases. Every state of every atlas is surveyed. A keyed state
/// must pass T-2 to T-7 against the reference; a state that is not keyed is **listed** with
/// its reason (on today's atlases: every one, since none is keyed before WP-M4), and what can
/// be checked of it is: its frames in the atlas are fully opaque, so nothing transparent hides
/// behind a missing record. No record may contradict today's `media_style.ron` (T-8).
#[test]
fn t2_to_t8_hold_on_every_keyed_shipped_state_and_every_other_state_is_listed_and_opaque() {
    let style = shipped_style();
    let textures = shipped_textures();
    let survey = survey(&textures, &style.matte).expect("the shipped atlases survey");
    let manifests = std::fs::read_dir(&textures)
        .expect("textures")
        .filter(|entry| {
            entry
                .as_ref()
                .expect("entry")
                .file_name()
                .to_string_lossy()
                .ends_with(".flipbook.ron")
        })
        .count();
    let atlases: std::collections::BTreeSet<&str> =
        survey.entries.iter().map(|e| e.atlas.as_str()).collect();
    assert_eq!(atlases.len(), manifests, "every atlas is surveyed");

    let problems: Vec<String> = survey.problems().map(ToString::to_string).collect();
    assert!(problems.is_empty(), "T-8: {problems:#?}");

    let listed: Vec<&SurveyEntry> = survey.not_keyed().collect();
    println!(
        "T-2 to T-7 skipped by data for {} of {} states (not keyed; listed, never passed):",
        listed.len(),
        survey.entries.len()
    );
    let mut opaque_checked = BTreeMap::new();
    for entry in &listed {
        println!("  {entry}");
        let atlas = opaque_checked
            .entry(entry.atlas.clone())
            .or_insert_with(|| load_atlas(&textures, &entry.atlas).expect("atlas decodes"));
        let translucent = atlas.pixels().filter(|p| p[3] != u8::MAX).count();
        assert_eq!(
            translucent, 0,
            "{entry}: a state without a Keyed record must be opaque in its atlas"
        );
    }
    let keyed = survey.keyed().count();
    println!("T-2 to T-7 run on {keyed} keyed states.");
    assert_eq!(keyed + listed.len(), survey.entries.len());
    let failing =
        check_every_keyed_state(&survey, &textures, &shipped_assets().join("videos"), &style);
    assert!(failing.is_empty(), "{failing:#?}");
}

/// Frames of the synthetic clip: one loop.
const SYNTHETIC_FRAMES: u32 = 16;

/// A synthetic unit filmed on the house key: a shaded grey body with an enclosed hole the
/// backdrop shows through, a dark plate on its silhouette edge (review finding F-1), and a red
/// part. It sways a few pixels in a closed loop over [`SYNTHETIC_FRAMES`] frames, as an idle
/// does, so the bake's seam cross-fade blends near-identical frames; it stays inside the centre
/// square of the frame with R-3's margin, so it keys under either framing. 1280×720.
fn synthetic_unit_frame(frame: u32, key: [u8; 3]) -> image::RgbaImage {
    let phase = std::f64::consts::TAU * f64::from(frame) / f64::from(SYNTHETIC_FRAMES);
    let (cx, cy) = (640.0 + 6.0 * phase.sin(), 360.0 - 4.0 * phase.cos());
    image::RgbaImage::from_fn(1280, 720, |x, y| {
        let (dx, dy) = (f64::from(x) - cx, f64::from(y) - cy);
        let body = (dx / 180.0).powi(2) + (dy / 150.0).powi(2) <= 1.0;
        let hole = (dx + 60.0).powi(2) + (dy + 20.0).powi(2) <= 45.0_f64.powi(2);
        let plate = (-250.0..=-160.0).contains(&dx) && (-35.0..=35.0).contains(&dy);
        let red = (dx - 90.0).powi(2) + (dy - 40.0).powi(2) <= 45.0_f64.powi(2);
        let colour = if plate {
            [0x20, 0x20, 0x20]
        } else if body && !hole {
            if red {
                [200, 40, 30]
            } else {
                let shade = (150.0 - 0.3 * dy + 0.1 * dx).clamp(60.0, 230.0) as u8;
                [shade, shade, shade.saturating_sub(10)]
            }
        } else {
            key
        };
        image::Rgba([colour[0], colour[1], colour[2], 255])
    })
}

/// Bakes the synthetic unit as `slug`'s Idle at 512 px and 15 fps through `bake-unit-videos`
/// into `root` (with `videos` and `textures`).
fn bake_synthetic_unit(root: &Path, slug: &str) {
    let key = house_key();
    let frames: Vec<image::RgbaImage> = (0..SYNTHETIC_FRAMES)
        .map(|f| synthetic_unit_frame(f, key))
        .collect();
    let clip =
        common::loop_clip::encode_clip(&root.join("videos"), &format!("{slug}_idle.mp4"), &frames);
    let output = common::cli::baker()
        .args(["bake-unit-videos", "--unit", slug, "--idle"])
        .arg(&clip)
        .arg("--videos-dir")
        .arg(root.join("videos"))
        .arg("--output-dir")
        .arg(root.join("textures"))
        .args(["--legacy-veo", &format!("idle={LEGACY_COMMIT}")])
        .args(["--size", "512", "--fps", "15"])
        .output()
        .expect("run baker");
    assert!(output.status.success(), "{}", common::cli::text(&output));
}

/// The synthetic bundle's directory: a temporary one, or `MATTE_V2_KEEP_DIR` when set, so the
/// contact sheet of the proof can be looked at (written outside the repository by the caller).
fn synthetic_root() -> (Option<tempfile::TempDir>, PathBuf) {
    kept_root(None)
}

/// A temporary bundle directory, or `MATTE_V2_KEEP_DIR` (joined with `sub` when given) when set.
fn kept_root(sub: Option<&str>) -> (Option<tempfile::TempDir>, PathBuf) {
    if let Some(dir) = std::env::var_os("MATTE_V2_KEEP_DIR") {
        let dir = sub.map_or_else(|| PathBuf::from(&dir), |sub| Path::new(&dir).join(sub));
        for sub in ["videos", "textures"] {
            std::fs::create_dir_all(dir.join(sub)).expect("dir");
        }
        return (None, dir);
    }
    let root = work_root();
    let path = root.path().to_path_buf();
    (Some(root), path)
}

/// The findings of `state` with its matted frames changed by `edit`.
fn findings_after(state: &KeyedState, edit: impl Fn(&mut Vec<image::RgbaImage>)) -> Vec<Finding> {
    let mut tampered = state.clone();
    edit(&mut tampered.matted);
    check_state(&tampered).expect("checks").findings()
}

/// The proof of T-2 to T-8 and the contact sheet on a synthetic keyed atlas (no owner clip on
/// `#FF00AA` exists yet): the production bake of a clip on the house key passes every bound
/// against the reference, its record is `Keyed` with today's spec, `matte-sheet` writes its
/// page and summary; and each failure of the review, done to the atlas by hand, is caught by
/// its test: a hollow torso (T-2, T-3, T-5), the dark plate cut away (T-4, F-1), a backdrop
/// patch kept (T-6), a flicker (T-7) and an almost transparent unit (T-5, `cloak_gunship`).
#[test]
fn t2_to_t8_and_the_contact_sheet_on_a_synthetic_keyed_atlas_and_each_failure_is_caught() {
    let style = shipped_style();
    let slug = common::cli::combat_unit(&common::cli::shipped_catalog());
    let (_guard, root) = synthetic_root();
    bake_synthetic_unit(&root, &slug);
    let textures = root.join("textures");
    let videos = root.join("videos");
    let survey = survey(&textures, &style.matte).expect("survey");
    assert_eq!(survey.keyed().count(), 1, "{:#?}", survey.entries);
    let failing = check_every_keyed_state(&survey, &textures, &videos, &style);
    assert!(
        failing.is_empty(),
        "the production matte fails its own tests: {failing:#?}"
    );

    let record = record(&root, &slug);
    let png = load_atlas(&textures, &slug).expect("atlas");
    let state = load_keyed_state(StateSource {
        record: &record,
        slot: SliceKey::Action(AnimState::Idle),
        atlas: &png,
        videos_dir: &videos,
        style: &style,
    })
    .expect("loads");
    let check = check_state(&state).expect("checks");
    let first = &check.frames[0];
    assert!(first.interior_px > 10_000, "{first:?}");
    assert!(
        first.dark_interior_px > 500,
        "the plate is in the interior: {first:?}"
    );
    assert!(first.edge_unit_px > 500, "{first:?}");
    assert!(first.far_background_px > 50_000, "{first:?}");
    assert!(check.temporal.steady_px > 100_000, "{:?}", check.temporal);

    sheet_on(&root, &slug);
    tampered_atlases_are_caught(&state);
}

/// `matte-sheet` on the synthetic bundle: one page of two rows of five tiles, a summary that
/// passes; and the command refuses to write into the bundle.
fn sheet_on(root: &Path, slug: &str) {
    let out = root.join("sheet");
    let sheet = |out: &Path| {
        common::cli::baker()
            .arg("matte-sheet")
            .arg("--out")
            .arg(out)
            .arg("--textures-dir")
            .arg(root.join("textures"))
            .arg("--videos-dir")
            .arg(root.join("videos"))
            .output()
            .expect("run baker")
    };
    let output = sheet(&out);
    assert!(output.status.success(), "{}", common::cli::text(&output));
    let summary = std::fs::read_to_string(out.join("summary.txt")).expect("summary");
    println!("{summary}");
    assert!(summary.contains(&format!("{slug} idle: T-2")), "{summary}");
    assert!(summary.contains(" - pass"), "{summary}");
    let page = image::open(out.join(format!("{slug}.png")))
        .expect("page")
        .to_rgba8();
    assert_eq!(page.width(), 512 * 5);
    assert_eq!(page.height() % 2, 0, "two rows of equal height");

    let inside = sheet(
        &shipped_assets()
            .join("textures")
            .join("matte-sheet-must-not-exist"),
    );
    assert!(!inside.status.success());
    assert!(
        String::from_utf8_lossy(&inside.stderr).contains("inside the asset bundle"),
        "{}",
        common::cli::text(&inside)
    );
    assert!(!shipped_assets()
        .join("textures")
        .join("matte-sheet-must-not-exist")
        .exists());
}

/// Each review failure, done to the synthetic atlas's frames, is caught by its test.
fn tampered_atlases_are_caught(state: &KeyedState) {
    let (width, height) = state.matted[0].dimensions();
    let interior: Vec<(u32, u32)> = {
        let key = asset_baker::matte_check::reference_key(state).expect("key");
        let reference = ReferenceFrame::of(&state.observed[0], &key);
        (0..height)
            .flat_map(|y| (0..width).map(move |x| (x, y)))
            .filter(|(x, y)| reference.interior[(y * width + x) as usize])
            .collect()
    };
    let (cx, cy) = interior[interior.len() / 2];
    let hollow = findings_after(state, |frames| {
        for y in cy - 15..cy + 15 {
            for x in cx - 15..cx + 15 {
                frames[0].put_pixel(x, y, image::Rgba([0, 0, 0, 0]));
            }
        }
    });
    assert!(
        hollow
            .iter()
            .any(|f| matches!(f, Finding::InteriorNotOpaque { frame: 0, .. })),
        "{hollow:?}"
    );
    assert!(
        hollow
            .iter()
            .any(|f| matches!(f, Finding::InteriorHole { frame: 0, .. })),
        "{hollow:?}"
    );
    assert!(
        hollow
            .iter()
            .any(|f| matches!(f, Finding::InteriorMinimum { frame: 0, .. })),
        "{hollow:?}"
    );

    let plate_cut = findings_after(state, |frames| {
        for (x, y, pixel) in frames[0].enumerate_pixels_mut() {
            let observed = state.observed[0].get_pixel(x, y);
            if observed[0] < 0x30 && observed[1] < 0x30 && observed[2] < 0x30 {
                *pixel = image::Rgba([0, 0, 0, 0]);
            }
        }
    });
    assert!(
        plate_cut
            .iter()
            .any(|f| matches!(f, Finding::DarkNotOpaque { frame: 0, .. })),
        "{plate_cut:?}"
    );
    assert!(
        plate_cut
            .iter()
            .any(|f| matches!(f, Finding::EdgeNotOpaque { frame: 0, .. })),
        "{plate_cut:?}"
    );

    let kept = findings_after(state, |frames| {
        for y in 0..10 {
            for x in 0..10 {
                frames[0].put_pixel(x, y + height / 2, image::Rgba([40, 40, 60, 255]));
            }
        }
    });
    assert!(
        kept.iter()
            .any(|f| matches!(f, Finding::BackdropKept { frame: 0, .. })),
        "{kept:?}"
    );

    let flicker = findings_after(state, |frames| {
        frames[1].put_pixel(0, 0, image::Rgba([0, 0, 0, 200]));
    });
    assert!(
        flicker.iter().any(|f| matches!(f, Finding::Flicker { .. })),
        "{flicker:?}"
    );

    let faint = findings_after(state, |frames| {
        for pixel in frames[2].pixels_mut() {
            pixel[3] /= 8;
        }
    });
    assert!(
        faint
            .iter()
            .any(|f| matches!(f, Finding::MeanOff { frame: 2, .. })),
        "{faint:?}"
    );
    assert!(
        faint
            .iter()
            .any(|f| matches!(f, Finding::CoverageNotRecorded { .. })),
        "{faint:?}"
    );
}

// --- Amendment 2 (WP-M2b): the edge fixture and E-1 to E-4 ------------------------------------

/// Width and height of the edge fixture's source frame.
const EDGE_SOURCE: (u32, u32) = (1280, 720);

/// The red part of the edge fixture (Amendment 2, A2.8).
const EDGE_RED: [u8; 3] = [200, 40, 30];

/// The violet part of the edge fixture (Amendment 2, A2.8).
const EDGE_VIOLET: [u8; 3] = [143, 0, 255];

/// The dark plate (review finding F-1, as WP-M3's fixture).
const EDGE_PLATE: [u8; 3] = [0x20, 0x20, 0x20];

/// The antenna's grey.
const EDGE_ANTENNA: [u8; 3] = [160, 160, 150];

/// The parts of the edge fixture, one per source pixel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EdgePart {
    Key,
    Body,
    Plate,
    Red,
    Violet,
    Antenna,
}

impl EdgePart {
    /// The part's bit in a [`EdgeTruth::parts`] mask.
    fn bit(self) -> u8 {
        1 << (self as u8)
    }
}

/// The part at source pixel `(x, y)` of the edge fixture: a shaded grey body (an ellipse of
/// 180×150 px about the frame centre) with a hole, a dark plate on its left silhouette edge, a
/// red and a violet disc that both cross its edge, and a grey antenna 5 source pixels wide (2 px
/// at a 512 px bake) rising from its top. Edges are hard: every source pixel is one part.
fn edge_part(x: u32, y: u32) -> EdgePart {
    let (dx, dy) = (f64::from(x) - 640.0, f64::from(y) - 360.0);
    let disc = |cx: f64, cy: f64, r: f64| (dx - cx).powi(2) + (dy - cy).powi(2) <= r * r;
    let body = (dx / 180.0).powi(2) + (dy / 150.0).powi(2) <= 1.0;
    if (-250.0..=-160.0).contains(&dx) && (-35.0..=35.0).contains(&dy) {
        EdgePart::Plate
    } else if disc(172.0, 40.0, 40.0) {
        EdgePart::Red
    } else if disc(-40.0, 146.0, 40.0) {
        EdgePart::Violet
    } else if (700..705).contains(&x) && (100..235).contains(&y) {
        EdgePart::Antenna
    } else if body && !disc(-60.0, -20.0, 45.0) {
        EdgePart::Body
    } else {
        EdgePart::Key
    }
}

/// The encoded sRGB colour of source pixel `(x, y)` on the key `key`.
fn edge_colour(x: u32, y: u32, key: [u8; 3]) -> [u8; 3] {
    match edge_part(x, y) {
        EdgePart::Key => key,
        EdgePart::Plate => EDGE_PLATE,
        EdgePart::Red => EDGE_RED,
        EdgePart::Violet => EDGE_VIOLET,
        EdgePart::Antenna => EDGE_ANTENNA,
        EdgePart::Body => {
            let (dx, dy) = (f64::from(x) - 640.0, f64::from(y) - 360.0);
            let shade = (150.0 - 0.3 * dy + 0.1 * dx).clamp(60.0, 230.0) as u8;
            [shade, shade, shade.saturating_sub(10)]
        }
    }
}

/// The edge fixture's source frame on `key`.
fn edge_frame(key: [u8; 3]) -> image::RgbaImage {
    image::RgbaImage::from_fn(EDGE_SOURCE.0, EDGE_SOURCE.1, |x, y| {
        let [r, g, b] = edge_colour(x, y, key);
        image::Rgba([r, g, b, 255])
    })
}

/// The exact area-filter taps of one axis, `source` to `output` pixels: per output pixel, the
/// source pixels it covers and their integer weights (the rule of
/// `canonical_decode::area_scale`: output `i` covers `[i·S, (i + 1)·S)` in units of `1/D`).
fn exact_taps(source: u32, output: u32) -> Vec<Vec<(u32, u64)>> {
    let (s, d) = (u64::from(source), u64::from(output));
    (0..d)
        .map(|i| {
            let (start, end) = (i * s, (i + 1) * s);
            (start / d..=(end - 1) / d)
                .map(|k| (k as u32, end.min((k + 1) * d) - start.max(k * d)))
                .collect()
        })
        .collect()
}

/// The ground truth of the edge fixture at bake scale: the coverage `α_t` (0 to 1) and the
/// straight encoded colour `F_t = scaled(mask·colour) / α_t` of every output pixel, from the
/// same area filter as the decode's scaler, evaluated without its final rounding so that `F_t`
/// of a faintly covered pixel is not dominated by a rounding step; and which parts each output
/// pixel's area holds.
struct EdgeTruth {
    width: u32,
    height: u32,
    alpha: Vec<f64>,
    colour: Vec<[u8; 3]>,
    parts: Vec<u8>,
}

impl EdgeTruth {
    /// The truth for the decode geometry `geometry` of the fixture on `key`.
    fn of(geometry: asset_baker::framing::DecodeGeometry, key: [u8; 3]) -> Self {
        let crop = geometry.crop;
        let columns = exact_taps(crop.width, geometry.width);
        let rows = exact_taps(crop.height, geometry.height);
        let whole = f64::from(crop.width) * f64::from(crop.height);
        let mut truth = Self {
            width: geometry.width,
            height: geometry.height,
            alpha: Vec::new(),
            colour: Vec::new(),
            parts: Vec::new(),
        };
        for row in &rows {
            for column in &columns {
                let (mut covered, mut premultiplied, mut parts) = (0.0, [0.0_f64; 3], 0_u8);
                for (sy, wy) in row {
                    for (sx, wx) in column {
                        let (x, y) = (crop.x + sx, crop.y + sy);
                        let part = edge_part(x, y);
                        parts |= part.bit();
                        if part != EdgePart::Key {
                            let weight = (wx * wy) as f64;
                            covered += weight;
                            let colour = edge_colour(x, y, key);
                            for c in 0..3 {
                                premultiplied[c] += weight * f64::from(colour[c]);
                            }
                        }
                    }
                }
                truth.alpha.push(covered / whole);
                truth.colour.push(if covered > 0.0 {
                    premultiplied.map(|v| (v / covered).round().clamp(0.0, 255.0) as u8)
                } else {
                    [0, 0, 0]
                });
                truth.parts.push(parts);
            }
        }
        truth
    }

    /// Whether pixel `index` lies within `band` (Chebyshev) of a pixel the unit does not fully
    /// cover (`α_t < 1`): the rim band of the truth.
    fn rim_band(&self, band: u32) -> Vec<bool> {
        let size = (self.width as usize, self.height as usize);
        asset_baker::matte_reference::chebyshev_distance(size, |i| self.alpha[i] < 1.0)
            .into_iter()
            .map(|d| d <= band)
            .collect()
    }
}

/// The house key's OKLab chroma direction under the clip's measured key.
fn keyward(rgb: [u8; 3], key_oklab: [f32; 3]) -> f32 {
    let direction = asset_baker::matte_check::key_direction(key_oklab).expect("the key has chroma");
    asset_baker::matte_check::keyward_chroma(rgb, direction)
}

/// One measured path of the edge fixture: the stored frame and its truth.
struct EdgeCase<'a> {
    name: &'a str,
    stored: &'a image::RgbaImage,
    truth: &'a EdgeTruth,
    measurement: &'a asset_baker::matte::KeyMeasurement,
    spec: &'a MatteSpec,
}

/// E-1's measure: the visible rim pixels with `α_t > 0` whose key-ward chroma exceeds the
/// truth's by more than 0.01, and the largest excess with its pixel.
fn e1_rim_chroma(case: &EdgeCase<'_>) -> (usize, usize, f32, (u32, u32)) {
    let band = case.truth.rim_band(case.spec.despill_band_px + 1);
    let (mut checked, mut over, mut worst, mut at) = (0, 0, f32::NEG_INFINITY, (0, 0));
    for (index, pixel) in case.stored.pixels().enumerate() {
        if !band[index] || case.truth.alpha[index] <= 0.0 || pixel[3] == 0 {
            continue;
        }
        checked += 1;
        let key = case.measurement.key_oklab;
        let excess =
            keyward([pixel[0], pixel[1], pixel[2]], key) - keyward(case.truth.colour[index], key);
        if excess > worst {
            worst = excess;
            at = (
                index as u32 % case.truth.width,
                index as u32 / case.truth.width,
            );
        }
        over += usize::from(excess > 0.01);
    }
    (checked, over, worst, at)
}

/// Linear light of `a·F + (1 − a)·G`.
fn composite(alpha: f64, colour: [u8; 3], ground: [u8; 3]) -> [f32; 3] {
    use asset_baker::canonical_decode::colour::srgb_to_linear;
    [0, 1, 2].map(|c| {
        (alpha * f64::from(srgb_to_linear(colour[c]))
            + (1.0 - alpha) * f64::from(srgb_to_linear(ground[c]))) as f32
    })
}

/// E-2's measure over one ground: the mean and 99th percentile OKLab difference between the
/// stored and the true composite over the truth's rim band, and the ten worst pixels. The band's
/// pure backdrop, transparent in both the truth and the matte, is left out: it holds no edge,
/// and the frame's backdrop would otherwise dilute the mean and the percentile.
fn e2_composite(case: &EdgeCase<'_>, ground: [u8; 3]) -> (f64, f32, Vec<(f32, u32, u32)>) {
    use asset_baker::canonical_decode::colour::{oklab_distance, oklab_from_linear};
    let band = case.truth.rim_band(case.spec.despill_band_px + 1);
    let mut errors: Vec<(f32, u32, u32)> = Vec::new();
    for (index, pixel) in case.stored.pixels().enumerate() {
        if !band[index] || (case.truth.alpha[index] <= 0.0 && pixel[3] == 0) {
            continue;
        }
        let stored = composite(
            f64::from(pixel[3]) / 255.0,
            [pixel[0], pixel[1], pixel[2]],
            ground,
        );
        let truth = composite(case.truth.alpha[index], case.truth.colour[index], ground);
        let error = oklab_distance(oklab_from_linear(stored), oklab_from_linear(truth));
        let width = case.truth.width;
        errors.push((error, index as u32 % width, index as u32 / width));
    }
    errors.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mean = errors.iter().map(|e| f64::from(e.0)).sum::<f64>() / errors.len().max(1) as f64;
    let p99 = errors[errors.len() / 100].0;
    (mean, p99, errors.into_iter().take(10).collect())
}

/// E-3's measure for `part`: rim pixels whose covered area is only `part`, with `α_t ≥ 0.5`
/// and visible: how many, how many lose more than 0.02 of key-ward chroma or keep less than
/// 0.9 of the truth's chroma, and the worst key-ward loss and chroma ratio.
fn e3_genuine_colour(case: &EdgeCase<'_>, part: EdgePart) -> (usize, usize, f32, f32) {
    use asset_baker::canonical_decode::colour::oklab_from_srgb;
    let band = case.truth.rim_band(case.spec.despill_band_px + 1);
    let only = part.bit() | EdgePart::Key.bit();
    let (mut checked, mut failing, mut worst_loss, mut worst_ratio) = (0, 0, 0.0_f32, f32::MAX);
    for (index, pixel) in case.stored.pixels().enumerate() {
        let parts = case.truth.parts[index];
        let ours = parts & part.bit() != 0 && parts & !only == 0;
        if !band[index] || !ours || case.truth.alpha[index] < 0.5 || pixel[3] == 0 {
            continue;
        }
        checked += 1;
        let stored = [pixel[0], pixel[1], pixel[2]];
        let key = case.measurement.key_oklab;
        let loss = keyward(case.truth.colour[index], key) - keyward(stored, key);
        let chroma = |rgb| {
            let lab = oklab_from_srgb(rgb);
            (lab[1] * lab[1] + lab[2] * lab[2]).sqrt()
        };
        let ratio = chroma(stored) / chroma(case.truth.colour[index]);
        worst_loss = worst_loss.max(loss);
        worst_ratio = worst_ratio.min(ratio);
        failing += usize::from(loss > 0.02 || ratio < 0.9);
    }
    (checked, failing, worst_loss, worst_ratio)
}

/// E-1 to E-3 on one path: prints every measure, then asserts the bounds of Amendment 2.
/// `exact_mix` adds E-2's library-path bound `p99 ≤ t₀ + rim_fit_margin`.
fn assert_edge_bounds(case: &EdgeCase<'_>, ground: [u8; 3], exact_mix: bool) {
    let (checked, over, worst, at) = e1_rim_chroma(case);
    println!(
        "E-1 {}: {over} of {checked} visible rim px over kappa_t + 0.01; largest excess {worst:.4} at {at:?}",
        case.name
    );
    let mut failures = Vec::new();
    if over > 0 {
        failures.push(format!(
            "E-1: {over} px, largest excess {worst:.4} at {at:?}"
        ));
    }
    let fit_bound = case.measurement.ramp_start + case.spec.rim_fit_margin;
    for (label, background) in [("ground", ground), ("black", [0, 0, 0])] {
        let (mean, p99, worst) = e2_composite(case, background);
        println!(
            "E-2 {} over {label}: mean {mean:.4}, p99 {p99:.4}; ten worst {worst:?}",
            case.name
        );
        if mean > 0.01 || p99 > 0.04 || (exact_mix && p99 > fit_bound) {
            failures.push(format!(
                "E-2 over {label}: mean {mean:.4} (bound 0.01), p99 {p99:.4} (bound 0.04{})",
                if exact_mix {
                    format!(", and {fit_bound:.4}")
                } else {
                    String::new()
                }
            ));
        }
    }
    for part in [EdgePart::Red, EdgePart::Violet] {
        let (checked, failing, loss, ratio) = e3_genuine_colour(case, part);
        println!(
            "E-3 {} {part:?}: {failing} of {checked} rim px fail; largest kappa loss {loss:.4}, least chroma ratio {ratio:.3}",
            case.name
        );
        assert!(checked > 20, "E-3 {part:?}: too few rim pixels ({checked})");
        if failing > 0 {
            failures.push(format!(
                "E-3 {part:?}: {failing} px, kappa loss {loss:.4}, chroma ratio {ratio:.3}"
            ));
        }
    }
    assert!(failures.is_empty(), "{}: {failures:#?}", case.name);
}

/// The edge fixture through the library: the source frame scaled by the decode's own area
/// scaler to the letterbox geometry of a 512 px bake (1280×720 to 512×288), keyed by
/// `matte::key_clip` with the shipped spec. Every edge is an exact encoded-space two-colour mix.
fn edge_library_path(style: &MediaStyle) -> (image::RgbaImage, asset_baker::matte::KeyedClip) {
    let geometry = asset_baker::BakeFraming::Letterbox {
        feather_permille: 0,
    }
    .decode_geometry(EDGE_SOURCE.0, EDGE_SOURCE.1, 512);
    let source = edge_frame(style.matte.key.srgb);
    let rgb: Vec<u8> = source.pixels().flat_map(|p| [p[0], p[1], p[2]]).collect();
    let observed = asset_baker::canonical_decode::area_scale::AreaScaler::new(
        EDGE_SOURCE,
        (geometry.width, geometry.height),
    )
    .expect("scaler")
    .scale(&rgb)
    .expect("scales");
    let keyed = asset_baker::matte::key_clip(
        std::slice::from_ref(&observed),
        &style.matte.key,
        &style.matte,
        "edge fixture",
    )
    .expect("the edge fixture keys");
    (observed, keyed)
}

/// E-1 to E-3 on the library path (Amendment 2, A2.8).
#[test]
fn e1_to_e3_hold_on_the_edge_fixture_through_the_library() {
    let style = shipped_style();
    let (observed, keyed) = edge_library_path(&style);
    let geometry = asset_baker::BakeFraming::Letterbox {
        feather_permille: 0,
    }
    .decode_geometry(EDGE_SOURCE.0, EDGE_SOURCE.1, 512);
    let truth = EdgeTruth::of(geometry, style.matte.key.srgb);
    assert_eq!(
        (truth.width, truth.height),
        observed.dimensions(),
        "the truth has the bake's geometry"
    );
    let ground = asset_baker::matte_sheet::ground_colour(&shipped_assets()).expect("ground");
    assert_edge_bounds(
        &EdgeCase {
            name: "library",
            stored: &keyed.frames[0],
            truth: &truth,
            measurement: &keyed.measurement,
            spec: &style.matte,
        },
        ground,
        true,
    );
}

/// Frames of the static edge clip.
const EDGE_CLIP_FRAMES: u32 = 8;

/// An identity that publishes Idle and is letterboxed by the shipped framing policy, so its
/// 512 px bake has the library path's geometry (1280×720 to 512×288) and the antenna is 2 px
/// wide in both paths.
fn letterboxed_identity(style: &MediaStyle) -> String {
    let catalog = common::cli::shipped_catalog();
    let slug = catalog
        .archetypes()
        .find(|archetype| {
            let idle = catalog
                .publishable_actions(archetype)
                .iter()
                .any(|state| state == AnimState::Idle);
            let framing = style.framing.framing_for(&archetype.slug, &archetype.shape);
            idle && matches!(framing, asset_baker::BakeFraming::Letterbox { .. })
        })
        .map(|archetype| archetype.slug.clone())
        .expect("the shipped catalog has a letterboxed identity that publishes Idle");
    slug
}

/// Bakes the edge fixture, repeated as a static lossless 4:2:0 H.264 clip, as `slug`'s Idle at
/// 512 px and 15 fps through `bake-unit-videos` into `root`, and returns the keyed state.
fn bake_edge_clip(root: &Path, slug: &str, style: &MediaStyle) -> (MediaProvenance, KeyedState) {
    let frame = edge_frame(style.matte.key.srgb);
    let frames = vec![frame; EDGE_CLIP_FRAMES as usize];
    let clip =
        common::loop_clip::encode_clip(&root.join("videos"), &format!("{slug}_idle.mp4"), &frames);
    let output = common::cli::baker()
        .args(["bake-unit-videos", "--unit", slug, "--idle"])
        .arg(&clip)
        .arg("--videos-dir")
        .arg(root.join("videos"))
        .arg("--output-dir")
        .arg(root.join("textures"))
        .args(["--legacy-veo", &format!("idle={LEGACY_COMMIT}")])
        .args(["--size", "512", "--fps", "15"])
        .output()
        .expect("run baker");
    assert!(output.status.success(), "{}", common::cli::text(&output));
    let record = record(root, slug);
    let png = load_atlas(&root.join("textures"), slug).expect("atlas");
    let state = load_keyed_state(StateSource {
        record: &record,
        slot: SliceKey::Action(AnimState::Idle),
        atlas: &png,
        videos_dir: &root.join("videos"),
        style,
    })
    .expect("the edge clip is keyed");
    (record, state)
}

/// E-1 to E-3 on the bake path (Amendment 2, A2.8): the static clip carries real 4:2:0 chroma.
/// The seam repair of a static clip is the identity (the plan's **verify**): every kept frame
/// equals frame 0 byte for byte, and the scale lock enlarged nothing.
#[test]
fn e1_to_e3_hold_on_the_edge_fixture_through_the_bake() {
    let style = shipped_style();
    let slug = letterboxed_identity(&style);
    let (_guard, root) = kept_root(Some("edge"));
    let (record, state) = bake_edge_clip(&root, &slug, &style);
    let idle = &record.states[&AnimState::Idle];
    println!(
        "bake path: framing {:?}, seam {:?}",
        record.bake.framing, idle.seam
    );
    assert_eq!(idle.seam.map(|seam| seam.scale_permille), Some(0));
    for (index, frame) in state.observed.iter().enumerate() {
        assert!(
            *frame == state.observed[0],
            "kept frame {index} differs from frame 0: the seam repair is not the identity"
        );
    }
    let geometry =
        record
            .bake
            .framing
            .decode_geometry(EDGE_SOURCE.0, EDGE_SOURCE.1, record.bake.frame_size);
    let truth = EdgeTruth::of(geometry, style.matte.key.srgb);
    assert_eq!((truth.width, truth.height), state.matted[0].dimensions());
    let ground = asset_baker::matte_sheet::ground_colour(&shipped_assets()).expect("ground");
    assert_edge_bounds(
        &EdgeCase {
            name: "bake",
            stored: &state.matted[0],
            truth: &truth,
            measurement: &state.measurement,
            spec: &style.matte,
        },
        ground,
        false,
    );
}

/// The plan's **verify** of Amendment 2 (A2.8): the seam repair's cross-fade returns identical
/// frames byte for byte, for every byte value of every channel and every allowed length, so a
/// static clip's kept frames are its decoded frames, whatever cross-fade its state declares.
#[test]
fn the_cross_fade_of_identical_frames_is_the_identity() {
    let frame = image::RgbaImage::from_fn(256, 3, |x, y| {
        let byte = x as u8;
        let mut pixel = [byte.wrapping_add(85 * y as u8); 4];
        pixel[3] = 255;
        pixel[y as usize] = byte;
        image::Rgba(pixel)
    });
    for crossfade in 1..=usize::from(asset_baker::prompts::MAX_CROSSFADE_FRAMES) {
        let mut frames = vec![frame.clone(); crossfade + 2];
        asset_baker::loop_metrics::crossfade_into_first(&mut frames, crossfade)
            .expect("the cross-fade runs");
        for (index, blended) in frames.iter().enumerate() {
            assert!(
                *blended == frame,
                "{crossfade} frames: frame {index} changed"
            );
        }
    }
}

/// E-4 (Amendment 2, A2.8): on the bake path, the rim cases are counted, no-donor pixels lie
/// only within `foreground_radius_px` of the antenna, and fitted pixels are at least 90 % of the
/// rim pixels away from the antenna and the plate junction.
#[test]
fn e4_rim_cases_are_counted_and_no_donor_pixels_stay_at_the_antenna() {
    use asset_baker::matte::RimCase;
    let style = shipped_style();
    let slug = letterboxed_identity(&style);
    let root = work_root();
    let (record, state) = bake_edge_clip(root.path(), &slug, &style);
    let geometry =
        record
            .bake
            .framing
            .decode_geometry(EDGE_SOURCE.0, EDGE_SOURCE.1, record.bake.frame_size);
    let truth = EdgeTruth::of(geometry, style.matte.key.srgb);
    let (_, cases) = asset_baker::matte::key_frame_with_cases(
        &state.observed[0],
        &state.measurement,
        &style.matte,
        ("edge fixture", 0),
    )
    .expect("keys");
    let size = (truth.width as usize, truth.height as usize);
    let radius = style.matte.foreground_radius_px;
    let near = |test: &dyn Fn(u8) -> bool| {
        asset_baker::matte_reference::chebyshev_distance(size, |i| test(truth.parts[i]))
            .into_iter()
            .map(|d| d <= radius)
            .collect::<Vec<bool>>()
    };
    let antenna = near(&|parts| parts & EdgePart::Antenna.bit() != 0);
    let junction_bits = EdgePart::Plate.bit() | EdgePart::Body.bit() | EdgePart::Key.bit();
    let junction = near(&|parts| parts & junction_bits == junction_bits);
    let mut counts = asset_baker::matte::RimCounts::default();
    let mut away = asset_baker::matte::RimCounts::default();
    let mut stray_no_donor = Vec::new();
    for (index, case) in cases.iter().enumerate() {
        counts.add(*case);
        if *case == RimCase::NoDonor && !antenna[index] {
            stray_no_donor.push((index % size.0, index / size.0));
        }
        if !antenna[index] && !junction[index] {
            away.add(*case);
        }
    }
    let share = away.fitted as f64 / away.total().max(1) as f64;
    println!(
        "E-4 bake: rim {counts:?}; away from the antenna and the plate junction {away:?}, fitted share {share:.4}; no-donor pixels away from the antenna {}",
        stray_no_donor.len()
    );
    assert!(
        stray_no_donor.is_empty(),
        "no-donor pixels away from the antenna: {stray_no_donor:?}"
    );
    assert!(share >= 0.9, "fitted share {share:.4} of {away:?}");
}
