//! Pre-matted alpha plates, end to end (plan `docs/plans/2026-12-09-grey-backdrop-ml-matting.md`,
//! §6 T-P1 to T-P9, Amendment 3 §A3.5 T-L1 to T-L3 and §A3.6 T-Q1 and T-Q2, Amendment 5 T-H1,
//! Amendment 6 T-H2, Amendment 8 T-R1, T-R2 and T-H3; Amendment 7: T-V1 of WP-H1, T-M1 and
//! T-M2 of WP-H2).
//!
//! # Fixture
//! `tests/fixtures/plates/` holds one real pilot clip (`aether_automaton_idle.mp4`, a
//! 1280×720, 24 fps, 96-frame Idle shot on the grey backdrop) and its real plate set
//! (`400b43dc651d109b/`: 96 8-bit alpha PNGs and `plates.ron`), written by the repository's
//! matting tool (`tools/matting/`, WP-T2) with the alpha source `matanyone2_haze`, seeded by the
//! clip's keyframe mask (`aether_automaton_idle_seed.png`). Its models read the spline
//! model-input decode (Amendment 5) and its colour and checks the canonical decode, so its record
//! carries both `model_input_sha256` and `decoded_sha256`. Both are real tool output, never drawn
//! or edited by a test (charter §1.2).
//!
//! # What runs
//! The bake runs through the built `asset_baker` binary (`bake-unit-videos --plates`), on a
//! copy of the shipped data bundle in a temporary directory, for a combat unit chosen from the
//! shipped catalog by capability. Nothing under `assets/` is written. The bundle declares the
//! unit's Idle seam with a cross-fade and, unless a test asks for one, without a scale lock, so
//! that T-P9's committed hash stays that of the unlocked bake.
//!
//! T-Q1 and T-Q2 change a temporary copy of the fixture (a pasted veil in one plate; a band of
//! the subject's own colour reaching the frame's edge, in the clip and its plates), re-hash it
//! as a tool would, and measure it; T-H1 cuts a persistent hole into the subject's core the
//! same way, and T-H2 reveals backdrop there (the clip painted with the backdrop, re-encoded).
//! T-H3 makes a square of that core translucent in every frame and thinner in some. T-R1 and
//! T-R2 paint a spark with a halo into the clip beside the subject and keep the spark in the
//! plates while dropping the halo. T-L2 makes a zooming clip from the fixture (every frame and
//! its plate pushed in by the same map, re-encoded and re-hashed) and bakes it with the scale
//! lock (Amendment 3 §A3.5). T-V1 hands the fixture clip in through hand-in v2 from a media
//! checkout made in a temporary directory, bakes it with its plates and its ledger line, and
//! runs `audit-media --strict`. T-M1 bakes with `--media-source`; T-M2 lays the fixture out
//! as a media repository checkout in a temporary directory, bakes from it and runs
//! `verify-media --rebake`, then changes a copy's clip, `plates.ron` and atlas one byte at a
//! time. T-M3 (plan `2026-12-16-flipbook-media-memory.md` Amendment 2 §A2.6) bakes into that
//! checkout with `--media-checkout`, pins the master with `masters pin` and verifies it with
//! `verify-media --rebake --gpu-exact`. T-D1 (plan `2026-12-16-damaged-media-state.md` WP2) hands in
//! the fixture and its time-reversed copy (re-hashed plates) as Idle and damaged clips, bakes them
//! packed and runs the strict audit; T-D2 bakes them as the identity and its damaged companion and
//! runs the strict audit and `verify-media --rebake` over the companion's own files. T-MH7 (plan
//! `2026-12-17-mode-handin-v2.md`) lays the fixture out as every slice of a mode atlas in a
//! temporary media checkout, hands each in, bakes the mode with its plates and runs
//! `verify-media --rebake`. The committed fixture is never changed.

#![allow(
    clippy::expect_used,
    clippy::panic,
    clippy::unwrap_used,
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    clippy::doc_markdown
)]

use asset_baker::canonical_decode::decode_native;
use asset_baker::clip_review::LOOP_STEP_MARGIN;
use asset_baker::manifest::AtlasAlpha;
use asset_baker::plates::checks::{CheckFailure, FrameRegion};
use asset_baker::plates::record::{load_plate_set, plate_file, LoadedPlates, PLATE_RECORD_FILE};
use asset_baker::plates::unmix::{count_invented, ring_clamp, unmix_frame};
use asset_baker::plates::{measure_plates, PlatesError, PlatesSpec, PLATES_ALGORITHM_VERSION};
use asset_baker::provenance::{
    verify_provenance, ClipOrigin, MediaProvenance, MediaReference, UnverifiedReason,
    VerifyContext, PLATES_PROVENANCE_FORMAT_VERSION,
};
use asset_baker::{BakerError, FlipbookAtlasMeta, MediaStyle, StateMatte};
use sim_types::enums::AnimState;
use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Output;
use std::sync::OnceLock;

mod common;

/// The fixture's plate-set id (the first 16 hex digits of its `plates_sha256`).
const FIXTURE_SET: &str = "400b43dc651d109b";

/// SHA-256 of the atlas PNG the fixture bakes to at [`FRAME_SIZE`] and [`FPS`] (T-P9). It
/// changes only when the bake's algorithm, the shipped `plates` parameters or the fixture
/// change, and then by an amendment. Since plan `2026-12-16-flipbook-media-memory.md` WP1 the
/// bake keeps `media_style.ron`'s `frame_budget.per_slice` frames, not the strip limit's 32;
/// Amendment 2 §A2.1 raised that budget from 24 to 48 (re-pinned on branch `media-memory-wp1`).
const FIXTURE_ATLAS_SHA256: &str =
    "76bd76a40d4bd99f222c26aa708da9b552960f131505c43054f1adbcfb5cf5e8";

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
    /// given: the shared bake lives at a fixed path because a static keeps no `TempDir`. The
    /// Idle seam has no scale lock.
    fn new(fixed: Option<PathBuf>) -> Self {
        Self::with_seam(fixed, false)
    }

    /// As [`Work::new`], with the Idle seam's scale lock as `scale_lock` says, for the first
    /// armed mobile unit that has no `loops` override in the shipped style.
    fn with_seam(fixed: Option<PathBuf>, scale_lock: bool) -> Self {
        // The bundle declares the Idle seam as an override of its own, so the unit must have
        // none in the shipped style: a second entry for the same slug would decide the seam.
        let style = MediaStyle::load(&common::cli::shipped_assets()).expect("the shipped style");
        let slug = common::cli::identity_with_actions(
            &common::cli::shipped_catalog(),
            &[AnimState::Idle, AnimState::Walk, AnimState::Attack],
            true,
            |archetype| !style.loops.overrides.contains_key(&archetype.slug),
        );
        Self::for_unit(fixed, scale_lock, slug)
    }

    /// As [`Work::with_seam`], for the catalog identity `slug`.
    fn for_unit(fixed: Option<PathBuf>, scale_lock: bool, slug: String) -> Self {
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
        for sub in ["catalog", "media"] {
            copy_tree(&common::cli::shipped_assets().join(sub), &path.join(sub));
        }
        // The bundle ships none of the shipped atlases, so it carries no interim placeholder
        // list: the strict audit would refuse its listed but missing entries, and a listed
        // identity this bundle bakes and requires (plan 2026-12-15-swarm-playable D-3), as in
        // `handin_tests.rs`.
        std::fs::remove_file(path.join(asset_baker::placeholders::PLACEHOLDER_LIST_FILE))
            .expect("the copied placeholder list");
        for sub in ["videos", "textures"] {
            std::fs::create_dir_all(path.join(sub)).expect("dir");
        }
        let work = Self {
            _root: root,
            path,
            slug,
        };
        work.declare_idle_seam(scale_lock);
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

    /// The unit's `loops` override: an Idle seam that cross-fades 2 frames, with or without the
    /// scale lock.
    fn idle_override(&self, scale_lock: bool) -> String {
        format!(
            "\n            \"{}\": {{\n                Idle: (pin_end: true, seam: Some((scale_lock: {scale_lock}, crossfade_frames: 2))),\n            }},",
            self.slug
        )
    }

    /// Adds [`Work::idle_override`] to the `loops` overrides.
    fn declare_idle_seam(&self, scale_lock: bool) {
        let style = self.style_file();
        let text = std::fs::read_to_string(&style).expect("style");
        let loops = text.find("loops: (").expect("the style has loops");
        let at = loops
            + text[loops..]
                .find("overrides: {")
                .expect("the loops have overrides")
            + "overrides: {".len();
        let entry = self.idle_override(scale_lock);
        std::fs::write(&style, format!("{}{entry}{}", &text[..at], &text[at..]))
            .expect("write style");
    }

    /// Changes the declared Idle seam's scale lock in the bundle's style.
    fn set_idle_scale_lock(&self, from: bool, to: bool) {
        let style = self.style_file();
        let text = std::fs::read_to_string(&style).expect("style");
        let (old, new) = (self.idle_override(from), self.idle_override(to));
        assert!(text.contains(&old), "the style declares the Idle seam");
        std::fs::write(&style, text.replacen(&old, &new, 1)).expect("write style");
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
            assert_eq!(tool.id, "space-scuffle-matting");
            assert_eq!(alpha_source.id, "matanyone2_haze");
            assert_eq!(*params_sha256, spec.params_sha256());
            assert!(checks.backdrop_delta_srgb8 <= u32::from(spec.backdrop_agreement));
            assert!(checks.cut_subject_ppm <= spec.max_cut_subject_ppm);
            assert!(checks.stray_veil_ppm <= spec.max_stray_veil_ppm);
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
    let record = forged.join(PLATE_RECORD_FILE);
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
    let plate = altered.join(plate_file(40));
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
        routes: None,
        media_repository: None,
        placeholders: None,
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

/// The fixture's figures under the shipped spec, as the evidence records them (plan
/// Amendment 8, evidence §13): P-5 17 ppm in frame 31 (133 ppm in frame 41 before P-5 asked a
/// cut pixel to imply the silhouette's alpha, Amendment 3 §A3.6, evidence §7), P-6 no stray
/// component.
const FIXTURE_CUT_SUBJECT: (u32, FrameRegion) = (
    17,
    FrameRegion {
        frame: 31,
        x_min: 717,
        y_min: 177,
        x_max: 718,
        y_max: 177,
    },
);

/// A copy of the fixture's plate set with `planes` in place of its own, written under `root`
/// as a tool writes one: every changed plate re-encoded, `files_sha256` and `plates_sha256`
/// re-hashed, the directory named by the new id, and `clip_sha256` and `decoded_sha256` taken
/// from `clip` when one is given.
fn rehashed_set(
    root: &Path,
    fixture: &LoadedPlates,
    planes: &[Vec<u8>],
    clip: Option<&Path>,
) -> PathBuf {
    use sha2::{Digest, Sha256};
    let mut record = fixture.record.clone();
    let mut hasher = Sha256::new();
    for plane in planes {
        hasher.update(plane);
    }
    record.plates_sha256 = format!("{:x}", hasher.finalize());
    if let Some(clip) = clip {
        // A tool that matted the new clip records its hash and its own canonical decode (P-2).
        record.source.clip_sha256 = sha256_file(clip);
        let decoded = decode_native(&ffmpeg(), clip, &mut |_, _| {}).expect("the new clip decodes");
        record.source.decoded_sha256 = Some(decoded.record.decoded_sha256);
    }
    let dir = root.join(record.plate_set_id());
    std::fs::create_dir_all(dir.join("alpha")).expect("alpha dir");
    for (index, (plane, original)) in planes.iter().zip(&fixture.planes).enumerate() {
        let file = plate_file(index as u32);
        if plane == original {
            std::fs::copy(fixture.dir.join(&file), dir.join(&file)).expect("copy plate");
        } else {
            image::GrayImage::from_raw(record.source.width, record.source.height, plane.clone())
                .expect("plane size")
                .save(dir.join(&file))
                .expect("write plate");
            record
                .files_sha256
                .insert(file.clone(), sha256_file(&dir.join(&file)));
        }
    }
    let text = ron::ser::to_string_pretty(&record, ron::ser::PrettyConfig::default())
        .expect("record encodes");
    std::fs::write(dir.join(PLATE_RECORD_FILE), text).expect("write record");
    dir
}

/// T-Q1: the committed fixture passes P-5 and P-6 with its recorded figures; the same plate
/// set with a 120×80 veil of alpha 26 pasted over pure backdrop in frame 40 (60 pixels and more
/// from the subject, in a re-hashed temporary copy) is refused by P-6, at that frame and within
/// that block.
#[test]
fn t_q1_a_pasted_veil_is_refused_and_the_fixture_passes() {
    let spec = shipped_plates();
    let measured = measure_plates(&ffmpeg(), &fixture_clip(), &fixture_set(), &spec, "fixture")
        .expect("the fixture measures");
    let checks = measured.checks;
    assert_eq!(
        checks.verdict(&spec, "fixture").map_err(|e| e.to_string()),
        Ok(())
    );
    assert_eq!(
        (checks.cut_subject_ppm, checks.cut_subject_region),
        (FIXTURE_CUT_SUBJECT.0, Some(FIXTURE_CUT_SUBJECT.1))
    );
    assert_eq!((checks.stray_veil_ppm, checks.stray_veil_region), (0, None));

    let fixture = load_plate_set(&fixture_set()).expect("the fixture loads");
    let width = fixture.record.source.width as usize;
    let mut planes = fixture.planes.clone();
    for y in 300..380 {
        for x in 1000..1120 {
            assert_eq!(
                planes[40][y * width + x],
                0,
                "the veil lies over pure backdrop"
            );
            planes[40][y * width + x] = 26;
        }
    }
    let dir = tempfile::tempdir().expect("tempdir");
    let veiled = rehashed_set(dir.path(), &fixture, &planes, None);
    let measured = measure_plates(&ffmpeg(), &fixture_clip(), &veiled, &spec, "veiled")
        .expect("the veiled set measures");
    println!("veiled: {:?}", measured.checks);
    match measured.checks.verdict(&spec, "veiled") {
        Err(PlatesError::StrayVeil {
            ppm, limit, region, ..
        }) => {
            assert!(ppm > limit, "{ppm} > {limit}");
            assert_eq!(region.frame, 40);
            assert!(region.x_min >= 1000 && region.x_max < 1120, "{region}");
            assert!(region.y_min >= 300 && region.y_max < 380, "{region}");
        }
        other => panic!("the pasted veil is not refused by P-6: {other:?}"),
    }
}

/// The side of the square T-H1 and T-H2 cut into the subject's core, in pixels.
const CORE_CUT: usize = 30;

/// The frames T-H1 and T-H2 cut the square from.
const CUT_FRAMES: std::ops::Range<usize> = 30..70;

/// The top-left pixel of a [`CORE_CUT`]-pixel square inside the fixture's core: with a margin
/// wider than the core's erosion, opaque in frame 0 and in every frame of [`CUT_FRAMES`] (so
/// it lies inside the core and a cut is enclosed), at even coordinates (so its edges fall on
/// the 4:2:0 chroma grid), and whose top-left pixel `(x, y)` `accept` takes. The first in scan
/// order of a 4-pixel grid.
fn core_square(
    fixture: &LoadedPlates,
    spec: &PlatesSpec,
    accept: impl Fn(usize, usize) -> bool,
) -> (usize, usize) {
    let (width, height) = (
        fixture.record.source.width as usize,
        fixture.record.source.height as usize,
    );
    let margin = spec.core_erode_px as usize + 2;
    let span = CORE_CUT + 2 * margin;
    let frames: Vec<usize> = std::iter::once(0).chain(CUT_FRAMES).collect();
    let opaque = |x: usize, y: usize| {
        frames.iter().all(|f| {
            (y..y + span).all(|r| (x..x + span).all(|c| fixture.planes[*f][r * width + c] == 255))
        })
    };
    (0..height - span)
        .step_by(4)
        .flat_map(|y| (0..width - span).step_by(4).map(move |x| (x, y)))
        .map(|(x, y)| (x + margin, y + margin))
        .find(|(x, y)| opaque(*x - margin, *y - margin) && accept(*x, *y))
        .expect("the subject has an opaque square inside its core")
}

/// T-H1: the committed fixture passes P-9 with no core hole; the same plate set with a 30×30
/// hole cut into the subject's core through frames 30 to 69 (in a re-hashed temporary copy)
/// fails P-9, which follows the hole through exactly those frames and within that square. The
/// clip keeps its colours there, so the hole is a lost subject; the smallest hole is 880 px,
/// not 900, because 20 of the square's pixels show colours within `far_bin` of the backdrop
/// and farther than it from frame 0's in some frame (the automaton's grey metal moves), and
/// P-9 excuses them as revealed backdrop (Amendment 6).
#[test]
fn t_h1_a_persistent_core_hole_is_refused_and_the_fixture_passes() {
    let spec = shipped_plates();
    let measured = measure_plates(&ffmpeg(), &fixture_clip(), &fixture_set(), &spec, "fixture")
        .expect("the fixture measures");
    assert_eq!(measured.checks.core_hole, None, "{:?}", measured.checks);

    let fixture = load_plate_set(&fixture_set()).expect("the fixture loads");
    let width = fixture.record.source.width as usize;
    let (x0, y0) = core_square(&fixture, &spec, |_, _| true);
    let cut = CORE_CUT;
    let mut planes = fixture.planes.clone();
    for plane in &mut planes[CUT_FRAMES] {
        for y in y0..y0 + cut {
            plane[y * width + x0..y * width + x0 + cut].fill(0);
        }
    }
    let dir = tempfile::tempdir().expect("tempdir");
    let holed = rehashed_set(dir.path(), &fixture, &planes, None);
    let measured = measure_plates(&ffmpeg(), &fixture_clip(), &holed, &spec, "holed")
        .expect("the holed set measures");
    let checks = measured.checks;
    println!("holed: {checks:?}");
    assert!(checks.failures(&spec).contains(&CheckFailure::CoreHole));
    let hole = checks.core_hole.expect("P-9 follows the hole");
    let as_u32 = |v: usize| u32::try_from(v).expect("invariant: frame sizes fit u32");
    assert_eq!(
        (hole.first_frame, hole.last_frame, hole.frames, hole.min_px),
        (30, 69, 40, 880)
    );
    assert_eq!(
        [hole.x_min, hole.y_min, hole.x_max, hole.y_max],
        [
            as_u32(x0),
            as_u32(y0),
            as_u32(x0 + cut - 1),
            as_u32(y0 + cut - 1)
        ]
    );
}

/// T-H2: a revealed gap in a real clip passes P-9. A square of the fixture's core whose
/// frame-0 colours lie farther than 0.1 OKLab (2 × `far_min`) from the record's backdrop is,
/// in frames 30 to 69, painted with that backdrop in the clip (re-encoded lossless) and
/// dropped from the plates (re-hashed): the backdrop a moving part uncovers. P-9 finds no core
/// hole and no check fails.
///
/// The automaton's grey metal comes close to the backdrop everywhere: no 30×30 square of its
/// core lies wholly farther than 0.1, or even than 0.05, from it in frame 0. So the square
/// is the first whose pixels within 0.1 number fewer than `min_core_hole_px`: whatever P-9
/// does not excuse cannot form a qualifying hole, while without the excuse the whole 900 px
/// would be refused, as in T-H1.
#[test]
fn t_h2_a_revealed_gap_in_a_real_clip_passes_p9() {
    use asset_baker::canonical_decode::colour::{oklab_distance, oklab_from_srgb};
    let spec = shipped_plates();
    let fixture = load_plate_set(&fixture_set()).expect("the fixture loads");
    let (width, height) = (
        fixture.record.source.width as usize,
        fixture.record.source.height as usize,
    );
    let backdrop = fixture.record.backdrop.srgb8;
    let mut first = Vec::new();
    decode_native(&ffmpeg(), &fixture_clip(), &mut |index, rgb| {
        if index == 0 {
            first = rgb.to_vec();
        }
    })
    .expect("the fixture decodes");
    let near = |x: usize, y: usize| {
        let i = 3 * (y * width + x);
        let colour = [first[i], first[i + 1], first[i + 2]];
        oklab_distance(oklab_from_srgb(colour), oklab_from_srgb(backdrop)) <= 0.1
    };
    let (x0, y0) = core_square(&fixture, &spec, |x, y| {
        let near_px = (y..y + CORE_CUT)
            .flat_map(|r| (x..x + CORE_CUT).map(move |c| (c, r)))
            .filter(|(c, r)| near(*c, *r))
            .count();
        near_px < spec.min_core_hole_px as usize
    });
    let dir = tempfile::tempdir().expect("tempdir");
    let frames_dir = dir.path().join("frames");
    std::fs::create_dir_all(&frames_dir).expect("frames dir");
    let mut planes = fixture.planes.clone();
    decode_native(&ffmpeg(), &fixture_clip(), &mut |index, rgb| {
        let mut frame = image::RgbImage::from_raw(width as u32, height as u32, rgb.to_vec())
            .expect("frame size");
        if CUT_FRAMES.contains(&index) {
            for y in y0..y0 + CORE_CUT {
                for x in x0..x0 + CORE_CUT {
                    frame.put_pixel(x as u32, y as u32, image::Rgb(backdrop));
                    planes[index][y * width + x] = 0;
                }
            }
        }
        frame
            .save(frames_dir.join(format!("f_{index:04}.png")))
            .expect("frame png");
    })
    .expect("the fixture decodes");
    let clip = dir.path().join("revealed_idle.mp4");
    encode_lossless(&frames_dir, &clip);
    let revealed = rehashed_set(dir.path(), &fixture, &planes, Some(&clip));
    let measured = measure_plates(&ffmpeg(), &clip, &revealed, &spec, "revealed")
        .expect("the revealed set measures");
    let checks = measured.checks;
    println!("revealed at ({x0}, {y0}): {checks:?}");
    assert_eq!(checks.core_hole, None, "{checks:?}");
    assert_eq!(checks.failures(&spec), vec![], "{checks:?}");
}

/// T-H3: a translucent frame-0 region passes P-9. The square of T-H1 at alpha 200 in every
/// frame (in the silhouette, below `opaque_alpha`) and at alpha 100 in frames 30 to 69 (below
/// the silhouette), the clip unchanged: a mist that thins. P-9's core is frame 0's opaque
/// subject eroded, which leaves the square out, so no core hole is found (Amendment 8).
#[test]
fn t_h3_a_translucent_frame0_region_passes_p9() {
    let spec = shipped_plates();
    let fixture = load_plate_set(&fixture_set()).expect("the fixture loads");
    let width = fixture.record.source.width as usize;
    let (x0, y0) = core_square(&fixture, &spec, |_, _| true);
    let mut planes = fixture.planes.clone();
    for (index, plane) in planes.iter_mut().enumerate() {
        let alpha = if CUT_FRAMES.contains(&index) {
            100
        } else {
            200
        };
        for y in y0..y0 + CORE_CUT {
            plane[y * width + x0..y * width + x0 + CORE_CUT].fill(alpha);
        }
    }
    let dir = tempfile::tempdir().expect("tempdir");
    let misty = rehashed_set(dir.path(), &fixture, &planes, None);
    let measured = measure_plates(&ffmpeg(), &fixture_clip(), &misty, &spec, "misty")
        .expect("the misty set measures");
    let checks = measured.checks;
    println!("misty at ({x0}, {y0}): {checks:?}");
    assert_eq!(checks.core_hole, None, "{checks:?}");
    assert!(!checks.failures(&spec).contains(&CheckFailure::CoreHole));
}

/// The side of T-R1's spark, in pixels.
const SPARK_SIDE: usize = 5;

/// The width of the halo around it, in pixels.
const HALO_PX: usize = 4;

/// The frames T-R1 and T-R2 paint the spark into.
const SPARK_FRAMES: std::ops::Range<usize> = 30..40;

/// The spark's colour, a bright yellow-white.
const SPARK_RGB: [u8; 3] = [255, 240, 180];

/// The fixture with a [`SPARK_SIDE`]-pixel spark painted into the clip in [`SPARK_FRAMES`], 40
/// pixels right of the subject's frame-0 bounding box (alpha above 0) at its middle row, ringed
/// by a [`HALO_PX`]-pixel halo of `halo_share` spark over the record's backdrop (mixed in linear
/// light); in the plates the spark is 255 and the halo 0. Re-encoded lossless and re-hashed under
/// `root`. Returns the clip, the plate set and the halo's box `[x_min, y_min, x_max, y_max]`.
fn spark_with_halo(root: &Path, halo_share: f32) -> (PathBuf, PathBuf, [u32; 4]) {
    use asset_baker::canonical_decode::colour::{linear_to_srgb, srgb_to_linear};
    let fixture = load_plate_set(&fixture_set()).expect("the fixture loads");
    let (width, height) = (
        fixture.record.source.width as usize,
        fixture.record.source.height as usize,
    );
    let backdrop = fixture.record.backdrop.srgb8;
    let halo: [u8; 3] = std::array::from_fn(|c| {
        let mix = halo_share * srgb_to_linear(SPARK_RGB[c])
            + (1.0 - halo_share) * srgb_to_linear(backdrop[c]);
        linear_to_srgb(mix)
    });
    let kept: Vec<(usize, usize)> = (0..height)
        .flat_map(|y| (0..width).map(move |x| (x, y)))
        .filter(|(x, y)| fixture.planes[0][y * width + x] > 0)
        .collect();
    let x_max = kept
        .iter()
        .map(|(x, _)| *x)
        .max()
        .expect("the subject is kept");
    let (y_min, y_max) = (
        kept.iter().map(|(_, y)| *y).min().expect("kept"),
        kept.iter().map(|(_, y)| *y).max().expect("kept"),
    );
    let (sx, sy) = ((x_max + 40) & !1, usize::midpoint(y_min, y_max) & !1);
    let (hx0, hy0) = (sx - HALO_PX, sy - HALO_PX);
    let (hx1, hy1) = (sx + SPARK_SIDE - 1 + HALO_PX, sy + SPARK_SIDE - 1 + HALO_PX);
    assert!(
        hx1 + 8 < width && hy1 < height,
        "the halo lies inside the frame"
    );
    let frames_dir = root.join("frames");
    std::fs::create_dir_all(&frames_dir).expect("frames dir");
    let mut planes = fixture.planes.clone();
    decode_native(&ffmpeg(), &fixture_clip(), &mut |index, rgb| {
        let mut frame = image::RgbImage::from_raw(width as u32, height as u32, rgb.to_vec())
            .expect("frame size");
        if SPARK_FRAMES.contains(&index) {
            for y in hy0..=hy1 {
                for x in hx0..=hx1 {
                    let plane = &mut planes[index];
                    assert_eq!(plane[y * width + x], 0, "the halo lies over dropped pixels");
                    let spark =
                        (sx..sx + SPARK_SIDE).contains(&x) && (sy..sy + SPARK_SIDE).contains(&y);
                    let (colour, alpha) = if spark { (SPARK_RGB, 255) } else { (halo, 0) };
                    frame.put_pixel(x as u32, y as u32, image::Rgb(colour));
                    plane[y * width + x] = alpha;
                }
            }
        }
        frame
            .save(frames_dir.join(format!("f_{index:04}.png")))
            .expect("frame png");
    })
    .expect("the fixture decodes");
    let clip = root.join("spark_idle.mp4");
    encode_lossless(&frames_dir, &clip);
    let set = rehashed_set(root, &fixture, &planes, Some(&clip));
    let as_u32 = |v: usize| u32::try_from(v).expect("invariant: frame sizes fit u32");
    (
        clip,
        set,
        [as_u32(hx0), as_u32(hy0), as_u32(hx1), as_u32(hy1)],
    )
}

/// T-R1: a halo the matte drops passes P-5 in a real clip. The halo is 20 % spark and 80 %
/// backdrop, farther than `far_min` from the backdrop (so Amendment 3's rule counted it) but
/// implying an alpha well below the silhouette's against the kept spark beside it: the end of a
/// correct glow ramp (Amendment 8, §A8.2). It is still reported in `far_transparent_ppm`.
#[test]
fn t_r1_a_halo_the_matte_drops_passes_p5_in_a_real_clip() {
    let spec = shipped_plates();
    let dir = tempfile::tempdir().expect("tempdir");
    let (clip, set, halo) = spark_with_halo(dir.path(), 0.2);
    let measured =
        measure_plates(&ffmpeg(), &clip, &set, &spec, "halo").expect("the halo set measures");
    let checks = measured.checks;
    println!("halo {halo:?}: {checks:?}");
    let fixture = measure_plates(&ffmpeg(), &fixture_clip(), &fixture_set(), &spec, "fixture")
        .expect("the fixture measures")
        .checks;
    assert!(
        checks.cut_subject_ppm <= spec.max_cut_subject_ppm,
        "{checks:?}"
    );
    assert!(
        checks.far_transparent_ppm > fixture.far_transparent_ppm,
        "the halo is far from the backdrop: {checks:?} against {fixture:?}"
    );
}

/// T-R2, the control of T-R1: the same halo in the spark's full colour is a cut, refused by P-5
/// at a frame of [`SPARK_FRAMES`]. The region is the bounding box of every counted pixel of that
/// frame: the halo's box, joined with the fixture's own counted pixels when the frame is the
/// fixture's worst ([`FIXTURE_CUT_SUBJECT`], frame 31, which lies within the spark's frames).
#[test]
fn t_r2_a_halo_in_the_sparks_own_colour_is_refused_by_p5() {
    let spec = shipped_plates();
    let dir = tempfile::tempdir().expect("tempdir");
    let (clip, set, [x0, y0, x1, y1]) = spark_with_halo(dir.path(), 1.0);
    let measured =
        measure_plates(&ffmpeg(), &clip, &set, &spec, "cut halo").expect("the cut set measures");
    let checks = measured.checks;
    println!("cut halo: {checks:?}");
    match checks.verdict(&spec, "cut halo") {
        Err(PlatesError::CutSubject {
            ppm, limit, region, ..
        }) => {
            assert!(ppm > limit, "{ppm} > {limit}");
            assert!(SPARK_FRAMES.contains(&(region.frame as usize)), "{region}");
            let own = FIXTURE_CUT_SUBJECT.1;
            let expected = if own.frame == region.frame {
                [
                    x0.min(own.x_min),
                    y0.min(own.y_min),
                    x1.max(own.x_max),
                    y1.max(own.y_max),
                ]
            } else {
                [x0, y0, x1, y1]
            };
            assert_eq!(
                [region.x_min, region.y_min, region.x_max, region.y_max],
                expected,
                "{region}"
            );
        }
        other => panic!("the cut halo is not refused by P-5: {other:?}"),
    }
}

/// Encodes the frames `frames_dir/f_%04d.png` to `clip`, H.264 lossless in its YUV 4:2:0
/// (`-qp 0`), at the fixture's 24 fps.
fn encode_lossless(frames_dir: &Path, clip: &Path) {
    let status = std::process::Command::new(ffmpeg())
        .args(["-y", "-loglevel", "error", "-framerate", "24", "-i"])
        .arg(frames_dir.join("f_%04d.png"))
        .args([
            "-c:v",
            "libx264",
            "-qp",
            "0",
            "-preset",
            "ultrafast",
            "-pix_fmt",
            "yuv420p",
        ])
        .arg(clip)
        .status()
        .expect("ffmpeg runs");
    assert!(
        status.success(),
        "ffmpeg could not encode {}",
        clip.display()
    );
}

/// The first `width`-pixel run of fully opaque columns in rows `rows` of `plane`, from the
/// left, at an even column: an interior tile of the subject.
fn interior_tile(
    plane: &[u8],
    width: usize,
    rows: std::ops::Range<usize>,
    tile: usize,
) -> Option<usize> {
    (0..width - tile).step_by(2).find(|x| {
        rows.clone()
            .all(|y| (*x..*x + tile).all(|c| plane[y * width + c] == 255))
    })
}

/// T-Q2: border contact excuses nothing and condemns nothing. The fixture with its alpha
/// extended to the frame's left edge over a 40-pixel band, filled in the clip with real subject
/// colour copied from an interior tile of each frame (a temporary clip and plate set,
/// re-encoded and re-hashed), passes P-5 and P-6.
#[test]
fn t_q2_subject_reaching_the_border_passes() {
    const BAND: usize = 40;
    let spec = shipped_plates();
    let fixture = load_plate_set(&fixture_set()).expect("the fixture loads");
    let (width, height) = (
        fixture.record.source.width as usize,
        fixture.record.source.height as usize,
    );
    // Rows through the middle of the subject's opaque body in frame 0, starting on an even row
    // so the band's edges fall on the 4:2:0 chroma grid.
    let opaque_rows: Vec<usize> = (0..height)
        .filter(|y| (0..width).any(|x| fixture.planes[0][y * width + x] == 255))
        .collect();
    let middle = usize::midpoint(opaque_rows[0], opaque_rows[opaque_rows.len() - 1]);
    let rows = (middle - BAND / 2) & !1..((middle - BAND / 2) & !1) + BAND;
    let dir = tempfile::tempdir().expect("tempdir");
    let frames_dir = dir.path().join("frames");
    std::fs::create_dir_all(&frames_dir).expect("frames dir");
    let mut planes = fixture.planes.clone();
    decode_native(&ffmpeg(), &fixture_clip(), &mut |index, rgb| {
        let plane = &mut planes[index];
        let tile = interior_tile(plane, width, rows.clone(), BAND)
            .unwrap_or_else(|| panic!("frame {index} has an opaque tile in rows {rows:?}"));
        let mut frame = image::RgbImage::from_raw(width as u32, height as u32, rgb.to_vec())
            .expect("frame size");
        for y in rows.clone() {
            for x in 0..tile {
                let from = *frame.get_pixel((tile + x % BAND) as u32, y as u32);
                frame.put_pixel(x as u32, y as u32, from);
                plane[y * width + x] = 255;
            }
        }
        frame
            .save(frames_dir.join(format!("f_{index:04}.png")))
            .expect("frame png");
    })
    .expect("the fixture decodes");
    let clip = dir.path().join("banded_idle.mp4");
    encode_lossless(&frames_dir, &clip);
    let banded = rehashed_set(dir.path(), &fixture, &planes, Some(&clip));
    let measured = measure_plates(&ffmpeg(), &clip, &banded, &spec, "banded")
        .expect("the banded set measures");
    let checks = measured.checks;
    println!("banded: {checks:?}");
    assert!(
        checks.cut_subject_ppm <= spec.max_cut_subject_ppm,
        "{checks:?}"
    );
    assert!(
        checks.stray_veil_ppm <= spec.max_stray_veil_ppm,
        "{checks:?}"
    );
    assert!(
        checks.coverage_min_permille > measured_fixture_coverage(&spec),
        "the band is kept: {checks:?}"
    );
}

/// The fixture's smallest per-frame opaque share, per mille.
fn measured_fixture_coverage(spec: &PlatesSpec) -> u32 {
    measure_plates(&ffmpeg(), &fixture_clip(), &fixture_set(), spec, "fixture")
        .expect("the fixture measures")
        .checks
        .coverage_min_permille
}

/// The Idle's plate checks in `work`'s record.
fn idle_checks(work: &Work) -> asset_baker::plates::checks::PlatesChecks {
    match &work.record().states[&AnimState::Idle].matte {
        Some(StateMatte::Plates { checks, .. }) => *checks,
        other => panic!("the Idle state is not plated: {other:?}"),
    }
}

/// T-L1: the fixture bakes with the scale lock asked: no refusal; the record says the lock was
/// asked and records its enlargement, 0 because the fixture's camera holds still; the P-figures equal those of the shared bake without a
/// lock, because the checks run on the clip's unmoved frames, before the lock.
#[test]
fn t_l1_the_fixture_bakes_with_a_scale_lock_and_unchanged_figures() {
    let work = Work::with_seam(None, true);
    let stdout = work.bake();
    let seam = work.record().states[&AnimState::Idle]
        .seam
        .expect("the Idle has a seam repair");
    println!("fixture with the scale lock: {seam:?}");
    assert_eq!(seam.scale_lock, Some(true));
    assert_eq!(seam.crossfade_frames, 2);
    // The fixture's camera holds still: its fitted zoom is under the lock's threshold, so the
    // lock applies nothing (Amendment 3 §A3.5: T-L2 carries the zoom case).
    assert_eq!(seam.scale_permille, 0);
    assert!(stdout.contains("scale lock 0 per mille"), "{stdout}");
    assert_eq!(idle_checks(&work), idle_checks(shared()));
    assert_eq!(
        std::fs::read(work.png()).expect("atlas bytes"),
        std::fs::read(shared().png()).expect("atlas bytes"),
        "a lock that applies nothing leaves the atlas's bytes"
    );
    let unlocked = shared().record().states[&AnimState::Idle]
        .seam
        .expect("the shared Idle has a seam repair");
    assert_eq!(
        (unlocked.scale_lock, unlocked.scale_permille),
        (Some(false), 0)
    );
}

/// `values` (`channels` per pixel, `width`×`height`) pushed in by `magnification` about the
/// frame's centre: output pixel `q` samples `c + (q − c) / magnification` bilinearly, a sample
/// beyond the frame repeating its edge pixel. A camera push-in, applied alike to a frame and
/// its plate.
fn pushed_in(
    values: &[u8],
    channels: usize,
    (width, height): (usize, usize),
    magnification: f64,
) -> Vec<u8> {
    let centre = [(width - 1) as f64 / 2.0, (height - 1) as f64 / 2.0];
    let source = |q: usize, axis: usize, side: usize| {
        let s = (centre[axis] + (q as f64 - centre[axis]) / magnification)
            .clamp(0.0, (side - 1) as f64);
        let s0 = s.floor() as usize;
        (s0, (s0 + 1).min(side - 1), s - s0 as f64)
    };
    let mut out = vec![0_u8; values.len()];
    for y in 0..height {
        let (y0, y1, fy) = source(y, 1, height);
        for x in 0..width {
            let (x0, x1, fx) = source(x, 0, width);
            for c in 0..channels {
                let at = |sx: usize, sy: usize| f64::from(values[(sy * width + sx) * channels + c]);
                let upper = at(x0, y0) + (at(x1, y0) - at(x0, y0)) * fx;
                let lower = at(x0, y1) + (at(x1, y1) - at(x0, y1)) * fx;
                out[(y * width + x) * channels + c] =
                    (upper + (lower - upper) * fy).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    out
}

/// The zoom of T-L2's clip from its first frame to its last (6 %).
const PUSH_IN_GROWTH: f64 = 0.06;

/// T-L2: a zooming clip made from the fixture (every frame and its plate pushed in by the same
/// steady 6 % zoom, the clip re-encoded losslessly and the plate set re-hashed, in a temporary
/// directory) bakes with the scale lock: the lock measures the zoom and records an
/// enlargement near the kept frames' share of it, the P-checks pass, and the loop's wrap is
/// within the loop check's bound, as T-P7 asks of the unmoved fixture.
#[test]
fn t_l2_a_zooming_plated_clip_bakes_with_the_lock_and_wraps() {
    let fixture = load_plate_set(&fixture_set()).expect("the fixture loads");
    let size = (
        fixture.record.source.width as usize,
        fixture.record.source.height as usize,
    );
    let last = (fixture.planes.len() - 1) as f64;
    let magnification = |index: usize| (1.0 + PUSH_IN_GROWTH).powf(index as f64 / last);
    let dir = tempfile::tempdir().expect("tempdir");
    let frames_dir = dir.path().join("frames");
    std::fs::create_dir_all(&frames_dir).expect("frames dir");
    let mut planes = fixture.planes.clone();
    decode_native(&ffmpeg(), &fixture_clip(), &mut |index, rgb| {
        let m = magnification(index);
        planes[index] = pushed_in(&fixture.planes[index], 1, size, m);
        image::RgbImage::from_raw(size.0 as u32, size.1 as u32, pushed_in(rgb, 3, size, m))
            .expect("frame size")
            .save(frames_dir.join(format!("f_{index:04}.png")))
            .expect("frame png");
    })
    .expect("the fixture decodes");
    let zooming = dir.path().join("zooming_idle.mp4");
    let status = std::process::Command::new(ffmpeg())
        .args(["-y", "-loglevel", "error", "-framerate", "24", "-i"])
        .arg(frames_dir.join("f_%04d.png"))
        .args([
            "-c:v",
            "libx264",
            "-qp",
            "0",
            "-preset",
            "ultrafast",
            "-pix_fmt",
            "yuv420p",
        ])
        .arg(&zooming)
        .status()
        .expect("ffmpeg runs");
    assert!(status.success(), "ffmpeg could not encode the zooming clip");
    let set = rehashed_set(dir.path(), &fixture, &planes, Some(&zooming));

    let work = Work::with_seam(None, true);
    std::fs::copy(&zooming, work.clip()).expect("copy the zooming clip");
    let output = work.bake_with(&set);
    assert!(output.status.success(), "{}", common::cli::text(&output));
    let seam = work.record().states[&AnimState::Idle]
        .seam
        .expect("the Idle has a seam repair");
    let checks = idle_checks(&work);
    println!("zooming clip: {seam:?}, {checks:?}");
    assert_eq!(seam.scale_lock, Some(true));
    // The kept frames span nearly the whole clip, so the lock undoes nearly the whole zoom.
    let expected = (PUSH_IN_GROWTH * 1000.0) as u32;
    assert!(
        seam.scale_permille.abs_diff(expected) <= 8,
        "{} per mille, the push-in is about {expected}",
        seam.scale_permille
    );
    let measures =
        asset_baker::clip_review::measure_loop(&idle_frames(&work)).expect("the loop measures");
    println!("zooming clip loop: {measures:?}");
    assert!(
        measures.wrap >= measures.step - LOOP_STEP_MARGIN,
        "{measures:?}"
    );
}

/// T-L3: `rebake --changed-only` leaves a plated atlas alone while its seam is unchanged,
/// re-bakes it when the seam's scale lock changes from off to on (the record says which was
/// asked, since a lock that measures no zoom records 0 per mille as no lock does), and leaves
/// it alone again afterwards.
#[test]
fn t_l3_rebake_follows_a_plated_seams_scale_lock() {
    let work = Work::new(None);
    work.bake();
    let first = std::fs::read(work.png()).expect("atlas bytes");
    let unchanged = rebake(&work, true);
    assert!(unchanged.contains("unchanged; not re-baked"), "{unchanged}");
    assert_eq!(std::fs::read(work.png()).expect("atlas bytes"), first);

    work.set_idle_scale_lock(false, true);
    let changed = rebake(&work, true);
    assert!(changed.contains("Re-baked 1 atlas"), "{changed}");
    let seam = work.record().states[&AnimState::Idle]
        .seam
        .expect("the Idle has a seam repair");
    assert_eq!(seam.scale_lock, Some(true));

    let locked = std::fs::read(work.png()).expect("atlas bytes");
    assert_eq!(locked, first, "the fixture's lock applies nothing (T-L1)");
    let again = rebake(&work, true);
    assert!(again.contains("unchanged; not re-baked"), "{again}");
    assert_eq!(std::fs::read(work.png()).expect("atlas bytes"), locked);
}

/// T-V1 (WP-H1, Amendment 7 §A7.7): a synthetic hand-in v2 of the fixture clip. The clip, as
/// the Idle clip of an identity that publishes only Idle, is laid out in a temporary media
/// checkout on the current style generation (whose route is `Plates`), with a generation-log
/// entry, a prompt carrying the generation's sentence and, as the keyframe the log names, the
/// fixture's committed seed mask (the hand-in only hashes it and reads its size).
/// `import-handin --media` records it; `bake-unit-videos` bakes it with the fixture's plates
/// and finds its origin in the ledger (`ExternalClip`, citing the line); `audit-media --strict`
/// verifies it. With the generation's route changed, the same atlas is refused for its route.
#[test]
#[allow(clippy::too_many_lines)]
fn t_v1_a_media_handin_of_the_fixture_imports_bakes_and_passes_the_strict_audit() {
    let catalog = common::cli::shipped_catalog();
    let slug = common::cli::identity_with_actions(&catalog, &[AnimState::Idle], false, |_| true);
    let work = Work::for_unit(None, false, slug.clone());
    let style = MediaStyle::load(&work.path).expect("the bundle's style loads");
    let generation = style.style.current();
    assert_eq!(
        style.routes.get(generation.id),
        Some(&asset_baker::plates::AlphaRoute::Plates),
        "the current generation is matted into plates"
    );
    let layout = asset_baker::handin_media::MediaLayout::of(generation.id);
    let checkout = work.path.join("media-checkout");
    let stem = format!("{slug}_idle");
    for dir in [&layout.videos, &layout.keyframes, "prompts"] {
        std::fs::create_dir_all(checkout.join(dir)).expect("checkout dir");
    }
    let clip = checkout.join(&layout.videos).join(format!("{stem}.mp4"));
    std::fs::copy(fixture_clip(), &clip).expect("clip");
    std::fs::copy(
        fixture_dir().join("aether_automaton_idle_seed.png"),
        checkout.join(&layout.keyframes).join(format!("{stem}.png")),
    )
    .expect("keyframe");
    std::fs::write(
        checkout.join(&layout.log),
        format!("{stem}.mp4 | Omni 1.2 Flash (Flow, Frames, 720p, 4s, x1) | grey/{stem}.png start+end | 61s | the pilot clip\n"),
    )
    .expect("log");
    let prompts = serde_json::json!({ stem.clone(): { "prompt": format!("The automaton idles. {}", generation.text()) } });
    std::fs::write(checkout.join(&layout.prompts), prompts.to_string()).expect("prompts");
    let ledger = work.path.join("ledger.jsonl");
    let imported = common::cli::baker_with_assets(&work.path)
        .args(["import-handin", "--media"])
        .arg(&checkout)
        .args(["--clip", &stem, "--agent", "a test", "--ledger"])
        .arg(&ledger)
        .output()
        .expect("run baker");
    assert!(
        imported.status.success(),
        "{}",
        common::cli::text(&imported)
    );

    let baked = common::cli::baker_with_assets(&work.path)
        .args(["bake-unit-videos", "--unit", &slug, "--idle"])
        .arg(&clip)
        .arg("--videos-dir")
        .arg(checkout.join(&layout.videos))
        .arg("--output-dir")
        .arg(work.textures())
        .arg("--ledger")
        .arg(&ledger)
        .arg("--plates")
        .arg(format!("idle={}", work.set_dir().display()))
        .args(["--size", &FRAME_SIZE.to_string(), "--fps", &FPS.to_string()])
        .output()
        .expect("run baker");
    assert!(baked.status.success(), "{}", common::cli::text(&baked));
    let state = &work.record().states[&AnimState::Idle];
    match &state.origin {
        ClipOrigin::ExternalClip {
            generator,
            model,
            prompt_sha256,
            style_version,
            ledger_line,
            keyframe_sha256,
            ..
        } => {
            assert_eq!(generator, "Flow, Frames, 720p, 4s, x1: a test");
            assert_eq!(model, "Omni 1.2 Flash");
            assert!(prompt_sha256.is_some());
            assert_eq!(style_version.as_deref(), Some(generation.id));
            assert_eq!(*ledger_line, Some(1));
            assert!(keyframe_sha256.is_some());
        }
        other => panic!("not an ExternalClip origin: {other:?}"),
    }
    assert!(matches!(state.matte, Some(StateMatte::Plates { .. })));

    // The bundle's `videos` holds the same clip bytes (Work copied the fixture there), which the
    // audit reads until WP-H2 records where the clip is in the media repository.
    let required = work.path.join("required.ron");
    std::fs::write(
        &required,
        format!("(format_version: 1, identities: [(slug: \"{slug}\", tier: Required)])"),
    )
    .expect("required set");
    let audit = |report: &str| {
        common::cli::baker_with_assets(&work.path)
            .args(["audit-media", "--strict", "--required-set"])
            .arg(&required)
            .arg("--report")
            .arg(work.path.join(report))
            .arg("--ledger")
            .arg(&ledger)
            .output()
            .expect("run baker")
    };
    let verified = audit("report.json");
    assert!(
        verified.status.success(),
        "{}",
        common::cli::text(&verified)
    );
    assert!(
        String::from_utf8_lossy(&verified.stdout).contains("1 of 1 verified"),
        "{}",
        common::cli::text(&verified)
    );

    let style_file = work.style_file();
    let text = std::fs::read_to_string(&style_file).expect("style");
    let route = format!("\"{}\": Plates,", generation.id);
    assert!(text.contains(&route), "the routes are one line each");
    std::fs::write(
        &style_file,
        text.replacen(&route, &format!("\"{}\": Opaque,", generation.id), 1),
    )
    .expect("write style");
    let rerouted = audit("report-rerouted.json");
    assert!(
        !rerouted.status.success(),
        "{}",
        common::cli::text(&rerouted)
    );
    assert!(
        String::from_utf8_lossy(&rerouted.stdout).contains("alpha route"),
        "{}",
        common::cli::text(&rerouted)
    );
}

/// A full commit hash for the temporary media checkouts of T-M1 and T-M2; the baker records
/// it as given and never runs git.
const MEDIA_COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";

/// SHA-256 of the fixture's `plates.ron`.
fn fixture_record_sha256() -> String {
    sha256_file(&fixture_set().join(PLATE_RECORD_FILE))
}

/// T-M1 (Amendment 7 §A7.4): `--media-source ROOT=COMMIT` records where the clip and the plate
/// set are relative to ROOT, the commit as given, and the hash of `plates.ron`; the plated
/// matte records the set's `model_input_sha256` and `PLATES_ALGORITHM_VERSION`; the atlas bytes
/// do not change. A clip outside ROOT is refused before anything is written.
#[test]
fn t_m1_media_source_records_the_paths_and_refuses_a_clip_outside_the_root() {
    let work = Work::new(None);
    let refused = common::cli::baker_with_assets(&work.path)
        .args(["bake-unit-videos", "--unit", &work.slug, "--idle"])
        .arg(work.clip())
        .arg("--videos-dir")
        .arg(work.path.join("videos"))
        .arg("--output-dir")
        .arg(work.textures())
        .arg("--external-origin")
        .arg(format!("idle={}", work.path.join("origin.ron").display()))
        .arg("--plates")
        .arg(format!("idle={}", work.set_dir().display()))
        .arg("--media-source")
        .arg(format!("{}={MEDIA_COMMIT}", work.store().display()))
        .args(["--size", &FRAME_SIZE.to_string(), "--fps", &FPS.to_string()])
        .output()
        .expect("run baker");
    assert!(!refused.status.success(), "{}", common::cli::text(&refused));
    assert!(
        common::cli::text(&refused).contains("is not inside the media checkout"),
        "{}",
        common::cli::text(&refused)
    );
    assert!(
        !work.png().exists(),
        "nothing is written for a refused bake"
    );

    let output = common::cli::baker_with_assets(&work.path)
        .args(["bake-unit-videos", "--unit", &work.slug, "--idle"])
        .arg(work.clip())
        .arg("--videos-dir")
        .arg(work.path.join("videos"))
        .arg("--output-dir")
        .arg(work.textures())
        .arg("--external-origin")
        .arg(format!("idle={}", work.path.join("origin.ron").display()))
        .arg("--plates")
        .arg(format!("idle={}", work.set_dir().display()))
        .arg("--media-source")
        .arg(format!("{}={MEDIA_COMMIT}", work.path.display()))
        .args(["--size", &FRAME_SIZE.to_string(), "--fps", &FPS.to_string()])
        .output()
        .expect("run baker");
    assert!(output.status.success(), "{}", common::cli::text(&output));
    let record = work.record();
    assert_eq!(record.format_version, PLATES_PROVENANCE_FORMAT_VERSION);
    let state = &record.states[&AnimState::Idle];
    assert_eq!(
        state.media,
        Some(MediaReference {
            commit: MEDIA_COMMIT.into(),
            clip: format!("videos/{}_idle.mp4", work.slug),
            plates: Some(format!("plates/{}_idle/{FIXTURE_SET}", work.slug)),
            plates_record_sha256: Some(fixture_record_sha256()),
        })
    );
    let fixture_record = load_plate_set(&fixture_set())
        .expect("the fixture loads")
        .record;
    match &state.matte {
        Some(StateMatte::Plates {
            model_input_sha256,
            algorithm_version,
            ..
        }) => {
            assert!(model_input_sha256.is_some());
            assert_eq!(
                *model_input_sha256,
                fixture_record.source.model_input_sha256
            );
            assert_eq!(*algorithm_version, Some(PLATES_ALGORITHM_VERSION));
        }
        other => panic!("the Idle state is not plated: {other:?}"),
    }
    assert_eq!(sha256_file(&work.png()), FIXTURE_ATLAS_SHA256);
}

/// A temporary media checkout of the committed fixture, laid out as the media repository is
/// (`raw/videos_g3/`, `plates/g3/<clip stem>/<plate-set id>/`) under `<checkouts>/<commit>/`,
/// and the bake of `work`'s unit from it with `--media-source`.
struct MediaCheckout {
    /// Holds the checkouts while the test runs.
    _dir: tempfile::TempDir,
    /// `<checkouts>`.
    checkouts: PathBuf,
    /// `<checkouts>/<commit>`.
    root: PathBuf,
    /// The clip in the checkout.
    clip: PathBuf,
    /// The plate set in the checkout.
    set: PathBuf,
}

impl MediaCheckout {
    fn new(work: &Work) -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        let checkouts = dir.path().join("checkouts");
        let root = checkouts.join(MEDIA_COMMIT);
        let stem = format!("{}_idle", work.slug);
        let videos = root.join("raw/videos_g3");
        std::fs::create_dir_all(&videos).expect("videos");
        let clip = videos.join(format!("{stem}.mp4"));
        std::fs::copy(fixture_clip(), &clip).expect("clip");
        let set = root.join("plates/g3").join(&stem).join(FIXTURE_SET);
        copy_tree(&fixture_set(), &set);
        Self {
            _dir: dir,
            checkouts,
            root,
            clip,
            set,
        }
    }

    /// Bakes `work`'s unit from the checkout with `--media-source` and asserts success.
    fn bake(&self, work: &Work) {
        let output = self.bake_with(work, &[], None);
        assert!(output.status.success(), "{}", common::cli::text(&output));
    }

    /// Bakes `work`'s unit from the checkout with `--media-source`, then `flag` and `value` (for
    /// example `--media-checkout <dir>`).
    fn bake_with(&self, work: &Work, flag: &[&str], value: Option<&Path>) -> Output {
        let mut command = common::cli::baker_with_assets(&work.path);
        command.args(flag);
        if let Some(value) = value {
            command.arg(value);
        }
        command
            .args(["bake-unit-videos", "--unit", &work.slug, "--idle"])
            .arg(&self.clip)
            .arg("--videos-dir")
            .arg(self.root.join("raw/videos_g3"))
            .arg("--output-dir")
            .arg(work.textures())
            .arg("--external-origin")
            .arg(format!("idle={}", work.path.join("origin.ron").display()))
            .arg("--plates")
            .arg(format!("idle={}", self.set.display()))
            .arg("--media-source")
            .arg(format!("{}={MEDIA_COMMIT}", self.root.display()))
            .args(["--size", &FRAME_SIZE.to_string(), "--fps", &FPS.to_string()])
            .output()
            .expect("run baker")
    }

    /// Runs `verify-media` over `work`'s textures with these checkouts.
    fn verify(&self, work: &Work, extra: &[&str]) -> Output {
        common::cli::baker_with_assets(&work.path)
            .arg("verify-media")
            .arg("--media-checkouts")
            .arg(&self.checkouts)
            .arg("--textures-dir")
            .arg(work.textures())
            .args(extra)
            .output()
            .expect("run baker")
    }
}

/// Flips the last byte of `path`, runs `check`, and restores the file.
fn with_flipped_byte(path: &Path, check: impl FnOnce()) {
    let original = std::fs::read(path).expect("bytes");
    let mut changed = original.clone();
    let last = changed.last_mut().expect("a non-empty file");
    *last ^= 0x01;
    std::fs::write(path, &changed).expect("write");
    check();
    std::fs::write(path, &original).expect("restore");
}

/// T-M2 (Amendment 7 §A7.5): `verify-media --rebake` on a temporary media checkout made of
/// the committed fixture passes (clip hash, `plates.ron` hash, P-1, P-2, the decode, and a
/// byte-identical re-bake), and fails on a changed clip byte, a changed `plates.ron` and a
/// changed atlas byte, with no videos directory in the bundle. `--print paths` names the clip
/// and the set at the commit, and
/// `rebake --media-source --changed-only` reads the clip from the checkout and finds the
/// atlas unchanged. Offline, with the fixture's real clip and plates.
#[test]
fn t_m2_verify_media_rebakes_the_fixture_from_a_media_checkout_and_finds_each_change() {
    let work = Work::new(None);
    let media = MediaCheckout::new(&work);
    media.bake(&work);
    let stem = format!("{}_idle", work.slug);

    let paths = media.verify(&work, &["--print", "paths"]);
    assert!(paths.status.success(), "{}", common::cli::text(&paths));
    assert_eq!(
        String::from_utf8_lossy(&paths.stdout),
        format!(
            "{MEDIA_COMMIT} plates/g3/{stem}/{FIXTURE_SET}\n{MEDIA_COMMIT} raw/videos_g3/{stem}.mp4\n"
        )
    );

    // The bundle holds no clips (owner decision of 2026-12-16 removed `assets/videos/`): an
    // atlas whose every slice names its media verifies and re-bakes without a videos directory.
    let bundle_videos = work.path.join("videos");
    if bundle_videos.exists() {
        std::fs::remove_dir_all(&bundle_videos).expect("remove the bundle's videos directory");
    }
    let passed = media.verify(&work, &["--rebake"]);
    assert!(passed.status.success(), "{}", common::cli::text(&passed));
    let text = common::cli::text(&passed);
    assert!(text.contains("re-baked byte for byte"), "{text}");
    assert!(
        text.contains("1 atlas(es) with media, 1 passed, 0 failed"),
        "{text}"
    );

    let rebake = common::cli::baker_with_assets(&work.path)
        .arg("rebake")
        .arg("--provenance-dir")
        .arg(work.textures())
        .arg("--output-dir")
        .arg(work.textures())
        .args(["--atlas", &work.slug, "--changed-only"])
        .arg("--media-source")
        .arg(format!("{}={MEDIA_COMMIT}", media.root.display()))
        .output()
        .expect("run baker");
    assert!(rebake.status.success(), "{}", common::cli::text(&rebake));
    assert!(
        common::cli::text(&rebake).contains("unchanged; not re-baked"),
        "{}",
        common::cli::text(&rebake)
    );

    let fails = |what: &str, needle: &str| {
        let output = media.verify(&work, &["--rebake"]);
        let text = common::cli::text(&output);
        assert!(!output.status.success(), "{what}: {text}");
        assert!(text.contains(needle), "{what}: {text}");
    };
    with_flipped_byte(&media.clip, || {
        fails("a changed clip byte", "clip 'raw/videos_g3/");
    });
    with_flipped_byte(&media.set.join(PLATE_RECORD_FILE), || {
        fails("a changed plates.ron", "plates.ron hashes");
    });
    with_flipped_byte(&work.png(), || {
        fails("a changed atlas byte", ".png' hashes");
    });
    let again = media.verify(&work, &[]);
    assert!(again.status.success(), "{}", common::cli::text(&again));
}

/// T-M3 (plan `2026-12-16-flipbook-media-memory.md` Amendment 2 §A2.6, WP-M1): masters in the
/// media repository. The fixture is baked from a media checkout with `--media-checkout`: the
/// PNG master moves into the checkout's `masters/textures/`, the KTX2 and records stay in the
/// textures directory. `encode-gpu --check --exact` finds no master without the checkout and
/// passes with it; `masters pin` cites the master; `verify-media` then reads it at its commit,
/// re-bakes it and re-encodes its KTX2 byte for byte, and names the commit and path when the
/// master or the KTX2 changes; a re-bake that reproduces the master keeps its citation.
#[test]
#[allow(clippy::too_many_lines)]
fn t_m3_a_master_moves_to_the_media_checkout_is_pinned_and_verified() {
    let work = Work::new(None);
    let media = MediaCheckout::new(&work);
    let master_path = format!("masters/textures/{}.png", work.slug);
    let master = media.root.join(&master_path);
    let ktx2 = work.textures().join(format!("{}.ktx2", work.slug));

    let output = media.bake_with(&work, &["--media-checkout"], Some(&media.root));
    assert!(output.status.success(), "{}", common::cli::text(&output));
    assert!(
        common::cli::text(&output).contains("PNG master: moved to"),
        "{}",
        common::cli::text(&output)
    );
    assert!(master.is_file(), "the master is in the checkout");
    assert!(
        !work.png().exists(),
        "no PNG stays in the textures directory"
    );
    assert!(ktx2.is_file(), "the KTX2 is in the textures directory");
    assert_eq!(sha256_file(&master), work.record().atlas_sha256);
    assert_eq!(work.record().master, None, "unpinned until `masters pin`");

    let encode_check = |checkout: Option<&Path>| {
        let mut command = common::cli::baker_with_assets(&work.path);
        command
            .args([
                "encode-gpu",
                "--unit",
                &work.slug,
                "--check",
                "--exact",
                "--dir",
            ])
            .arg(work.textures());
        if let Some(checkout) = checkout {
            command.arg("--media-checkout").arg(checkout);
        }
        command.output().expect("run baker")
    };
    let missing = encode_check(None);
    assert!(!missing.status.success(), "{}", common::cli::text(&missing));
    assert!(
        common::cli::text(&missing).contains("is missing"),
        "{}",
        common::cli::text(&missing)
    );
    let found = encode_check(Some(&media.root));
    assert!(found.status.success(), "{}", common::cli::text(&found));

    let pin = |commit: &str| {
        common::cli::baker_with_assets(&work.path)
            .args(["masters", "pin", "--commit", commit, "--textures-dir"])
            .arg(work.textures())
            .arg("--media-checkout")
            .arg(&media.root)
            .output()
            .expect("run baker")
    };
    let refused = pin("not-a-commit");
    assert!(!refused.status.success(), "{}", common::cli::text(&refused));
    assert_eq!(work.record().master, None);
    let pinned = pin(MEDIA_COMMIT);
    assert!(pinned.status.success(), "{}", common::cli::text(&pinned));
    assert_eq!(
        work.record().master,
        Some(asset_baker::masters::MasterReference {
            commit: MEDIA_COMMIT.into(),
            path: master_path.clone(),
        })
    );
    let again = pin(MEDIA_COMMIT);
    assert!(
        common::cli::text(&again).contains("0 record(s) cite"),
        "{}",
        common::cli::text(&again)
    );
    let cited = encode_check(None);
    assert!(
        common::cli::text(&cited).contains(MEDIA_COMMIT)
            && common::cli::text(&cited).contains("--media-checkout"),
        "a cited master without a checkout names its commit: {}",
        common::cli::text(&cited)
    );

    let paths = media.verify(&work, &["--print", "paths"]);
    assert!(
        String::from_utf8_lossy(&paths.stdout).contains(&format!("{MEDIA_COMMIT} {master_path}\n")),
        "{}",
        common::cli::text(&paths)
    );
    let passed = media.verify(&work, &["--rebake", "--gpu-exact"]);
    let text = common::cli::text(&passed);
    assert!(passed.status.success(), "{text}");
    assert!(text.contains("re-baked byte for byte"), "{text}");
    assert!(
        text.contains("verified with its KTX2, re-encoded byte for byte"),
        "{text}"
    );

    let fails = |what: &str, extra: &[&str], needles: &[&str]| {
        let output = media.verify(&work, extra);
        let text = common::cli::text(&output);
        assert!(!output.status.success(), "{what}: {text}");
        for needle in needles {
            assert!(text.contains(needle), "{what}: {text}");
        }
    };
    with_flipped_byte(&master, || {
        fails(
            "a changed master byte",
            &[],
            &[MEDIA_COMMIT, &master_path, "hashes"],
        );
    });
    with_flipped_byte(&ktx2, || {
        fails(
            "a changed KTX2 byte",
            &["--gpu-exact"],
            &["encode-gpu --check"],
        );
    });

    let rebake = common::cli::baker_with_assets(&work.path)
        .arg("rebake")
        .arg("--provenance-dir")
        .arg(work.textures())
        .arg("--output-dir")
        .arg(work.textures())
        .args(["--atlas", &work.slug])
        .arg("--media-source")
        .arg(format!("{}={MEDIA_COMMIT}", media.root.display()))
        .arg("--media-checkout")
        .arg(&media.root)
        .output()
        .expect("run baker");
    let text = common::cli::text(&rebake);
    assert!(rebake.status.success(), "{text}");
    assert!(text.contains("its citation stays"), "{text}");
    assert!(work.record().master.is_some(), "{text}");
    assert!(!work.png().exists(), "the re-baked master moved too");
    assert_eq!(sha256_file(&master), work.record().atlas_sha256);
}

/// A clip distinct from the fixture with a valid plate set of its own, for T-D1: the fixture's
/// frames and plates in reverse order, the frames re-encoded losslessly with a silent sound
/// track (the hand-in's format), and the set re-hashed as a tool writes one ([`rehashed_set`]).
/// Returns the clip and the set's directory, both under `dir`.
fn reversed_fixture(dir: &Path) -> (PathBuf, PathBuf) {
    let fixture = load_plate_set(&fixture_set()).expect("the fixture loads");
    let frames_dir = dir.join("reversed_frames");
    std::fs::create_dir_all(&frames_dir).expect("frames dir");
    let last = fixture.planes.len() - 1;
    let (width, height) = (fixture.record.source.width, fixture.record.source.height);
    decode_native(&ffmpeg(), &fixture_clip(), &mut |index, rgb| {
        image::RgbImage::from_raw(width, height, rgb.to_vec())
            .expect("frame size")
            .save(frames_dir.join(format!("f_{:04}.png", last - index)))
            .expect("frame png");
    })
    .expect("the fixture decodes");
    let clip = dir.join("reversed.mp4");
    let status = std::process::Command::new(ffmpeg())
        .args(["-y", "-loglevel", "error", "-framerate", "24", "-i"])
        .arg(frames_dir.join("f_%04d.png"))
        .args(["-f", "lavfi", "-i", "anullsrc=r=48000:cl=stereo"])
        .args([
            "-map",
            "0:v",
            "-map",
            "1:a",
            "-c:v",
            "libx264",
            "-qp",
            "0",
            "-preset",
            "ultrafast",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "aac",
            "-shortest",
        ])
        .arg(&clip)
        .status()
        .expect("ffmpeg runs");
    assert!(
        status.success(),
        "ffmpeg could not encode the reversed clip"
    );
    let planes: Vec<Vec<u8>> = fixture.planes.iter().rev().cloned().collect();
    let set = rehashed_set(&dir.join("plates"), &fixture, &planes, Some(&clip));
    (clip, set)
}

/// The hand-in of T-D1 and T-D2: the fixture as `slug`'s Idle clip and its time-reversed copy
/// as its damaged clip `<slug>_damaged`, each imported through hand-in v2 from a media checkout
/// in `work` and copied into the bundle's videos (the audit reads them there). Returns the
/// ledger, the checkout's videos directory and the reversed clip's plate set.
fn hand_in_idle_and_damaged(work: &Work, slug: &str) -> (PathBuf, PathBuf, PathBuf) {
    let style = MediaStyle::load(&work.path).expect("the bundle's style loads");
    let generation = style.style.current();
    let layout = asset_baker::handin_media::MediaLayout::of(generation.id);
    let checkout = work.path.join("media-checkout");
    for dir in [&layout.videos, &layout.keyframes, "prompts"] {
        std::fs::create_dir_all(checkout.join(dir)).expect("checkout dir");
    }
    let mut log = String::new();
    let mut prompts = serde_json::Map::new();
    let (reversed, reversed_set) = reversed_fixture(&work.path.join("reversed"));
    for (word, source) in [("idle", fixture_clip()), ("damaged", reversed)] {
        let stem = format!("{slug}_{word}");
        std::fs::copy(
            &source,
            checkout.join(&layout.videos).join(format!("{stem}.mp4")),
        )
        .expect("clip");
        // The audit reads the bundle's copy of each clip (as in T-V1).
        std::fs::copy(
            &source,
            work.path.join("videos").join(format!("{stem}.mp4")),
        )
        .expect("bundle clip");
        std::fs::copy(
            fixture_dir().join("aether_automaton_idle_seed.png"),
            checkout.join(&layout.keyframes).join(format!("{stem}.png")),
        )
        .expect("keyframe");
        writeln!(
            log,
            "{stem}.mp4 | Omni 1.2 Flash (Flow, Frames, 720p, 4s, x1) | grey/{stem}.png start+end | 61s | the pilot clip"
        )
        .expect("writing to a String cannot fail");
        prompts.insert(
            stem,
            serde_json::json!({ "prompt": format!("The automaton idles. {}", generation.text()) }),
        );
    }
    std::fs::write(checkout.join(&layout.log), log).expect("log");
    std::fs::write(
        checkout.join(&layout.prompts),
        serde_json::Value::Object(prompts).to_string(),
    )
    .expect("prompts");
    let ledger = work.path.join("ledger.jsonl");
    for word in ["idle", "damaged"] {
        let imported = common::cli::baker_with_assets(&work.path)
            .args(["import-handin", "--media"])
            .arg(&checkout)
            .args([
                "--clip",
                &format!("{slug}_{word}"),
                "--agent",
                "a test",
                "--ledger",
            ])
            .arg(&ledger)
            .output()
            .expect("run baker");
        assert!(
            imported.status.success(),
            "{}",
            common::cli::text(&imported)
        );
    }
    let lines = std::fs::read_to_string(&ledger).expect("ledger");
    assert!(lines
        .lines()
        .nth(1)
        .is_some_and(|line| line.contains("\"state\":\"damaged\"")));
    (ledger, checkout.join(&layout.videos), reversed_set)
}

/// T-D1 (plan `2026-12-16-damaged-media-state.md` WP2, §6): the fixture handed in through hand-in
/// v2 as an identity's Idle clip and as its damaged clip `<slug>_damaged` (slot `damaged`, on its
/// own keyframe), baked packed with both plate sets (`--plates damaged=`), records the damaged
/// slice's `ExternalClip` origin citing its own line, passes `audit-media --strict`, and fails
/// it once the damaged slice's recorded clip hash is wrong.
#[test]
#[allow(clippy::too_many_lines)]
fn t_d1_a_handed_in_damaged_clip_bakes_with_its_plates_and_passes_the_strict_audit() {
    let catalog = common::cli::shipped_catalog();
    let slug = common::cli::identity_with_actions(&catalog, &[AnimState::Idle], false, |_| true);
    let work = Work::for_unit(None, false, slug.clone());
    let (ledger, videos, reversed_set) = hand_in_idle_and_damaged(&work, &slug);

    let baked = common::cli::baker_with_assets(&work.path)
        .args(["bake-unit-videos", "--unit", &slug, "--idle"])
        .arg(videos.join(format!("{slug}_idle.mp4")))
        .arg("--damaged")
        .arg(videos.join(format!("{slug}_damaged.mp4")))
        .arg("--videos-dir")
        .arg(&videos)
        .arg("--output-dir")
        .arg(work.textures())
        .arg("--ledger")
        .arg(&ledger)
        .arg("--plates")
        .arg(format!("idle={}", work.set_dir().display()))
        .arg("--plates")
        .arg(format!("damaged={}", reversed_set.display()))
        .args(["--size", &FRAME_SIZE.to_string(), "--fps", &FPS.to_string()])
        .output()
        .expect("run baker");
    assert!(baked.status.success(), "{}", common::cli::text(&baked));
    let record = work.record();
    let damaged = &record.damaged[&AnimState::Idle];
    assert!(matches!(
        damaged.origin,
        ClipOrigin::ExternalClip {
            ledger_line: Some(2),
            ..
        }
    ));
    assert!(matches!(damaged.matte, Some(StateMatte::Plates { .. })));
    assert_eq!(
        damaged.start_frame,
        record.states[&AnimState::Idle].frame_count,
        "packed after the state"
    );

    let required = work.path.join("required.ron");
    std::fs::write(
        &required,
        format!("(format_version: 1, identities: [(slug: \"{slug}\", tier: Required)])"),
    )
    .expect("required set");
    let audit = |report: &str| {
        common::cli::baker_with_assets(&work.path)
            .args(["audit-media", "--strict", "--required-set"])
            .arg(&required)
            .arg("--report")
            .arg(work.path.join(report))
            .arg("--ledger")
            .arg(&ledger)
            .output()
            .expect("run baker")
    };
    let verified = audit("report.json");
    assert!(
        verified.status.success(),
        "{}",
        common::cli::text(&verified)
    );

    let mut wrong = record.clone();
    wrong
        .damaged
        .get_mut(&AnimState::Idle)
        .expect("damaged record")
        .clip_sha256 = "0".repeat(64);
    wrong
        .save(&work.textures().join(format!("{slug}.provenance.ron")))
        .expect("save the wrong record");
    let refused = audit("report-wrong.json");
    assert!(!refused.status.success(), "{}", common::cli::text(&refused));
    assert!(
        common::cli::text(&refused).contains("Damaged Idle"),
        "{}",
        common::cli::text(&refused)
    );
}

/// T-D2 (plan `2026-12-16-damaged-media-state.md` WP2b, §6): the hand-in of T-D1 baked as an
/// identity (Idle) and its damaged companion `<slug>.damaged` (`--companion damaged`, both
/// plated). `audit-media --strict` reads the companion's own files: its entry is `Verified`
/// (its record and manifest, `validate_companion` against the identity, its damaged slice's
/// clip, plates and ledger line); the strict audit fails, naming the companion, once the
/// companion's recorded clip hash is wrong or its base state leaves the identity's atlas.
#[test]
#[allow(clippy::too_many_lines)]
fn t_d2_a_damaged_companion_is_audited_from_its_own_files() {
    let catalog = common::cli::shipped_catalog();
    let slug = common::cli::identity_with_actions(&catalog, &[AnimState::Idle], false, |_| true);
    let work = Work::for_unit(None, false, slug.clone());
    let (ledger, videos, reversed_set) = hand_in_idle_and_damaged(&work, &slug);
    let companion = asset_baker::manifest::damaged_companion_name(&slug);
    // The media repository's layout for plate sets (`plates/g3/<clip stem>/<set id>`), which a
    // media reference must name.
    let canonical = |stem: &str, set: &Path| {
        let id = set.file_name().expect("a set directory");
        let to = work.path.join("plates/g3").join(stem).join(id);
        copy_tree(set, &to);
        to
    };
    let idle_set = canonical(&format!("{slug}_idle"), &work.set_dir());
    let damaged_set = canonical(&format!("{slug}_damaged"), &reversed_set);
    let bake = |args: &[std::ffi::OsString]| {
        let output = common::cli::baker_with_assets(&work.path)
            .args(["bake-unit-videos", "--unit", &slug])
            .args(args)
            .arg("--videos-dir")
            .arg(&videos)
            .arg("--output-dir")
            .arg(work.textures())
            .arg("--ledger")
            .arg(&ledger)
            .arg("--media-source")
            .arg(format!("{}={MEDIA_COMMIT}", work.path.display()))
            .args(["--size", &FRAME_SIZE.to_string(), "--fps", &FPS.to_string()])
            .output()
            .expect("run baker");
        assert!(output.status.success(), "{}", common::cli::text(&output));
    };
    bake(&[
        "--idle".into(),
        videos.join(format!("{slug}_idle.mp4")).into(),
        "--plates".into(),
        format!("idle={}", idle_set.display()).into(),
    ]);
    bake(&[
        "--companion".into(),
        "damaged".into(),
        "--damaged".into(),
        videos.join(format!("{slug}_damaged.mp4")).into(),
        "--plates".into(),
        format!("damaged={}", damaged_set.display()).into(),
    ]);
    let record_path = work.textures().join(format!("{companion}.provenance.ron"));
    let record = MediaProvenance::load(&record_path).expect("the companion's record");
    assert!(record.states.is_empty());
    assert!(matches!(
        record.damaged[&AnimState::Idle].origin,
        ClipOrigin::ExternalClip {
            ledger_line: Some(2),
            ..
        }
    ));

    let required = work.path.join("required.ron");
    std::fs::write(
        &required,
        format!("(format_version: 1, identities: [(slug: \"{slug}\", tier: Required)])"),
    )
    .expect("required set");
    let audit = |report: &str| {
        common::cli::baker_with_assets(&work.path)
            .args(["audit-media", "--strict", "--required-set"])
            .arg(&required)
            .arg("--report")
            .arg(work.path.join(report))
            .arg("--ledger")
            .arg(&ledger)
            .output()
            .expect("run baker")
    };
    let verified = audit("report.json");
    let text = common::cli::text(&verified);
    assert!(verified.status.success(), "{text}");
    assert!(
        text.contains(&format!("{companion} (damaged companion, Verified)")),
        "{text}"
    );
    let report: serde_json::Value =
        serde_json::from_slice(&std::fs::read(work.path.join("report.json")).expect("report"))
            .expect("json");
    assert_eq!(report["format_version"], 5);
    assert_eq!(report["companion_entries"][0]["atlas"], companion.as_str());

    // `verify-media` reads the companion's record like any other: its clip and plates at the
    // commit, and a re-bake byte for byte (the work directory serves as the commit's checkout).
    let checkouts = tempfile::tempdir().expect("checkouts");
    std::os::unix::fs::symlink(&work.path, checkouts.path().join(MEDIA_COMMIT))
        .expect("checkout link");
    let verified = common::cli::baker_with_assets(&work.path)
        .arg("verify-media")
        .arg("--media-checkouts")
        .arg(checkouts.path())
        .arg("--textures-dir")
        .arg(work.textures())
        .arg("--rebake")
        .output()
        .expect("run baker");
    let text = common::cli::text(&verified);
    assert!(verified.status.success(), "{text}");
    assert!(
        text.contains("2 atlas(es) with media, 2 passed, 0 failed"),
        "{text}"
    );
    assert!(text.contains(&companion), "{text}");

    let mut wrong = record.clone();
    wrong
        .damaged
        .get_mut(&AnimState::Idle)
        .expect("damaged record")
        .clip_sha256 = "0".repeat(64);
    wrong.save(&record_path).expect("save the wrong record");
    let refused = audit("report-wrong.json");
    let text = common::cli::text(&refused);
    assert!(!refused.status.success(), "{text}");
    assert!(text.contains(&format!("{companion}: ")), "{text}");
    record.save(&record_path).expect("restore the record");

    // The identity's manifest without Idle: the companion's base state is gone.
    let manifest = work.textures().join(format!("{slug}.flipbook.ron"));
    let original = std::fs::read(&manifest).expect("manifest");
    let mut meta = FlipbookAtlasMeta::load_from_ron(&manifest).expect("identity manifest");
    let idle = meta.actions.remove(&AnimState::Idle).expect("Idle");
    meta.actions.insert(AnimState::Walk, idle);
    meta.save_to_ron(&manifest).expect("save");
    let refused = audit("report-base.json");
    let text = common::cli::text(&refused);
    assert!(!refused.status.success(), "{text}");
    assert!(text.contains("damaged companion: "), "{text}");
    std::fs::write(&manifest, original).expect("restore the manifest");
}

/// T-MH7 (plan `2026-12-17-mode-handin-v2.md`, WP2): a mode atlas baked from plates through
/// the mode hand-in. P-2 binds a plate set to its clip's bytes and decode, not to the clip's
/// file name (`plates::verify_plate_set`), so the fixture clip is laid out in a temporary media
/// checkout under each slice's mode stem (`<slug>-<mode>_<slice>.mp4`, one copy per slice the
/// first styled mode without a reframe needs) with the fixture's plate set at
/// `plates/<g>/<stem>/<id>/`, a log entry with the slice's pictures (D-5) and a prompt; each is
/// handed in with `import-handin --media`. `bake-mode-videos --plates --media-source` records
/// every slice `Plates` with its `media` and an `ExternalClip` origin; `verify-media --rebake`
/// passes on that checkout and fails on a changed clip byte. The committed fixture is never
/// changed.
#[test]
#[allow(clippy::too_many_lines)]
fn t_mh7_a_handed_in_mode_bakes_from_plates_and_passes_verify_media_rebake() {
    use asset_baker::handin_media::{allowed_mode_pictures, MediaLayout};
    use asset_baker::mode_media::{catalog_mode, required_mode_slices, ModeAtlasId};
    use std::fmt::Write as _;
    let shipped = MediaStyle::load(&common::cli::shipped_assets()).expect("the shipped style");
    let (slug, stance) = shipped
        .modes
        .modes()
        .find(|(_, spec)| spec.reframe.is_none())
        .map(|(id, _)| (id.slug.to_string(), id.stance.to_string()))
        .expect("the shipped style names a mode without a reframe");
    let id = ModeAtlasId {
        slug: &slug,
        stance: &stance,
    };
    let catalog = common::cli::shipped_catalog();
    let archetype = catalog.get_by_slug(&slug).expect("a catalog unit");
    let style_file = common::cli::shipped_assets().join(asset_baker::prompts::MEDIA_STYLE_FILE);
    let (_, mode) = catalog_mode(archetype, &stance, &style_file).expect("a catalog mode");
    let slots = required_mode_slices(archetype, mode);
    let spec = shipped.modes.spec(id).expect("styled");

    let bundle = tempfile::tempdir().expect("tempdir");
    for sub in ["catalog", "media"] {
        copy_tree(
            &common::cli::shipped_assets().join(sub),
            &bundle.path().join(sub),
        );
    }
    std::fs::remove_file(
        bundle
            .path()
            .join(asset_baker::placeholders::PLACEHOLDER_LIST_FILE),
    )
    .expect("the copied placeholder list");
    let textures = bundle.path().join("textures");
    std::fs::create_dir_all(&textures).expect("textures");
    let ledger = bundle.path().join("ledger.jsonl");

    let generation = shipped.style.current();
    let layout = MediaLayout::of(generation.id);
    let checkouts = bundle.path().join("checkouts");
    let root = checkouts.join(MEDIA_COMMIT);
    for dir in [&layout.videos, &layout.keyframes, "prompts"] {
        std::fs::create_dir_all(root.join(dir)).expect("checkout dir");
    }
    // The pictures the slices start and end on: the Idle keyframe `I` and the mode keyframe
    // `M`, two distinct transparent RGBA pictures (the hand-in hashes them and reads their size).
    for (stem, tint) in [(format!("{slug}_idle"), 40_u8), (id.atlas_name(), 200)] {
        image::RgbaImage::from_fn(272, 153, |x, y| {
            let inside = (16..256).contains(&x) && (16..137).contains(&y);
            image::Rgba([tint, 128, 255 - tint, if inside { 255 } else { 0 }])
        })
        .save_with_format(
            root.join(&layout.keyframes).join(format!("{stem}.png")),
            image::ImageFormat::Png,
        )
        .expect("keyframe");
    }
    let mut log = String::new();
    let mut prompts = serde_json::Map::new();
    let mut plates = Vec::new();
    for slot in &slots {
        let stem = id.clip_file(*slot).trim_end_matches(".mp4").to_string();
        std::fs::copy(
            fixture_clip(),
            root.join(&layout.videos).join(format!("{stem}.mp4")),
        )
        .expect("clip");
        let set = root
            .join("plates")
            .join(generation.id)
            .join(&stem)
            .join(FIXTURE_SET);
        copy_tree(&fixture_set(), &set);
        plates.push(format!("{slot}={}", set.display()));
        let pictures = allowed_mode_pictures(id, spec, *slot)[0]
            .to_string()
            .split(", ")
            .map(|part| format!("grey/{part}"))
            .collect::<Vec<_>>()
            .join(", ");
        writeln!(
            log,
            "{stem}.mp4 | Omni 1.2 Flash (Flow, Frames, 720p, 4s, x1) | {pictures} | 61s | the fixture as a mode clip"
        )
        .expect("writing to a String cannot fail");
        prompts.insert(
            stem.clone(),
            serde_json::json!({ "prompt": format!("The unit changes its stance. {}", generation.text()) }),
        );
    }
    std::fs::write(root.join(&layout.log), log).expect("log");
    std::fs::write(
        root.join(&layout.prompts),
        serde_json::Value::Object(prompts).to_string(),
    )
    .expect("prompts");
    for slot in &slots {
        let stem = id.clip_file(*slot).trim_end_matches(".mp4").to_string();
        let imported = common::cli::baker_with_assets(bundle.path())
            .args(["import-handin", "--media"])
            .arg(&root)
            .args(["--clip", &stem, "--agent", "a test", "--ledger"])
            .arg(&ledger)
            .output()
            .expect("run baker");
        assert!(
            imported.status.success(),
            "{stem}: {}",
            common::cli::text(&imported)
        );
    }

    let mut bake = common::cli::baker_with_assets(bundle.path());
    bake.args(["bake-mode-videos", "--unit", &slug, "--mode", &stance])
        .arg("--videos-dir")
        .arg(root.join(&layout.videos))
        .arg("--keyframes-dir")
        .arg(root.join(&layout.keyframes))
        .arg("--output-dir")
        .arg(&textures)
        .arg("--ledger")
        .arg(&ledger)
        .arg("--media-source")
        .arg(format!("{}={MEDIA_COMMIT}", root.display()))
        .args(["--size", &FRAME_SIZE.to_string(), "--fps", &FPS.to_string()]);
    for value in &plates {
        bake.arg("--plates").arg(value);
    }
    let baked = bake.output().expect("run baker");
    assert!(baked.status.success(), "{}", common::cli::text(&baked));
    let record =
        MediaProvenance::load(&textures.join(format!("{}.provenance.ron", id.atlas_name())))
            .expect("record loads");
    assert_eq!(record.format_version, PLATES_PROVENANCE_FORMAT_VERSION);
    for (line, slot) in (1..).zip(&slots) {
        let slice = record.slice(*slot).expect("every slice is baked");
        assert!(
            matches!(&slice.matte, Some(StateMatte::Plates { plate_set_id, .. }) if plate_set_id == FIXTURE_SET),
            "{slot}: {:?}",
            slice.matte
        );
        assert!(
            matches!(&slice.origin, ClipOrigin::ExternalClip { ledger_line: Some(cited), .. } if *cited == line),
            "{slot}: {:?}",
            slice.origin
        );
        let stem = id.clip_file(*slot).trim_end_matches(".mp4").to_string();
        assert_eq!(
            slice.media,
            Some(MediaReference {
                commit: MEDIA_COMMIT.into(),
                clip: format!("{}/{stem}.mp4", layout.videos),
                plates: Some(format!("plates/{}/{stem}/{FIXTURE_SET}", generation.id)),
                plates_record_sha256: Some(fixture_record_sha256()),
            }),
            "{slot}"
        );
    }

    let verify = || {
        common::cli::baker_with_assets(bundle.path())
            .arg("verify-media")
            .arg("--media-checkouts")
            .arg(&checkouts)
            .arg("--textures-dir")
            .arg(&textures)
            .arg("--rebake")
            .output()
            .expect("run baker")
    };
    let passed = verify();
    assert!(passed.status.success(), "{}", common::cli::text(&passed));
    assert!(
        common::cli::text(&passed).contains("re-baked byte for byte"),
        "{}",
        common::cli::text(&passed)
    );
    let first = slots[0];
    let stem = id.clip_file(first).trim_end_matches(".mp4").to_string();
    with_flipped_byte(
        &root.join(&layout.videos).join(format!("{stem}.mp4")),
        || {
            let failed = verify();
            assert!(!failed.status.success(), "{}", common::cli::text(&failed));
            assert!(
                common::cli::text(&failed)
                    .contains(&format!("clip '{}/{stem}.mp4'", layout.videos)),
                "{}",
                common::cli::text(&failed)
            );
        },
    );
}
