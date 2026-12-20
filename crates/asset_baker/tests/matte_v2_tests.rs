//! Matte v2 end to end (plan `docs/plans/2026-11-30-unit-matte-v2-and-glass-landing.md`, §6).
//!
//! T-1 runs the production bake with the shipped `media_style.ron` spec on dark-backdrop clips of
//! the three kinds the review's hard units were shot as (plan §1), and shows that matte v2
//! refuses each: no hollow atlas can come out of such a clip. The real clips left the bundle
//! with `assets/videos/` (owner decision of 2026-12-16), so T-1's clips are temporary H.264
//! fixtures made by the test. The other tests bake synthetic clips on the declared key,
//! written to temporary directories, through the `bake-unit-videos` command and the library.
//! Nothing under `assets/` is written.
//!
//! T-2 to T-8 (WP-M3) judge the production matte of every keyed state by the independent
//! colour-difference reference (`asset_baker::matte_reference`, D-11): on the shipped atlases,
//! where a state that is not keyed is listed with its reason and, unless it is plated (straight
//! alpha by design), checked to be opaque, and on a
//! synthetic keyed atlas, where each failure of the review, done to the atlas by hand, must be
//! caught. The `matte-sheet` command is run on the synthetic atlas.

#![allow(
    clippy::expect_used,
    clippy::panic,
    clippy::unwrap_used,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    clippy::doc_markdown,
    clippy::many_single_char_names
)]

use asset_baker::ffmpeg_importer::{bake_slices_with_matte, FrameSpec};
use asset_baker::matte::{ClipMatte, KeySpec, MatteError, MatteSpec};
use asset_baker::matte_check::{
    check_state, load_atlas, load_keyed_state, survey, Finding, KeyedState, NotKeyedReason,
    StateSource, Survey, SurveyEntry, SurveyStatus,
};
use asset_baker::matte_reference::ReferenceFrame;
use asset_baker::prompts::SeamRepair;
use asset_baker::provenance::MediaProvenance;
use asset_baker::publishable_actions;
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
/// `2026-11-29-raised-bubble-mist-pillar-review.md`; plan §6 T-2): a keyed state of one of them
/// prints its per-frame interior coverage.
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

/// T-1's backdrop: a dark, neutral grey like the review's dark-backdrop clips (plan §1), far from
/// the house key.
const DARK_BACKDROP: [u8; 3] = [20, 20, 20];

/// The unit's body colour in T-1's fixtures.
const BODY: [u8; 3] = [128, 128, 128];

/// The three kinds of dark-backdrop clip of plan §1's review, made as temporary fixtures.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DarkCase {
    /// A grey unit on a uniform dark backdrop.
    Uniform,
    /// The same on a backdrop that darkens to the left and lightens to the right (the border
    /// p99 of 0.072 to 0.280 that plan §1's uniformity table measured).
    NonUniform,
    /// Dark chitin on a clean dark backdrop (`brood_mite`, R-4 in WP-M2): a patch inside the
    /// unit sits 0.075 (OKLab) from the backdrop.
    DarkSubject,
}

/// The sRGB colour on the line from `key` to `toward` first at least `target` (OKLab) from
/// `key`.
fn colour_at(key: [u8; 3], toward: [u8; 3], target: f32) -> [u8; 3] {
    use asset_baker::canonical_decode::colour::{oklab_distance, oklab_from_srgb};
    let key_lab = oklab_from_srgb(key);
    (1..=1000)
        .map(|step| {
            let t = f64::from(step) / 1000.0;
            let mix = |c: usize| {
                (f64::from(key[c]) + t * (f64::from(toward[c]) - f64::from(key[c]))).round() as u8
            };
            [mix(0), mix(1), mix(2)]
        })
        .find(|colour| oklab_distance(oklab_from_srgb(*colour), key_lab) >= target)
        .expect("the mix reaches the target distance")
}

/// One 640×360 frame of `case`: the unit is a square in the middle, inside the centre crop with
/// R-3's margin, moving one pixel right per frame.
fn dark_frame(case: DarkCase, frame: u32) -> image::RgbaImage {
    let (width, height) = (640_u32, 360_u32);
    let side = if case == DarkCase::DarkSubject {
        180
    } else {
        120
    };
    let (left, top) = ((width - side) / 2 + frame, (height - side) / 2);
    let patch = colour_at(DARK_BACKDROP, BODY, 0.075);
    image::RgbaImage::from_fn(width, height, |x, y| {
        let (ux, uy) = (x.wrapping_sub(left), y.wrapping_sub(top));
        let rgb = if ux < side && uy < side {
            let inner =
                (side / 3..2 * side / 3).contains(&ux) && (side / 3..2 * side / 3).contains(&uy);
            if case == DarkCase::DarkSubject && inner {
                patch
            } else {
                BODY
            }
        } else if case == DarkCase::NonUniform {
            let level = 8 + (64 * x / width) as u8;
            [level, level, level]
        } else {
            DARK_BACKDROP
        };
        image::Rgba([rgb[0], rgb[1], rgb[2], 255])
    })
}

/// Bakes `case`'s temporary clip as an Idle slice through the production bake
/// (`bake_slices_with_matte`) at 128 px, centre crop, under `matte`.
fn bake_dark_case(case: DarkCase, matte: &MatteSpec) -> Result<(), BakerError> {
    let dir = tempfile::tempdir().expect("tempdir");
    let frames: Vec<image::RgbaImage> = (0..8).map(|frame| dark_frame(case, frame)).collect();
    let clip = common::loop_clip::encode_clip(dir.path(), "dark_idle.mp4", &frames);
    let spec = FrameSpec {
        size: 128,
        fps: common::loop_clip::CLIP_FPS,
        framing: asset_baker::BakeFraming::CenterCrop,
        budget: asset_baker::frame_budget::AtlasFrameBudget::LAYER_LIMIT_ONLY,
    };
    let out = tempfile::tempdir().expect("tempdir");
    bake_slices_with_matte(
        "dark",
        &[(SliceKey::Action(AnimState::Idle), clip.as_path())],
        out.path(),
        spec,
        &BTreeMap::<AnimState, SeamRepair>::new(),
        Some(matte),
    )
    .map(|_| ())
}

/// The matte error inside a bake error, or a panic naming what came instead.
fn matte_error(result: Result<(), BakerError>, clip: &str) -> MatteError {
    match result {
        Err(BakerError::Matte(error)) => *error,
        Err(other) => panic!("{clip}: refused for another reason: {other}"),
        Ok(()) => panic!("{clip}: was keyed, but it must be refused"),
    }
}

/// T-1: matte v2 refuses dark-backdrop clips through the production bake with the shipped
/// house key: each is refused with R-1 under the house key; with its own measured dark key
/// declared instead, it passes R-1, a non-uniform border is refused with R-2 and dark chitin on
/// the dark backdrop with R-4. No hollow atlas comes out of such a clip.
///
/// The review's real dark-backdrop clips left the bundle when the owner removed
/// `assets/videos/` (2026-12-16), so the three kinds of clip they were (plan §1) are made here as
/// temporary H.264 fixtures, decoded by the real FFmpeg; none is written under `assets/`.
#[test]
fn t1_matte_v2_refuses_dark_backdrop_clips() {
    let style = shipped_style();
    let house = &style.matte;
    for case in [
        DarkCase::Uniform,
        DarkCase::NonUniform,
        DarkCase::DarkSubject,
    ] {
        let label = format!("{case:?}");
        let refused = matte_error(bake_dark_case(case, house), &label);
        let MatteError::KeyMismatch {
            measured_srgb,
            distance,
            ..
        } = refused
        else {
            panic!("{label}: under the house key, R-1 must refuse first: {refused}");
        };
        let mut own = house.clone();
        own.per_clip.insert(
            "dark_idle".to_string(),
            ClipMatte::Key(KeySpec {
                srgb: measured_srgb,
                declared_tolerance: house.key.declared_tolerance,
            }),
        );
        let second = bake_dark_case(case, &own);
        println!(
            "T-1 {label}: house key R-1 (backdrop #{:02x}{:02x}{:02x}, {distance:.3} from the key); own key: {second:?}",
            measured_srgb[0], measured_srgb[1], measured_srgb[2]
        );
        match case {
            DarkCase::Uniform => assert!(
                !matches!(&second, Err(BakerError::Matte(error)) if matches!(**error, MatteError::KeyMismatch { .. })),
                "{label}: its own measured key must pass R-1: {second:?}"
            ),
            DarkCase::NonUniform => {
                let error = matte_error(second, &label);
                assert!(
                    matches!(error, MatteError::BackdropNotUniform { .. }),
                    "{label}: a non-uniform border must be refused by R-2: {error}"
                );
            }
            DarkCase::DarkSubject => {
                let error = matte_error(second, &label);
                assert!(
                    matches!(error, MatteError::KeyInUnit { .. }),
                    "{label}: dark chitin on a dark backdrop must be refused by R-4: {error}"
                );
            }
        }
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
        budget: asset_baker::frame_budget::AtlasFrameBudget::LAYER_LIMIT_ONLY,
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
            // Plan Amendment 5 (Q0158 (a)): T-7 and T-11 are reported, not asserted.
            let reported: Vec<Finding> = check
                .findings()
                .into_iter()
                .filter(Finding::is_reported)
                .collect();
            if !reported.is_empty() {
                println!(
                    "    reported (T-7 bound {:.2} steps, T-11 bound {}): {reported:?}",
                    check.temporal.bound_steps,
                    asset_baker::matte_check::T11_KEYWARD_TOLERANCE
                );
            }
            let findings = check.failures();
            if !findings.is_empty() {
                failing.push((format!("{atlas} {slot}"), findings));
            }
        }
    }
    failing
}

/// Whether a surveyed state was baked from pre-matted alpha plates.
fn is_plated(entry: &SurveyEntry) -> bool {
    matches!(entry.status, SurveyStatus::NotKeyed(NotKeyedReason::Plates))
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
    // Plated states (grey matting plan, Amendment 7, WP-H4) are straight alpha by design: P-1 to
    // P-9, the strict audit and `verify-media` judge them, so only the opaque-route states (not
    // keyed, not plated) must be fully opaque. An atlas ships whole, so none mixes the two.
    let plated_atlases: std::collections::BTreeSet<&str> = listed
        .iter()
        .filter(|entry| is_plated(entry))
        .map(|entry| entry.atlas.as_str())
        .collect();
    let mut opaque_checked = BTreeMap::new();
    for entry in &listed {
        println!("  {entry}");
        if let SurveyStatus::NotKeyed(NotKeyedReason::InterimPlaceholder { donor }) = &entry.status
        {
            // A keyed donor's entry checks the same pixels (D-1 rule 3: a byte copy).
            let png = |name: &str| {
                std::fs::read(textures.join(format!("{name}.png"))).expect("atlas reads")
            };
            assert!(
                png(&entry.atlas) == png(donor),
                "{entry}: a placeholder's atlas is a byte copy of its donor's"
            );
            continue;
        }
        if is_plated(entry) {
            continue;
        }
        assert!(
            !plated_atlases.contains(entry.atlas.as_str()),
            "{entry}: an atlas mixes plated and opaque-route states"
        );
        let atlas = opaque_checked
            .entry(entry.atlas.clone())
            .or_insert_with(|| load_atlas(&textures, &entry.atlas).expect("atlas decodes"));
        let translucent = atlas.pixels().filter(|p| p[3] != u8::MAX).count();
        assert_eq!(
            translucent, 0,
            "{entry}: a state without a Keyed record must be opaque in its atlas"
        );
    }
    assert!(
        !opaque_checked.is_empty(),
        "the opacity check must cover at least one opaque-route atlas"
    );
    println!(
        "Opacity checked on {} opaque-route atlases; {} plated atlases exempt.",
        opaque_checked.len(),
        plated_atlases.len()
    );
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

/// One measured path of the edge fixture: the observed (decoded) frame, the stored frame, its
/// truth, and the clip constants of Amendment 3 (A3.3).
struct EdgeCase<'a> {
    name: &'a str,
    observed: &'a image::RgbaImage,
    stored: &'a image::RgbaImage,
    truth: &'a EdgeTruth,
    measurement: &'a asset_baker::matte::KeyMeasurement,
    spec: &'a MatteSpec,
    /// The luma noise `n_Y` in whole levels (A3.3).
    luma_noise: i64,
    /// The chroma reach `r_c` in bake pixels (A3.3).
    chroma_reach: u32,
}

/// BT.601's luma weights in units of 2⁻¹⁶ (`Kr` 0.299, `Kg` 0.587, `Kb` 0.114): the matrix
/// FFmpeg encodes the fixture's RGB frames with and the decode assumes for an untagged clip.
const LUMA_601: [i64; 3] = [19_595, 38_470, 7_471];

/// One luma level in the units of [`luma`].
const LUMA_LEVEL: i64 = 1 << 16;

/// `Y′` of encoded bytes in units of 2⁻¹⁶ levels.
fn luma(rgb: [u8; 3]) -> i64 {
    (0..3).map(|c| LUMA_601[c] * i64::from(rgb[c])).sum()
}

/// A3.3's luma noise of `frames` against the key bytes `key`: the 99th percentile of
/// `|Y′(p) − Y′(K₈)|` over the border band, in whole levels rounded up, at least 1.
fn luma_noise(frames: &[image::RgbaImage], key: [u8; 3]) -> i64 {
    let mut values = Vec::new();
    for frame in frames {
        let size = frame.dimensions();
        let band = asset_baker::matte::measure::band_px(size.0, size.1);
        for (x, y, pixel) in frame.enumerate_pixels() {
            if asset_baker::matte::measure::in_band(x, y, size, band) {
                values.push((luma([pixel[0], pixel[1], pixel[2]]) - luma(key)).abs());
            }
        }
    }
    values.sort_unstable();
    let p99 = values[(99 * values.len()).div_ceil(100) - 1];
    ((p99 + LUMA_LEVEL - 1) / LUMA_LEVEL).max(1)
}

/// A3.3's chroma reach `⌈2·W_out·(1000 + m) / (1000·W_crop)⌉` for a decode geometry and a
/// scale-lock enlargement of `scale_permille`.
fn chroma_reach(geometry: asset_baker::framing::DecodeGeometry, scale_permille: u32) -> u32 {
    let numerator = 2 * u64::from(geometry.width) * (1000 + u64::from(scale_permille));
    let denominator = 1000 * u64::from(geometry.crop.width);
    numerator.div_ceil(denominator) as u32
}

/// Whether some pixel within Chebyshev distance `reach` of `index` satisfies `test`.
fn within(size: (usize, usize), index: usize, reach: u32, test: impl Fn(usize) -> bool) -> bool {
    let (x, y) = (index % size.0, index / size.0);
    let r = reach as usize;
    (y.saturating_sub(r)..=(y + r).min(size.1 - 1))
        .any(|wy| (x.saturating_sub(r)..=(x + r).min(size.0 - 1)).any(|wx| test(wy * size.0 + wx)))
}

/// A3.7's information-limited truth `α′`: 0 where `α_t ≤ s`, 1 where `α_t ≥ 1 − s`
/// (`s = t₀ / d(F_t)`), and 0 for a truth mix A3.3 classifies as bleed, evaluated on the truth
/// (its encoded mix over the key has the key's luma within `n_Y`, and a fully covered,
/// luma-distinct truth pixel lies within `r_c`).
fn information_limited_alpha(case: &EdgeCase<'_>) -> Vec<f64> {
    use asset_baker::canonical_decode::colour::{oklab_distance, oklab_from_srgb};
    let truth = case.truth;
    let key = case.measurement.key_srgb();
    let key_luma = luma(key);
    let size = (truth.width as usize, truth.height as usize);
    let noise = case.luma_noise * LUMA_LEVEL;
    let distinct =
        |i: usize| truth.alpha[i] >= 1.0 && (luma(truth.colour[i]) - key_luma).abs() > 2 * noise;
    (0..truth.alpha.len())
        .map(|index| {
            let alpha = truth.alpha[index];
            if alpha <= 0.0 || alpha >= 1.0 {
                return alpha;
            }
            let mixed: f64 = (0..3)
                .map(|c| {
                    let value = alpha * f64::from(truth.colour[index][c])
                        + (1.0 - alpha) * f64::from(key[c]);
                    LUMA_601[c] as f64 * value
                })
                .sum();
            let bleed = (mixed - key_luma as f64).abs() <= noise as f64
                && within(size, index, case.chroma_reach, distinct);
            let d = oklab_distance(
                oklab_from_srgb(truth.colour[index]),
                case.measurement.key_oklab,
            );
            let share = f64::from(case.measurement.ramp_start / d);
            if bleed || alpha <= share {
                0.0
            } else if alpha >= 1.0 - share {
                1.0
            } else {
                alpha
            }
        })
        .collect()
}

/// The donors of A2.3 as Amendment 3 restricts them, computed by the test from the production's
/// D-6 alpha: unit pixels at depth 2 or more from `α₆ < 255`, at least `separation_min` from
/// the key, and not bleed candidates (A3.3).
fn donors(case: &EdgeCase<'_>) -> Vec<bool> {
    use asset_baker::matte::alpha::{frame_alpha, FrameScratch, PixelClass};
    let matte = frame_alpha(
        case.observed,
        case.measurement,
        case.spec,
        &mut FrameScratch::default(),
        ("donors", 0),
    )
    .expect("the observed frame keys");
    let size = (
        case.observed.width() as usize,
        case.observed.height() as usize,
    );
    let depth =
        asset_baker::matte_reference::chebyshev_distance(size, |i| matte.alpha[i] < u8::MAX);
    let raw = case.observed.as_raw();
    let rgb = |i: usize| [raw[4 * i], raw[4 * i + 1], raw[4 * i + 2]];
    let key_luma = luma(case.measurement.key_srgb());
    let noise = case.luma_noise * LUMA_LEVEL;
    let distinct =
        |i: usize| matte.alpha[i] == u8::MAX && (luma(rgb(i)) - key_luma).abs() > 2 * noise;
    (0..matte.alpha.len())
        .map(|i| {
            let rim = matte.alpha[i] > 0 && depth[i] <= case.spec.despill_band_px;
            let bleed = rim
                && depth[i] <= case.chroma_reach
                && (luma(rgb(i)) - key_luma).abs() <= noise
                && within(size, i, case.chroma_reach, distinct);
            matte.class[i] == PixelClass::Unit
                && depth[i] >= 2
                && matte.distance[i] >= case.spec.separation_min
                && !bleed
        })
        .collect()
}

/// E-1 as Amendment 3 restates it (A3.7): for visible rim pixels with `α_t > 0`, (strict) where
/// the `foreground_radius_px` window holds at most one non-key part of the truth,
/// `κ(F) ≤ κ(F_t) + 0.01`; (donor) elsewhere, `κ(F) ≤ max κ of the window's donors + 0.01`.
/// Returns (strict checked, strict over, strict worst, donor checked, donor over, donor worst,
/// pixels with no donor in their window).
fn e1_rim_chroma(case: &EdgeCase<'_>) -> [f64; 7] {
    let band = case.truth.rim_band(case.spec.despill_band_px + 1);
    let donor = donors(case);
    let size = (case.truth.width as usize, case.truth.height as usize);
    let key = case.measurement.key_oklab;
    let raw = case.observed.as_raw();
    let observed = |i: usize| [raw[4 * i], raw[4 * i + 1], raw[4 * i + 2]];
    let radius = case.spec.foreground_radius_px;
    let non_key = !EdgePart::Key.bit();
    let mut out = [
        0.0,
        0.0,
        f64::NEG_INFINITY,
        0.0,
        0.0,
        f64::NEG_INFINITY,
        0.0,
    ];
    for (index, pixel) in case.stored.pixels().enumerate() {
        if !band[index] || case.truth.alpha[index] <= 0.0 || pixel[3] == 0 {
            continue;
        }
        let stored = keyward([pixel[0], pixel[1], pixel[2]], key);
        let mut parts = 0_u8;
        let mut bound: Option<f32> = None;
        let (x, y) = (index % size.0, index / size.0);
        let r = radius as usize;
        for wy in y.saturating_sub(r)..=(y + r).min(size.1 - 1) {
            for wx in x.saturating_sub(r)..=(x + r).min(size.0 - 1) {
                let j = wy * size.0 + wx;
                parts |= case.truth.parts[j] & non_key;
                if donor[j] {
                    let k = keyward(observed(j), key);
                    bound = Some(bound.map_or(k, |b: f32| b.max(k)));
                }
            }
        }
        if parts.count_ones() <= 1 {
            let excess = f64::from(stored - keyward(case.truth.colour[index], key));
            out[0] += 1.0;
            out[1] += f64::from(u8::from(excess > 0.01));
            out[2] = out[2].max(excess);
        } else if let Some(bound) = bound {
            let excess = f64::from(stored - bound);
            out[3] += 1.0;
            out[4] += f64::from(u8::from(excess > 0.01));
            out[5] = out[5].max(excess);
        } else {
            out[6] += 1.0;
        }
    }
    out
}

/// Linear light of `a·F + (1 − a)·G`.
fn composite(alpha: f64, colour: [u8; 3], ground: [u8; 3]) -> [f32; 3] {
    use asset_baker::canonical_decode::colour::srgb_to_linear;
    [0, 1, 2].map(|c| {
        (alpha * f64::from(srgb_to_linear(colour[c]))
            + (1.0 - alpha) * f64::from(srgb_to_linear(ground[c]))) as f32
    })
}

/// E-2 over one ground. Returns, over the truth's rim band (less the pure backdrop transparent
/// in both): (raw mean, raw p99) against `α_t` as Amendment 2 measured it, (restated mean,
/// restated p99) against the information-limited truth in excess of the quantisation tolerance
/// `q(p)` (A3.7), and the ten worst restated pixels.
fn e2_composite(case: &EdgeCase<'_>, ground: [u8; 3]) -> ([f64; 4], Vec<(f32, u32, u32)>) {
    use asset_baker::canonical_decode::colour::{oklab_distance, oklab_from_linear};
    let band = case.truth.rim_band(case.spec.despill_band_px + 1);
    let limited = information_limited_alpha(case);
    let lab = |alpha: f64, colour: [u8; 3]| oklab_from_linear(composite(alpha, colour, ground));
    let (mut raw, mut restated): (Vec<f32>, Vec<(f32, u32, u32)>) = (Vec::new(), Vec::new());
    for (index, pixel) in case.stored.pixels().enumerate() {
        if !band[index] || (case.truth.alpha[index] <= 0.0 && pixel[3] == 0) {
            continue;
        }
        let stored = lab(f64::from(pixel[3]) / 255.0, [pixel[0], pixel[1], pixel[2]]);
        let colour = case.truth.colour[index];
        raw.push(oklab_distance(stored, lab(case.truth.alpha[index], colour)));
        let alpha = limited[index];
        let truth = lab(alpha, colour);
        let mut tolerance = 0.0_f32;
        for step in [-1.0, 1.0] {
            let varied = (alpha + step / 255.0).clamp(0.0, 1.0);
            tolerance = tolerance.max(oklab_distance(lab(varied, colour), truth));
            for c in 0..3 {
                let mut shifted = colour;
                shifted[c] = (i16::from(colour[c]) + step as i16).clamp(0, 255) as u8;
                tolerance = tolerance.max(oklab_distance(lab(alpha, shifted), truth));
            }
        }
        let excess = (oklab_distance(stored, truth) - tolerance).max(0.0);
        let width = case.truth.width;
        restated.push((excess, index as u32 % width, index as u32 / width));
    }
    raw.sort_by(|a, b| b.total_cmp(a));
    restated.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mean = |values: &mut dyn Iterator<Item = f32>, n: usize| {
        values.map(f64::from).sum::<f64>() / n.max(1) as f64
    };
    let stats = [
        mean(&mut raw.iter().copied(), raw.len()),
        f64::from(raw[raw.len() / 100]),
        mean(&mut restated.iter().map(|e| e.0), restated.len()),
        f64::from(restated[restated.len() / 100].0),
    ];
    (stats, restated.into_iter().take(10).collect())
}

/// The encoded unmix `K₈ + round((C − K₈)·255/α)` of the observed colour at the stored alpha.
fn encoded_unmix(observed: [u8; 3], key: [u8; 3], alpha: u8) -> [u8; 3] {
    if alpha == 0 || alpha == 255 {
        return observed;
    }
    [0, 1, 2].map(|c| {
        let w = (i64::from(observed[c]) - i64::from(key[c])) * 255;
        let a = i64::from(alpha);
        (i64::from(key[c]) + (2 * w + a).div_euclid(2 * a)).clamp(0, 255) as u8
    })
}

/// E-3 as Amendment 3 restates it, for `part`: rim pixels whose covered area is only `part`,
/// with `α_t ≥ 0.5` and visible, must keep `κ ≥ min(κ(F_t), κ(F_u)) − 0.02` and chroma at least
/// 0.9 of the smaller of the two, with `F_u` the encoded unmix of the observed colour at the
/// stored alpha. Returns (checked, failing, worst κ loss, least chroma ratio).
fn e3_genuine_colour(case: &EdgeCase<'_>, part: EdgePart) -> (usize, usize, f32, f32) {
    use asset_baker::canonical_decode::colour::oklab_from_srgb;
    let band = case.truth.rim_band(case.spec.despill_band_px + 1);
    let only = part.bit() | EdgePart::Key.bit();
    let key = case.measurement.key_oklab;
    let key8 = case.measurement.key_srgb();
    let chroma = |rgb| {
        let lab = oklab_from_srgb(rgb);
        (lab[1] * lab[1] + lab[2] * lab[2]).sqrt()
    };
    let (mut checked, mut failing, mut worst_loss, mut worst_ratio) = (0, 0, 0.0_f32, f32::MAX);
    for (index, pixel) in case.stored.pixels().enumerate() {
        let parts = case.truth.parts[index];
        let ours = parts & part.bit() != 0 && parts & !only == 0;
        if !band[index] || !ours || case.truth.alpha[index] < 0.5 || pixel[3] == 0 {
            continue;
        }
        checked += 1;
        let stored = [pixel[0], pixel[1], pixel[2]];
        let seen = case.observed.get_pixel(
            index as u32 % case.truth.width,
            index as u32 / case.truth.width,
        );
        let unmixed = encoded_unmix([seen[0], seen[1], seen[2]], key8, pixel[3]);
        let truth = case.truth.colour[index];
        let loss = keyward(truth, key).min(keyward(unmixed, key)) - keyward(stored, key);
        let ratio = chroma(stored) / chroma(truth).min(chroma(unmixed));
        worst_loss = worst_loss.max(loss);
        worst_ratio = worst_ratio.min(ratio);
        failing += usize::from(loss > 0.02 || ratio < 0.9);
    }
    (checked, failing, worst_loss, worst_ratio)
}

/// E-5 (A3.7): pixels whose truth area holds only key and that are stored visible, with the
/// first few.
fn e5_halo(case: &EdgeCase<'_>) -> (usize, Vec<(u32, u32, [u8; 4])>) {
    let mut kept = Vec::new();
    for (index, pixel) in case.stored.pixels().enumerate() {
        if case.truth.parts[index] == EdgePart::Key.bit() && pixel[3] != 0 {
            let width = case.truth.width;
            kept.push((index as u32 % width, index as u32 / width, pixel.0));
        }
    }
    let count = kept.len();
    kept.truncate(10);
    (count, kept)
}

/// Version 2's E-2 99th percentiles on the bake path (WP-M2b red first, Amendment 2's measure):
/// a refinement may not be worse than none (A3.7).
const V2_BAKE_P99: [(&str, f64); 2] = [("ground", 0.2141), ("black", 0.6267)];

/// E-1 to E-3 and E-5 on one path as Amendment 3 restates them: prints every measure, then
/// asserts. `library` selects the library path's bounds.
fn assert_edge_bounds(case: &EdgeCase<'_>, ground: [u8; 3], library: bool) {
    let mut failures = Vec::new();
    let e1 = e1_rim_chroma(case);
    println!(
        "E-1 {}: strict {} of {} over (worst {:.4}); donor bound {} of {} over (worst {:.4}); {} without a donor in the window",
        case.name, e1[1], e1[0], e1[2], e1[4], e1[3], e1[5], e1[6]
    );
    if library && e1[1] > 0.0 {
        failures.push(format!("E-1 strict: {} px, worst {:.4}", e1[1], e1[2]));
    }
    if e1[4] > 0.0 {
        failures.push(format!("E-1 donor bound: {} px, worst {:.4}", e1[4], e1[5]));
    }
    let fit_bound = f64::from(case.measurement.ramp_start + case.spec.rim_fit_margin);
    for (label, background) in [("ground", ground), ("black", [0, 0, 0])] {
        let ([raw_mean, raw_p99, mean, p99], worst) = e2_composite(case, background);
        println!(
            "E-2 {} over {label}: restated mean {mean:.4}, p99 {p99:.4}; raw (A2) mean {raw_mean:.4}, p99 {raw_p99:.4}; ten worst restated {worst:?}",
            case.name
        );
        let ground_side = label == "ground";
        let mut broken = Vec::new();
        if (ground_side || !library) && mean > 0.01 {
            broken.push(format!("mean {mean:.4} > 0.01"));
        }
        if library && ground_side && p99 > 0.04 {
            broken.push(format!("p99 {p99:.4} > 0.04"));
        }
        if library && p99 > fit_bound {
            broken.push(format!("p99 {p99:.4} > t0 + rim_fit_margin {fit_bound:.4}"));
        }
        if !library {
            let v2 = V2_BAKE_P99
                .iter()
                .find(|(name, _)| *name == label)
                .map_or(0.0, |(_, value)| *value);
            if raw_p99 > v2 {
                broken.push(format!("raw p99 {raw_p99:.4} above version 2's {v2}"));
            }
        }
        if !broken.is_empty() {
            failures.push(format!("E-2 over {label}: {broken:?}"));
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
    let (halo, first) = e5_halo(case);
    println!(
        "E-5 {}: {halo} backdrop px kept; first {first:?}",
        case.name
    );
    if halo > 0 {
        failures.push(format!("E-5: {halo} backdrop px kept"));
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
    let inputs = asset_baker::matte::KeyInputs::new(
        asset_baker::canonical_decode::yuv::YuvMatrix::Bt601,
        geometry,
        0,
    );
    let keyed = asset_baker::matte::key_clip(
        std::slice::from_ref(&observed),
        &style.matte.key,
        &style.matte,
        inputs,
        "edge fixture",
    )
    .expect("the edge fixture keys");
    (observed, keyed)
}

/// E-1 to E-3 and E-5 on the library path (Amendment 2, A2.8, as Amendment 3, A3.7,
/// restates them).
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
    let key8 = keyed.measurement.key_srgb();
    assert_edge_bounds(
        &EdgeCase {
            name: "library",
            observed: &observed,
            stored: &keyed.frames[0],
            truth: &truth,
            measurement: &keyed.measurement,
            spec: &style.matte,
            luma_noise: luma_noise(std::slice::from_ref(&observed), key8),
            chroma_reach: chroma_reach(geometry, 0),
        },
        ground,
        true,
    );
}

/// Frames of the static edge clip.
const EDGE_CLIP_FRAMES: u32 = 8;

/// An identity that publishes Idle and is letterboxed by the shipped framing policy, so its
/// 512 px bake has the library path's geometry (1280×720 to 512×288) and the antenna is 2 px
/// wide in both paths. Its Idle keeps the scale lock, so the edge clip is decoded supersampled,
/// as the keyed bakes these tests were written against were; a hovering identity whose Idle
/// turns the lock off (`loops.overrides`) is decoded at the frame size instead. Its Idle takes no
/// cross-fade either, so the kept frames are the clip's own: E-6's pockets move from frame to
/// frame, and a cross-fade into frame 0 would blend two pocket positions at the restart.
fn letterboxed_identity(style: &MediaStyle) -> String {
    let catalog = common::cli::shipped_catalog();
    let slug = catalog
        .archetypes()
        .find(|archetype| {
            let idle = publishable_actions(&catalog, archetype)
                .iter()
                .any(|state| state == AnimState::Idle);
            let framing = style.framing.framing_for(&archetype.slug, &archetype.shape);
            let locked = style
                .loops
                .spec_for(&archetype.slug, AnimState::Idle)
                .and_then(|spec| spec.seam)
                .is_some_and(|seam| seam.scale_lock && seam.crossfade_frames == 0);
            idle && locked && matches!(framing, asset_baker::BakeFraming::Letterbox { .. })
        })
        .map(|archetype| archetype.slug.clone())
        .expect(
            "the shipped catalog has a letterboxed identity that publishes a scale-locked Idle with no cross-fade",
        );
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
    let key8 = state.measurement.key_srgb();
    let reach = chroma_reach(geometry, idle.seam.map_or(0, |seam| seam.scale_permille));
    println!(
        "bake path: chroma reach {reach} px, luma noise {} levels",
        luma_noise(&state.observed, key8)
    );
    assert_eq!(reach, state.measurement.inputs.chroma_reach_px);
    assert_eq!(
        luma_noise(&state.observed, key8),
        i64::from(state.measurement.luma_noise)
    );
    assert_edge_bounds(
        &EdgeCase {
            name: "bake",
            observed: &state.observed[0],
            stored: &state.matted[0],
            truth: &truth,
            measurement: &state.measurement,
            spec: &style.matte,
            luma_noise: luma_noise(&state.observed, key8),
            chroma_reach: reach,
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
    // A3.7: Bleed is a fourth count, left out of the fitted share.
    let share = away.fitted as f64 / (away.total() - away.bleed).max(1) as f64;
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

/// T-2 to T-8 and T-11 on the edge fixture's bake (Amendment 3, A3.6b: with the reference's
/// gamut term, violet is unit, so the fixture's checks hold like WP-M3's).
#[test]
fn t2_to_t8_hold_on_the_edge_fixture() {
    let style = shipped_style();
    let slug = letterboxed_identity(&style);
    let root = work_root();
    bake_edge_clip(root.path(), &slug, &style);
    let textures = root.path().join("textures");
    let survey = survey(&textures, &style.matte).expect("survey");
    let failing = check_every_keyed_state(&survey, &textures, &root.path().join("videos"), &style);
    assert!(failing.is_empty(), "{failing:#?}");
}

/// The keyed cross-fade of A3.2, written here independently of the production: the last `n`
/// keyed frames are blended toward frame 0 as straight RGBA, alpha
/// `(1 − w)·α_own + w·α_0` and colour the premultiplied linear-light blend over that alpha,
/// through D-1's tables, each byte rounded once; a pixel whose alpha rounds to 0 is
/// `(0, 0, 0, 0)` (before padding).
fn keyed_crossfade(frames: &mut [image::RgbaImage], n: usize) {
    use asset_baker::canonical_decode::colour::{linear_to_srgb, srgb_to_linear};
    let first = frames[0].clone();
    let count = frames.len();
    for j in 0..n {
        let weight = asset_baker::loop_metrics::crossfade_weight(j, n);
        let frame = &mut frames[count - n + j];
        for (pixel, zero) in frame.pixels_mut().zip(first.pixels()) {
            let own = f64::from(pixel[3]) / 255.0;
            let other = f64::from(zero[3]) / 255.0;
            let alpha = (1.0 - weight) * own + weight * other;
            let byte = (alpha * 255.0).round().clamp(0.0, 255.0) as u8;
            if byte == 0 {
                *pixel = image::Rgba([0, 0, 0, 0]);
                continue;
            }
            let channel = |c: usize| {
                let premultiplied = (1.0 - weight) * own * f64::from(srgb_to_linear(pixel[c]))
                    + weight * other * f64::from(srgb_to_linear(zero[c]));
                linear_to_srgb((premultiplied / alpha) as f32)
            };
            *pixel = image::Rgba([channel(0), channel(1), channel(2), byte]);
        }
    }
}

/// T-12 (Amendment 3, A3.2), witnessed independently of `matte_check`: on WP-M3's moving
/// fixture, whose Idle cross-fades two frames, the atlas's frames equal the keyed source frames
/// (decoded with the same scale lock and no cross-fade), and its cross-faded frames equal the
/// keyed cross-fade of them; visible pixels byte for byte, transparent ones in alpha (their
/// padded colour is `matte_check`'s T-12).
#[test]
fn t12_the_cross_faded_frames_are_the_keyed_source_frames_blended() {
    let style = shipped_style();
    let slug = common::cli::combat_unit(&common::cli::shipped_catalog());
    let root = work_root();
    bake_synthetic_unit(root.path(), &slug);
    let record = record(root.path(), &slug);
    let idle = &record.states[&AnimState::Idle];
    let seam = idle.seam.expect("the Idle has a seam repair");
    let n = usize::from(seam.crossfade_frames);
    assert!(n > 0, "the fixture's Idle cross-fades");
    let png = load_atlas(&root.path().join("textures"), &slug).expect("atlas");
    let state = load_keyed_state(StateSource {
        record: &record,
        slot: SliceKey::Action(AnimState::Idle),
        atlas: &png,
        videos_dir: &root.path().join("videos"),
        style: &style,
    })
    .expect("keyed");
    let spec = FrameSpec {
        size: record.bake.frame_size,
        fps: record.bake.fps,
        framing: record.bake.framing,
        budget: asset_baker::rebake::rebake_budget(&style.frame_budget, &record, None),
    };
    let source = asset_baker::ffmpeg_importer::decode_repaired_source(
        Path::new("/usr/bin/ffmpeg"),
        &root.path().join("videos").join(&idle.clip),
        spec,
        spec.budget.frames_per_state(record.states.len()),
        "t12",
        asset_baker::rebake::seams_for(&style, &record)
            .get(&AnimState::Idle)
            .copied(),
    )
    .expect("decodes");
    let keyed = asset_baker::matte::key_clip(
        &source.frames,
        &style.matte.key,
        &style.matte,
        source.inputs,
        "t12",
    )
    .expect("the source frames key")
    .frames;
    let mut expected = keyed;
    keyed_crossfade(&mut expected, n);
    let mut mismatched = Vec::new();
    for (index, (atlas, want)) in state.matted.iter().zip(&expected).enumerate() {
        let differing = atlas
            .pixels()
            .zip(want.pixels())
            .filter(|(a, w)| if w[3] == 0 { a[3] != 0 } else { a != w })
            .count();
        if differing > 0 {
            mismatched.push((index, differing));
        }
    }
    println!("T-12: frames that differ from the keyed source (index, px): {mismatched:?}");
    assert!(mismatched.is_empty(), "T-12: {mismatched:?}");
}

// --- Amendment 7 (WP-M7): enclosed key pockets keyed by evidence, not by size ----------------

/// The dark body of the E-6 ring fixture, far from the key.
const POCKET_BODY: [u8; 3] = [0x1E, 0x3A, 0x2A];

/// Inner radii, in source pixels, of the six knee joints of the E-6 fixture: at the
/// letterboxed 512 px bake (scale 0.4) their pockets hold about 18 to 61 px.
const KNEE_POCKET_RADII: [f64; 6] = [6.0, 7.0, 8.0, 9.0, 10.0, 11.0];

/// Thickness of the E-6 fixture's legs and knee rings, in source pixels (4 px at the bake).
const LEG_WIDTH: f64 = 10.0;

/// Whether the point `p` lies within `half` of the segment from `a` to `b`.
fn near_segment(p: (f64, f64), a: (f64, f64), b: (f64, f64), half: f64) -> bool {
    let (ab_x, ab_y) = (b.0 - a.0, b.1 - a.1);
    let length2 = ab_x * ab_x + ab_y * ab_y;
    let t = (((p.0 - a.0) * ab_x + (p.1 - a.1) * ab_y) / length2).clamp(0.0, 1.0);
    let (dx, dy) = (p.0 - (a.0 + t * ab_x), p.1 - (a.1 + t * ab_y));
    dx * dx + dy * dy <= half * half
}

/// The point `distance` from `from` toward `to`.
fn toward(from: (f64, f64), to: (f64, f64), distance: f64) -> (f64, f64) {
    let (dx, dy) = (to.0 - from.0, to.1 - from.1);
    let length = (dx * dx + dy * dy).sqrt();
    (
        from.0 + dx / length * distance,
        from.1 + dy / length * distance,
    )
}

/// E-6's fixture, 1280×720: a dark six-legged body on the house key that sways in a closed
/// loop over [`SYNTHETIC_FRAMES`] frames. Each leg runs from the body to a knee ring whose
/// inside is a pocket of backdrop ([`KNEE_POCKET_RADII`]), and on to its foot; the leg
/// segments stop at the ring, so every pocket is enclosed only by the ring. The body stays in
/// the centre square with R-3's margin, as the WP-M3 fixture does.
fn pocket_unit_frame(frame: u32, key: [u8; 3]) -> image::RgbaImage {
    let phase = std::f64::consts::TAU * f64::from(frame) / f64::from(SYNTHETIC_FRAMES);
    let (cx, cy) = (640.0 + 6.0 * phase.sin(), 360.0 - 4.0 * phase.cos());
    let half = LEG_WIDTH / 2.0;
    let mut legs = Vec::with_capacity(6);
    for (index, radius) in KNEE_POCKET_RADII.iter().enumerate() {
        let side = if index % 2 == 0 { -1.0 } else { 1.0 };
        let row = (index / 2) as f64 - 1.0;
        let hip = (cx + side * 80.0, cy + row * 40.0);
        let knee = (cx + side * 190.0, cy + row * 70.0);
        let foot = (cx + side * 250.0, cy + row * 90.0 + 60.0);
        legs.push((hip, knee, foot, *radius));
    }
    image::RgbaImage::from_fn(1280, 720, |x, y| {
        let p = (f64::from(x) + 0.5, f64::from(y) + 0.5);
        let body = ((p.0 - cx) / 110.0).powi(2) + ((p.1 - cy) / 70.0).powi(2) <= 1.0;
        let on_leg = legs.iter().any(|(hip, knee, foot, radius)| {
            let r = ((p.0 - knee.0).powi(2) + (p.1 - knee.1).powi(2)).sqrt();
            let ring = r > *radius && r <= radius + LEG_WIDTH;
            let upper = near_segment(p, *hip, toward(*knee, *hip, radius + half), half);
            let lower = near_segment(p, toward(*knee, *foot, radius + half), *foot, half);
            (ring || upper || lower) && r > *radius
        });
        let [r, g, b] = if body || on_leg { POCKET_BODY } else { key };
        image::Rgba([r, g, b, 255])
    })
}

/// E-6 (Amendment 7, A7.4): the ring fixture through the bake. The production bake of a dark
/// six-legged body whose knee rings enclose pockets of backdrop below 64 px succeeds, T-2 to
/// T-8 hold against the reference (T-7 and T-11 reported), no atlas pixel of alpha 255 lies
/// within `t₁` of the measured key (no pink speck), and `matte-sheet` exits zero. Version 3
/// forced every pocket opaque and R-4 refused the clip.
#[test]
fn e6_pockets_between_legs_bake_as_holes() {
    use asset_baker::canonical_decode::colour::{oklab_distance, oklab_from_srgb};
    let style = shipped_style();
    let slug = letterboxed_identity(&style);
    let (_guard, root) = kept_root(Some("e6"));
    let key = house_key();
    let frames: Vec<image::RgbaImage> = (0..SYNTHETIC_FRAMES)
        .map(|f| pocket_unit_frame(f, key))
        .collect();
    let clip =
        common::loop_clip::encode_clip(&root.join("videos"), &format!("{slug}_idle.mp4"), &frames);
    let output = common::cli::baker()
        .args(["bake-unit-videos", "--unit", &slug, "--idle"])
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
    let textures = root.join("textures");
    let videos = root.join("videos");
    let survey = survey(&textures, &style.matte).expect("survey");
    assert_eq!(survey.keyed().count(), 1, "{:#?}", survey.entries);
    let failing = check_every_keyed_state(&survey, &textures, &videos, &style);
    assert!(failing.is_empty(), "T-2 to T-8: {failing:#?}");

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
    let measurement = &state.measurement;
    let mut opaque = 0_usize;
    for (index, frame) in state.matted.iter().enumerate() {
        for (x, y, pixel) in frame.enumerate_pixels() {
            if pixel[3] != u8::MAX {
                continue;
            }
            opaque += 1;
            let d = oklab_distance(
                oklab_from_srgb([pixel[0], pixel[1], pixel[2]]),
                measurement.key_oklab,
            );
            assert!(
                d >= measurement.ramp_end,
                "frame {index} ({x}, {y}): opaque {pixel:?} is {d} from the key, within t1 {}",
                measurement.ramp_end
            );
        }
    }
    assert!(opaque > 10_000, "the unit is opaque: {opaque} px");
    // T-6 looks only beyond 8 px of the unit, where no pocket lies, so the pockets are checked
    // here: every pixel the reference calls hole at least 2 px from its inside is transparent.
    let key = asset_baker::matte_check::reference_key(&state).expect("key");
    let mut pocket_core = Vec::new();
    for (index, observed) in state.observed.iter().enumerate() {
        let reference = ReferenceFrame::of(observed, &key);
        let width = reference.width as usize;
        let mut core = 0_usize;
        for (pixel, region) in reference.region.iter().enumerate() {
            if *region == asset_baker::matte_reference::ReferenceRegion::Hole
                && reference.to_inside[pixel] >= 2
            {
                core += 1;
                let (x, y) = ((pixel % width) as u32, (pixel / width) as u32);
                let alpha = state.matted[index].get_pixel(x, y)[3];
                assert_eq!(
                    alpha, 0,
                    "frame {index} pocket core ({x}, {y}) has alpha {alpha}"
                );
            }
        }
        pocket_core.push(core);
    }
    println!("E-6 pocket core pixels per frame: {pocket_core:?}");
    assert!(
        pocket_core.iter().all(|core| *core >= 6),
        "every frame has its six pockets: {pocket_core:?}"
    );
    sheet_on(&root, &slug);
}

/// The SHA-256 of the reference's class planes (region and interior, every frame in order)
/// of `frames` under the house key.
fn reference_planes_sha256(frames: &[image::RgbaImage]) -> String {
    let key =
        asset_baker::matte_reference::ReferenceKey::measure(frames, house_key()).expect("key");
    let mut planes = Vec::new();
    for frame in frames {
        let reference = ReferenceFrame::of(frame, &key);
        planes.extend(reference.region.iter().map(|region| match region {
            asset_baker::matte_reference::ReferenceRegion::Outside => 0_u8,
            asset_baker::matte_reference::ReferenceRegion::Hole => 1,
            asset_baker::matte_reference::ReferenceRegion::Inside => 2,
        }));
        planes.extend(
            reference
                .interior
                .iter()
                .map(|interior| u8::from(*interior)),
        );
    }
    asset_baker::ledger::sha256_hex(&planes)
}

/// `frames` scaled by the decode's own area scaler (D-1) to the 512 px letterbox geometry of a
/// 1280×720 clip (512×288), as the library path of the edge fixture does.
fn letterbox_scaled(frames: &[image::RgbaImage]) -> Vec<image::RgbaImage> {
    let geometry = asset_baker::BakeFraming::Letterbox {
        feather_permille: 0,
    }
    .decode_geometry(EDGE_SOURCE.0, EDGE_SOURCE.1, 512);
    let mut scaler = asset_baker::canonical_decode::area_scale::AreaScaler::new(
        EDGE_SOURCE,
        (geometry.width, geometry.height),
    )
    .expect("scaler");
    frames
        .iter()
        .map(|frame| {
            let rgb: Vec<u8> = frame.pixels().flat_map(|p| [p[0], p[1], p[2]]).collect();
            scaler.scale(&rgb).expect("scales")
        })
        .collect()
}

/// T-13's hashes of WP-M3's synthetic fixture (all [`SYNTHETIC_FRAMES`] frames) and of the
/// edge fixture, taken on matte version 3 before Amendment 7's rule change.
const T13_REFERENCE_SHA256: [(&str, &str); 2] = [
    (
        "synthetic",
        "7101b11f1a8aa4bf783962c0d6b0607194d92612fb9c01734356246a6965e346",
    ),
    (
        "edge",
        "bc3e4d39842ada35d207cd0bd7dcc0114c62a066456b2155e39000988f9aae04",
    ),
];

/// T-13 (Amendment 7, A7.4): the independent reference matte (D-11) is not part of WP-M7, so
/// its class planes (outside, hole, inside, interior) on every frame of WP-M3's synthetic
/// fixture and of the edge fixture hash as they did on version 3. The frames are reduced by the
/// decode's own area scaler rather than taken from an H.264 encode, so the hashes depend only
/// on this repository's code, not on the host's FFmpeg.
#[test]
fn t13_the_reference_masks_are_unchanged() {
    let key = house_key();
    let synthetic: Vec<image::RgbaImage> = (0..SYNTHETIC_FRAMES)
        .map(|f| synthetic_unit_frame(f, key))
        .collect();
    let measured = [
        (
            "synthetic",
            reference_planes_sha256(&letterbox_scaled(&synthetic)),
        ),
        (
            "edge",
            reference_planes_sha256(&letterbox_scaled(&[edge_frame(key)])),
        ),
    ];
    for (name, sha256) in &measured {
        println!("T-13 {name}: {sha256}");
    }
    for ((name, sha256), (expected_name, expected)) in measured.iter().zip(T13_REFERENCE_SHA256) {
        assert_eq!(*name, expected_name);
        assert_eq!(
            sha256, expected,
            "T-13: the reference planes of the {name} fixture moved"
        );
    }
}
