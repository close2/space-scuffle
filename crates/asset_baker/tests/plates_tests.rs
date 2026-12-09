//! Pre-matted alpha plates, end to end (plan `docs/plans/2026-12-09-grey-backdrop-ml-matting.md`,
//! §6 T-P1 to T-P9).
//!
//! # Fixture
//! `tests/fixtures/plates/` holds one real pilot clip (`aether_automaton_idle.mp4`, a
//! 1280×720, 24 fps, 96-frame Idle shot on the grey backdrop) and its real plate set
//! (`1895980a9adadc8a/`: 96 8-bit alpha PNGs and `plates.ron`), written by the pilot's scratch
//! matting pipeline with MatAnyone 2 as the alpha source. Both are real tool output, never
//! drawn or edited by a test (charter §1.2). The plate set predates the canonical-decode input
//! of the tool in the repository (WP-T), so its record carries no `decoded_sha256`; WP-T
//! replaces it.
//!
//! # What runs
//! The bake runs through the built `asset_baker` binary (`bake-unit-videos --plates`), on a
//! copy of the shipped data bundle in a temporary directory, for a combat unit chosen from the
//! shipped catalog by capability. Nothing under `assets/` is written. The bundle declares the
//! unit's Idle seam without a scale lock, which plated states refuse.

#![allow(
    clippy::expect_used,
    clippy::panic,
    clippy::unwrap_used,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::doc_markdown
)]

use asset_baker::canonical_decode::decode_native;
use asset_baker::clip_review::LOOP_STEP_MARGIN;
use asset_baker::manifest::AtlasAlpha;
use asset_baker::plates::unmix::{count_invented, ring_clamp, unmix_frame};
use asset_baker::plates::{measure_plates, PlatesError, PlatesSpec};
use asset_baker::provenance::{
    verify_provenance, ClipOrigin, MediaProvenance, UnverifiedReason, VerifyContext,
    PLATES_PROVENANCE_FORMAT_VERSION,
};
use asset_baker::{BakerError, FlipbookAtlasMeta, MediaStyle, StateMatte};
use sim_types::enums::AnimState;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Output;
use std::sync::OnceLock;

mod common;

/// The fixture's plate-set id (the first 16 hex digits of its `plates_sha256`).
const FIXTURE_SET: &str = "1895980a9adadc8a";

/// SHA-256 of the atlas PNG the fixture bakes to at [`FRAME_SIZE`] and [`FPS`] (T-P9). It
/// changes only when the bake's algorithm, the shipped `plates` parameters or the fixture
/// change, and then by an amendment.
const FIXTURE_ATLAS_SHA256: &str =
    "a0d599564117ccc9da95c8cb7e84968c87a1ab51a471460697965a8b4da068ff";

/// Frame side of the test bakes, in pixels.
const FRAME_SIZE: u32 = 128;

/// Playback rate of the test bakes, in frames per second.
const FPS: u32 = 12;

/// The fixture directory.
fn fixture_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/plates")
}

/// The fixture clip.
fn fixture_clip() -> PathBuf {
    fixture_dir().join("aether_automaton_idle.mp4")
}

/// The fixture plate set.
fn fixture_set() -> PathBuf {
    fixture_dir().join(FIXTURE_SET)
}

/// The system FFmpeg the baker runs.
fn ffmpeg() -> PathBuf {
    PathBuf::from("/usr/bin/ffmpeg")
}

/// The shipped `plates` spec.
fn shipped_plates() -> PlatesSpec {
    MediaStyle::load(&common::cli::shipped_assets())
        .expect("the shipped style loads")
        .plates
}

/// Copies `from` (a directory of files and one level of subdirectories) to `to`.
fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).expect("dir");
    for entry in std::fs::read_dir(from).expect("read dir") {
        let entry = entry.expect("entry");
        let target = to.join(entry.file_name());
        if entry.file_type().expect("type").is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), &target).expect("copy");
        }
    }
}

/// One bake's working directories: a data bundle, its `videos` and `textures`, and a plate
/// store laid out as `rebake --plates-store` reads it (`<store>/<clip stem>/<set id>`).
struct Work {
    /// Holds the directories while the test runs.
    _root: Option<tempfile::TempDir>,
    /// The root.
    path: PathBuf,
    /// The unit baked.
    slug: String,
}

impl Work {
    /// A fresh bundle under a temporary directory, or under `fixed` (emptied first) when
    /// given: the shared bake lives at a fixed path because a static keeps no `TempDir`.
    fn new(fixed: Option<PathBuf>) -> Self {
        let (root, path) = if let Some(path) = fixed {
            if path.exists() {
                std::fs::remove_dir_all(&path).expect("empty the shared bake");
            }
            std::fs::create_dir_all(&path).expect("shared bake dir");
            (None, path)
        } else {
            let root = tempfile::tempdir().expect("tempdir");
            let path = root.path().to_path_buf();
            (Some(root), path)
        };
        let slug = common::cli::combat_unit(&common::cli::shipped_catalog());
        for sub in ["catalog", "media"] {
            copy_tree(&common::cli::shipped_assets().join(sub), &path.join(sub));
        }
        for sub in ["videos", "textures"] {
            std::fs::create_dir_all(path.join(sub)).expect("dir");
        }
        let work = Self {
            _root: root,
            path,
            slug,
        };
        work.declare_idle_without_scale_lock();
        std::fs::copy(fixture_clip(), work.clip()).expect("copy clip");
        copy_tree(&fixture_set(), &work.set_dir());
        std::fs::write(
            work.path.join("origin.ron"),
            ron::to_string(&ClipOrigin::ExternalClip {
                generator: "Google Flow".into(),
                model: "Omni 1.2 Flash".into(),
                prompt_sha256: None,
                prompt_variant: Some("grey-backdrop pilot".into()),
                keyframe_sha256: None,
                last_frame_sha256: None,
                style_version: None,
                ledger_line: None,
            })
            .expect("origin encodes"),
        )
        .expect("write origin");
        work
    }

    /// Adds the unit to the `loops` overrides with an Idle seam that cross-fades but does not
    /// lock the scale.
    fn declare_idle_without_scale_lock(&self) {
        let style = self.style_file();
        let text = std::fs::read_to_string(&style).expect("style");
        let loops = text.find("loops: (").expect("the style has loops");
        let at = loops
            + text[loops..]
                .find("overrides: {")
                .expect("the loops have overrides")
            + "overrides: {".len();
        let entry = format!(
            "\n            \"{}\": {{\n                Idle: (pin_end: true, seam: Some((scale_lock: false, crossfade_frames: 2))),\n            }},",
            self.slug
        );
        std::fs::write(&style, format!("{}{entry}{}", &text[..at], &text[at..]))
            .expect("write style");
    }

    fn style_file(&self) -> PathBuf {
        self.path.join(asset_baker::prompts::MEDIA_STYLE_FILE)
    }

    fn clip(&self) -> PathBuf {
        self.path
            .join("videos")
            .join(format!("{}_idle.mp4", self.slug))
    }

    fn store(&self) -> PathBuf {
        self.path.join("plates")
    }

    fn set_dir(&self) -> PathBuf {
        self.store()
            .join(format!("{}_idle", self.slug))
            .join(FIXTURE_SET)
    }

    fn textures(&self) -> PathBuf {
        self.path.join("textures")
    }

    fn png(&self) -> PathBuf {
        self.textures().join(format!("{}.png", self.slug))
    }

    /// Runs `bake-unit-videos` for the Idle clip with `plates` as its plate set.
    fn bake_with(&self, plates: &Path) -> Output {
        common::cli::baker_with_assets(&self.path)
            .args(["bake-unit-videos", "--unit", &self.slug, "--idle"])
            .arg(self.clip())
            .arg("--videos-dir")
            .arg(self.path.join("videos"))
            .arg("--output-dir")
            .arg(self.textures())
            .arg("--external-origin")
            .arg(format!("idle={}", self.path.join("origin.ron").display()))
            .arg("--plates")
            .arg(format!("idle={}", plates.display()))
            .args(["--size", &FRAME_SIZE.to_string(), "--fps", &FPS.to_string()])
            .output()
            .expect("run baker")
    }

    /// Bakes with the store's plate set and asserts success.
    fn bake(&self) -> String {
        let output = self.bake_with(&self.set_dir());
        assert!(output.status.success(), "{}", common::cli::text(&output));
        String::from_utf8_lossy(&output.stdout).into_owned()
    }

    fn record(&self) -> MediaProvenance {
        MediaProvenance::load(
            &self
                .textures()
                .join(format!("{}.provenance.ron", self.slug)),
        )
        .expect("record loads")
    }

    fn manifest(&self) -> FlipbookAtlasMeta {
        let text =
            std::fs::read_to_string(self.textures().join(format!("{}.flipbook.ron", self.slug)))
                .expect("manifest");
        ron::from_str(&text).expect("manifest parses")
    }

    fn atlas(&self) -> image::RgbaImage {
        image::open(self.png()).expect("atlas decodes").to_rgba8()
    }
}

/// The bake T-P1, T-P5, T-P6, T-P7 and T-P9 share, made once per test process.
fn shared() -> &'static Work {
    static SHARED: OnceLock<Work> = OnceLock::new();
    SHARED.get_or_init(|| {
        let work = Work::new(Some(
            Path::new(env!("CARGO_TARGET_TMPDIR")).join("plates_tests_shared"),
        ));
        work.bake();
        work
    })
}

fn sha256_file(path: &Path) -> String {
    asset_baker::ledger::sha256_file(path).expect("file hashes")
}

/// The Idle frames of the atlas, top to bottom.
fn idle_frames(work: &Work) -> Vec<image::RgbaImage> {
    let atlas = work.atlas();
    let slice = &work.manifest().actions[&AnimState::Idle];
    (slice.start_frame..slice.start_frame + slice.frame_count)
        .map(|frame| {
            image::imageops::crop_imm(&atlas, 0, frame * FRAME_SIZE, FRAME_SIZE, FRAME_SIZE)
                .to_image()
        })
        .collect()
}

/// T-P1: the fixture bakes with `--plates`; the record is format 4 with a `Plates` matte that
/// carries the plate set, its tool and alpha source, today's parameter hash and the P-figures
/// within the shipped limits; the manifest says `alpha: Straight`.
#[test]
fn t_p1_the_fixture_bakes_with_plates_and_records_them() {
    let work = shared();
    let record = work.record();
    assert_eq!(record.format_version, PLATES_PROVENANCE_FORMAT_VERSION);
    let spec = shipped_plates();
    let state = &record.states[&AnimState::Idle];
    assert!(matches!(state.origin, ClipOrigin::ExternalClip { .. }));
    match &state.matte {
        Some(StateMatte::Plates {
            plate_set_id,
            plates_sha256,
            tool,
            alpha_source,
            params_sha256,
            checks,
            ..
        }) => {
            assert_eq!(plate_set_id, FIXTURE_SET);
            assert!(plates_sha256.starts_with(FIXTURE_SET));
            assert_eq!(tool.id, "pilot_scratch_matanyone2_c2");
            assert_eq!(alpha_source.id, "matanyone2_haze");
            assert_eq!(*params_sha256, spec.params_sha256());
            assert!(checks.backdrop_delta_srgb8 <= u32::from(spec.backdrop_agreement));
            assert!(checks.far_transparent_ppm <= spec.max_far_transparent_ppm);
            assert!(checks.kept_backdrop_ppm <= spec.max_kept_backdrop_ppm);
            assert!(checks.coverage_min_permille >= spec.coverage_min_permille);
            assert!(checks.coverage_max_permille <= spec.coverage_max_permille);
        }
        other => panic!("the Idle state is not plated: {other:?}"),
    }
    assert_eq!(state.bar_rgb, None);
    assert_eq!(work.manifest().alpha, AtlasAlpha::Straight);
}

/// T-P2: P-4 on real data. Every pixel the plates call opaque, in every frame of the clip,
/// keeps the canonical decode's bytes after unmixing and the ring clamp; nothing the plates
/// call transparent is given colour.
#[test]
fn t_p2_opaque_pixels_keep_the_canonical_decode() {
    let spec = shipped_plates();
    let measured = measure_plates(&ffmpeg(), &fixture_clip(), &fixture_set(), &spec, "fixture")
        .expect("the fixture measures");
    let mut opaque = 0_u64;
    let mut frames = 0_usize;
    decode_native(&ffmpeg(), &fixture_clip(), &mut |index, rgb| {
        let alpha = &measured.plates.planes[index];
        let mut frame = unmix_frame(rgb, alpha, &measured.backdrops[index], &spec);
        ring_clamp(&mut frame, &measured.backdrops[index], &spec);
        assert_eq!(count_invented(&frame, rgb, &spec), 0, "frame {index}");
        for (i, pixel) in frame.pixels().enumerate() {
            let a = alpha[i];
            if a >= spec.opaque_alpha {
                opaque += 1;
                assert_eq!(
                    [pixel[0], pixel[1], pixel[2], pixel[3]],
                    [rgb[3 * i], rgb[3 * i + 1], rgb[3 * i + 2], a],
                    "frame {index} pixel {i}"
                );
            } else if a == 0 {
                assert_eq!(pixel.0, [0, 0, 0, 0], "frame {index} pixel {i}");
            }
        }
        frames += 1;
    })
    .expect("the fixture decodes");
    assert_eq!(frames, 96);
    assert!(opaque > 96 * 10_000, "{opaque} opaque pixels");
}

/// Writes an 8-frame lossless clip of a grey frame, `width`×`height`, into `dir`.
fn grey_clip(dir: &Path, name: &str, (width, height): (u32, u32)) -> PathBuf {
    let frames: Vec<image::RgbaImage> = (0..8)
        .map(|_| image::RgbaImage::from_pixel(width, height, image::Rgba([130, 130, 130, 255])))
        .collect();
    common::loop_clip::encode_clip(dir, name, &frames)
}

/// The plate error a failed bake or measurement ended with.
fn plates_error(result: Result<asset_baker::plates::PlatesMeasurement, BakerError>) -> PlatesError {
    match result {
        Err(BakerError::Plates(error)) => *error,
        other => panic!("expected a plates refusal, got {other:?}"),
    }
}

/// T-P3: the fixture's plate set against another clip fails P-2, both when the record names
/// other bytes and when it names this clip's bytes but the decoded stream differs (another
/// frame count and size).
#[test]
fn t_p3_a_plate_set_of_another_clip_fails_identity() {
    let dir = tempfile::tempdir().expect("tempdir");
    let other = grey_clip(dir.path(), "other_idle.mp4", (320, 180));
    let spec = shipped_plates();
    let error = plates_error(measure_plates(
        &ffmpeg(),
        &other,
        &fixture_set(),
        &spec,
        "other",
    ));
    assert!(matches!(error, PlatesError::Identity { .. }), "{error}");

    let forged = dir.path().join(FIXTURE_SET);
    copy_tree(&fixture_set(), &forged);
    let record = forged.join(asset_baker::plates::record::PLATE_RECORD_FILE);
    let text = std::fs::read_to_string(&record).expect("record");
    let fixture_hash = sha256_file(&fixture_clip());
    let other_hash = sha256_file(&other);
    std::fs::write(&record, text.replace(&fixture_hash, &other_hash)).expect("write record");
    let error = plates_error(measure_plates(&ffmpeg(), &other, &forged, &spec, "other"));
    assert!(matches!(error, PlatesError::Identity { .. }), "{error}");
}

/// T-P4: one byte of one plate altered fails P-1, before anything is decoded.
#[test]
fn t_p4_one_altered_plate_byte_fails_integrity() {
    let dir = tempfile::tempdir().expect("tempdir");
    let altered = dir.path().join(FIXTURE_SET);
    copy_tree(&fixture_set(), &altered);
    let plate = altered.join(asset_baker::plates::record::plate_file(40));
    let mut bytes = std::fs::read(&plate).expect("plate");
    let last = bytes.len() - 20;
    bytes[last] ^= 1;
    std::fs::write(&plate, bytes).expect("write plate");
    let error = plates_error(measure_plates(
        &ffmpeg(),
        &fixture_clip(),
        &altered,
        &shipped_plates(),
        "fixture",
    ));
    assert!(matches!(error, PlatesError::Integrity { .. }), "{error}");
}

/// The P-8 reasons `verify_provenance` gives the shared bake under `spec`.
fn plates_reasons(work: &Work, spec: &PlatesSpec) -> Vec<String> {
    let media = asset_baker::media::load_unit_media(&work.textures(), &work.slug, None)
        .expect("the atlas loads");
    let context = VerifyContext {
        textures_dir: &work.textures(),
        videos_dir: &work.path.join("videos"),
        published: &[AnimState::Idle],
        ledger: None,
        concept_frames: &BTreeSet::new(),
        styles: None,
        plates: Some(spec),
    };
    verify_provenance(&work.slug, &media, &context)
        .into_iter()
        .filter(|reason| matches!(reason, UnverifiedReason::PlatesNotAccepted { .. }))
        .map(|reason| reason.to_string())
        .collect()
}

/// T-P5: the audit's verification (the check `audit-media --strict` requires) refuses the
/// plated state while its tool is not in `accepted_tools` (P-8), accepts it once the tool and
/// its alpha source are, and refuses it again when a parameter changes after the bake.
#[test]
fn t_p5_the_audit_requires_an_accepted_tool_and_todays_parameters() {
    let work = shared();
    let mut spec = shipped_plates();
    spec.accepted_tools.clear();
    let refused = plates_reasons(work, &spec);
    assert_eq!(refused.len(), 1, "{refused:?}");
    assert!(
        refused[0].contains("not in plates.accepted_tools"),
        "{refused:?}"
    );

    let Some(StateMatte::Plates {
        tool, alpha_source, ..
    }) = work.record().states[&AnimState::Idle].matte.clone()
    else {
        panic!("plated");
    };
    spec.accepted_tools.push(asset_baker::plates::AcceptedTool {
        tool_id: tool.id.clone(),
        version: tool.version.clone(),
        tree_sha256: tool.tree_sha256.clone(),
        alpha_sources: vec![asset_baker::plates::AcceptedSource {
            id: alpha_source.id.clone(),
            models: alpha_source
                .models
                .iter()
                .map(|model| asset_baker::plates::AcceptedModel {
                    id: model.id.clone(),
                    revision: model.revision.clone(),
                    weights_sha256: model.weights_sha256.clone(),
                })
                .collect(),
        }],
    });
    assert_eq!(plates_reasons(work, &spec), Vec::<String>::new());

    spec.noise_k += 1.0;
    let stale = plates_reasons(work, &spec);
    assert_eq!(stale.len(), 1, "{stale:?}");
    assert!(stale[0].contains("today's are"), "{stale:?}");
}

/// T-P6: canonical transparency. Every transparent atlas pixel farther than `pad_px` (in
/// atlas pixels, Chebyshev) from any pixel with alpha is `(0, 0, 0, 0)`.
#[test]
fn t_p6_transparent_pixels_beyond_the_padding_are_zero() {
    let work = shared();
    let pad = i64::from(shipped_plates().pad_px);
    let mut checked = 0_u64;
    for (index, frame) in idle_frames(work).iter().enumerate() {
        let (w, h) = (i64::from(frame.width()), i64::from(frame.height()));
        let has_alpha = |x: i64, y: i64| {
            (x - pad..=x + pad).any(|nx| {
                (y - pad..=y + pad).any(|ny| {
                    (0..w).contains(&nx)
                        && (0..h).contains(&ny)
                        && frame.get_pixel(nx as u32, ny as u32)[3] > 0
                })
            })
        };
        for y in 0..h {
            for x in 0..w {
                let pixel = frame.get_pixel(x as u32, y as u32);
                if pixel[3] == 0 && !has_alpha(x, y) {
                    checked += 1;
                    assert_eq!(pixel.0, [0, 0, 0, 0], "frame {index} at ({x}, {y})");
                }
            }
        }
    }
    assert!(checked > 0, "no transparent pixel beyond the padding");
}

/// T-P7: the seam repair's cross-fade runs on the plated Idle, and the loop's wrap (last kept
/// frame to the first) is within the loop check's bound for a step (`clip_review` D-6:
/// at least the median step less [`LOOP_STEP_MARGIN`]), as for opaque clips. The fixture's
/// other steps are not judged here: its mid-cycle gesture moves the arms far between
/// frames 25 and 38 (coverage 20 % to 22 %), which is the clip's own motion, not the seam.
#[test]
fn t_p7_the_plated_idle_wraps_within_the_loop_check() {
    let work = shared();
    let seam = work.record().states[&AnimState::Idle]
        .seam
        .expect("the Idle has a seam repair");
    assert_eq!(seam.scale_permille, 0);
    assert_eq!(seam.crossfade_frames, 2);
    let measures =
        asset_baker::clip_review::measure_loop(&idle_frames(work)).expect("the loop measures");
    assert!(
        measures.wrap >= measures.step - LOOP_STEP_MARGIN,
        "{measures:?}"
    );
}

/// Runs `rebake` on `work`'s atlas with its plate store; returns stdout.
fn rebake(work: &Work, changed_only: bool) -> String {
    let mut command = common::cli::baker_with_assets(&work.path);
    command
        .arg("rebake")
        .arg("--provenance-dir")
        .arg(work.textures())
        .arg("--videos-dir")
        .arg(work.path.join("videos"))
        .arg("--output-dir")
        .arg(work.textures())
        .args(["--atlas", &work.slug])
        .arg("--plates-store")
        .arg(work.store());
    if changed_only {
        command.arg("--changed-only");
    }
    let output = command.output().expect("run baker");
    assert!(output.status.success(), "{}", common::cli::text(&output));
    String::from_utf8_lossy(&output.stdout).into_owned()
}

/// T-P8: `rebake --changed-only` leaves the plated atlas alone while nothing changed, and
/// re-bakes it, from the plate store, when a `plates` parameter changes; the new record
/// carries the new parameter hash.
#[test]
fn t_p8_rebake_follows_the_plates_parameters() {
    let work = Work::new(None);
    work.bake();
    let first = std::fs::read(work.png()).expect("atlas bytes");
    let unchanged = rebake(&work, true);
    assert!(unchanged.contains("unchanged; not re-baked"), "{unchanged}");
    assert_eq!(std::fs::read(work.png()).expect("atlas bytes"), first);

    let text = std::fs::read_to_string(work.style_file()).expect("style");
    let edited = text.replacen("noise_k: 5.0,", "noise_k: 6.0,", 1);
    assert_ne!(edited, text, "the shipped plates block names noise_k: 5.0");
    std::fs::write(work.style_file(), edited).expect("write style");
    let changed = rebake(&work, true);
    assert!(changed.contains("Re-baked 1 atlas"), "{changed}");
    let spec = MediaStyle::load(&work.path).expect("edited style").plates;
    let Some(StateMatte::Plates { params_sha256, .. }) =
        &work.record().states[&AnimState::Idle].matte
    else {
        panic!("still plated");
    };
    assert_eq!(*params_sha256, spec.params_sha256());
}

/// T-P9: two bakes of the fixture give identical PNG bytes, equal to the committed hash.
#[test]
fn t_p9_the_plated_bake_is_bit_identical_and_matches_the_committed_hash() {
    let work = shared();
    let first = std::fs::read(work.png()).expect("atlas bytes");
    let again = Work::new(None);
    again.bake();
    assert_eq!(
        std::fs::read(again.png()).expect("atlas bytes"),
        first,
        "same inputs, same bytes"
    );
    assert_eq!(sha256_file(&work.png()), FIXTURE_ATLAS_SHA256);
}

/// `matte-sheet` draws a plated state (plan §5 step 5): one page with two rows of five tiles
/// at the frame size, the state's P-figures in the summary, and the fifth tile (the frame
/// composited back on the fitted backdrop) at the backdrop's colour where the frame is
/// transparent.
#[test]
fn the_contact_sheet_draws_the_plated_state() {
    let work = shared();
    let out = tempfile::tempdir().expect("tempdir");
    let output = common::cli::baker()
        .arg("matte-sheet")
        .arg("--out")
        .arg(out.path())
        .arg("--textures-dir")
        .arg(work.textures())
        .arg("--videos-dir")
        .arg(work.path.join("videos"))
        .output()
        .expect("run baker");
    assert!(output.status.success(), "{}", common::cli::text(&output));
    let summary = std::fs::read_to_string(out.path().join("summary.txt")).expect("summary");
    assert!(summary.contains("Plated states (1):"), "{summary}");
    assert!(
        summary.contains(&format!("{} idle: plate set {FIXTURE_SET}", work.slug)),
        "{summary}"
    );
    assert!(
        summary.contains("not keyed: baked from pre-matted alpha plates"),
        "{summary}"
    );
    let page = image::open(out.path().join(format!("{}.png", work.slug)))
        .expect("page")
        .to_rgba8();
    assert_eq!(page.width(), FRAME_SIZE * 5);
    assert_eq!(page.height(), FRAME_SIZE * 2);
    let Some(StateMatte::Plates { backdrop_srgb8, .. }) =
        work.record().states[&AnimState::Idle].matte.clone()
    else {
        panic!("plated");
    };
    let [r, g, b] = backdrop_srgb8;
    assert_eq!(
        *page.get_pixel(4 * FRAME_SIZE, 0),
        image::Rgba([r, g, b, 255])
    );
}
