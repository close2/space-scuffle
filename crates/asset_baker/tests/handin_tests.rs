//! Clips and start pictures handed in by an outside generator (`docs/media/README.md`): the
//! `import-handin` checks, the `external_downloaded` and `external_pin_downloaded` ledger lines,
//! and the path of a recorded clip through `review`, `install-clip`, `bake-unit-videos` and
//! `audit-media --strict` with the `ExternalVeo` provenance origin. Hand-in v2 (`import-handin
//! --media`, plan `2026-12-09-grey-backdrop-ml-matting` WP-H1) is checked here against a
//! media checkout built in a temporary directory; its end-to-end path with real plates is in
//! `plates_tests.rs` (T-V1). `record-external-spend`, which records an outside driver's paid
//! starts from its spend log, is checked here through the CLI against the shipped budget; its
//! rules are proved in `ledger_tests.rs`.
//!
//! # Fixtures
//! Every hand-in is built in a temporary directory. Its clips are real H.264 MP4s with an AAC
//! track, made by the real FFmpeg from its `smptehdbars` and `testsrc2` patterns at the request's
//! format (1280×720, 24 fps, 4 s), and its pictures are written by the test; they are test fixtures only and never
//! reach `assets/` (charter §1.2). The catalog, the media style and the request settings are the
//! shipped ones, copied into a temporary bundle; the identity is chosen by what it publishes,
//! never by name.

#![allow(
    clippy::doc_markdown,
    clippy::expect_used,
    clippy::panic,
    clippy::unwrap_used
)]

mod common;

use asset_baker::budget::BudgetConfig;
use asset_baker::handin::{import_handin, HandinContext, HandinError, HandinImport, HandinKind};
use asset_baker::handin_pin::PinRequests;
use asset_baker::ledger::{read_ledger, sha256_hex, Ledger, LedgerEvent, LedgerHistory};
use asset_baker::manifest::SliceKey;
use asset_baker::veo_client::{VeoRequestSettings, VEO_REQUEST_FILE};
use asset_baker::MediaStyle;
use common::cli::{baker_with_assets, combat_unit, shipped_assets, text, write_picture};
use serde_json::{json, Value};
use sim_types::AnimState;
use std::path::{Path, PathBuf};
use std::process::Command;

/// The FFmpeg executable the baker runs.
const FFMPEG: &str = "/usr/bin/ffmpeg";

/// The attempt id of every fixture clip.
const STEM: &str = "a1b2c3d4";

/// The catalog data a hand-in is checked against, loaded from a bundle.
struct Data {
    catalog: sim_core::UnitCatalog,
    style: MediaStyle,
    request: VeoRequestSettings,
    keyframes: PathBuf,
}

/// A temporary asset bundle with the shipped catalog and media data, empty `textures`,
/// `videos` and `ai_keyframes`, a ledger path and a hand-in root.
struct Bundle {
    dir: tempfile::TempDir,
    slug: String,
}

impl Bundle {
    /// A bundle; with `pin`, the identity's installed 1280×720 pin.
    fn new(pin: bool) -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        for sub in ["catalog", "media"] {
            std::fs::create_dir_all(dir.path().join(sub)).expect("bundle dir");
            for entry in std::fs::read_dir(shipped_assets().join(sub)).expect("shipped dir") {
                let entry = entry.expect("entry");
                std::fs::copy(entry.path(), dir.path().join(sub).join(entry.file_name()))
                    .expect("copy data file");
            }
        }
        // The bundle ships none of the shipped atlases, so it carries no interim placeholder
        // list: the strict audit would rightly refuse its listed but missing entries (plan
        // 2026-12-15-swarm-playable D-3).
        std::fs::remove_file(
            dir.path()
                .join(asset_baker::placeholders::PLACEHOLDER_LIST_FILE),
        )
        .expect("the copied placeholder list");
        for sub in ["textures", "videos", "ai_keyframes"] {
            std::fs::create_dir_all(dir.path().join(sub)).expect("bundle dir");
        }
        let bundle = Self {
            slug: combat_unit(&common::cli::shipped_catalog()),
            dir,
        };
        if pin {
            write_picture(&bundle.pin_path(), 1280, 720);
        }
        bundle
    }

    fn root(&self) -> &Path {
        self.dir.path()
    }

    fn ledger(&self) -> PathBuf {
        self.root().join("ledger.jsonl")
    }

    fn pin_path(&self) -> PathBuf {
        self.root()
            .join("ai_keyframes")
            .join(format!("{}_idle.png", self.slug))
    }

    fn pin_sha(&self) -> Option<String> {
        std::fs::read(self.pin_path()).ok().map(|b| sha256_hex(&b))
    }

    fn data(&self) -> Data {
        let catalog = asset_baker::load_catalogs(self.root())
            .expect("catalogs")
            .units;
        Data {
            style: MediaStyle::load_for_catalog(self.root(), &catalog).expect("style"),
            request: VeoRequestSettings::load(&self.root().join(VEO_REQUEST_FILE))
                .expect("request settings"),
            keyframes: self.root().join("ai_keyframes"),
            catalog,
        }
    }

    fn folder(&self, state: &str) -> PathBuf {
        let dir = self.root().join("handin").join(&self.slug).join(state);
        std::fs::create_dir_all(&dir).expect("hand-in dir");
        dir
    }

    /// Imports the hand-in folder `dir` through the library, with `requests` if given.
    fn import(
        &self,
        dir: &Path,
        requests: Option<&PinRequests>,
    ) -> Result<HandinImport, HandinError> {
        let data = self.data();
        let context = HandinContext {
            catalog: &data.catalog,
            style: &data.style,
            request: &data.request,
            keyframes_dir: &data.keyframes,
            ffprobe: Path::new("/usr/bin/ffprobe"),
            ffmpeg: Path::new(FFMPEG),
            pin_requests: requests,
        };
        let records = read_ledger(&self.ledger()).expect("ledger");
        let mut ledger = Ledger::open(&self.ledger(), "test-run".into()).expect("open ledger");
        import_handin(&context, &records, &mut ledger, dir, None)
    }

    fn ledger_lines(&self) -> Vec<Value> {
        std::fs::read_to_string(self.ledger())
            .unwrap_or_default()
            .lines()
            .map(|line| serde_json::from_str(line).expect("json line"))
            .collect()
    }

    fn baker(&self) -> Command {
        baker_with_assets(self.root())
    }
}

/// Length of every fixture clip, in seconds: the hand-in format's 4 s.
const CLIP_SECONDS: u32 = 4;

/// Writes a real H.264 clip of `size` (`WxH`) at 24 fps and [`CLIP_SECONDS`] to `path`, with an
/// AAC track unless `silent`. Its picture is FFmpeg's still `smptehdbars` pattern tinted by `hue` degrees,
/// so that the bake's seam repair of a looping state measures no zoom.
fn make_clip(path: &Path, size: &str, hue: u32, silent: bool) {
    make_pattern_clip(
        path,
        &format!("smptehdbars=s={size}:r=24:d={CLIP_SECONDS},hue=h={hue}"),
        silent,
    );
}

/// Writes a real H.264 clip of the FFmpeg source `pattern` (which lasts [`CLIP_SECONDS`]) to
/// `path`, with an AAC track of silence unless `silent`.
///
/// The silence is a source of exactly [`CLIP_SECONDS`] (`anullsrc`'s `d`), so both streams end
/// by themselves. `-shortest` is not used: FFmpeg cuts the longer stream only within its
/// `-shortest_buf_duration` buffering, so where the cut falls depends on how far the video
/// encoder lags the endless audio source, which depends on the load. Under a loaded gate it gave
/// a 4.48 s fixture, which the hand-in check correctly refused
/// (`fixture_clips_end_both_streams_at_their_length_under_load`).
fn make_pattern_clip(path: &Path, pattern: &str, silent: bool) {
    assert!(
        Path::new(FFMPEG).is_file(),
        "/usr/bin/ffmpeg is missing: video tests cannot run and must not be skipped"
    );
    let mut command = Command::new(FFMPEG);
    command
        .args(["-v", "error", "-y", "-f", "lavfi", "-i"])
        .arg(pattern);
    if !silent {
        command.args(["-f", "lavfi", "-i"]);
        command.arg(format!("anullsrc=r=48000:cl=stereo:d={CLIP_SECONDS}"));
        command.args(["-c:a", "aac"]);
    }
    let output = command
        .args([
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-pix_fmt",
            "yuv420p",
        ])
        .arg(path)
        .output()
        .expect("run ffmpeg");
    assert!(
        output.status.success(),
        "ffmpeg could not make a fixture clip: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// Each stream's duration in seconds, as `ffprobe` reports it, by codec type.
fn stream_durations(clip: &Path) -> Vec<(String, String)> {
    let output = Command::new("/usr/bin/ffprobe")
        .args(["-v", "error", "-show_entries", "stream=codec_type,duration"])
        .args(["-of", "csv=p=0"])
        .arg(clip)
        .output()
        .expect("run ffprobe");
    assert!(
        output.status.success(),
        "ffprobe failed on {}",
        clip.display()
    );
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| line.split_once(','))
        .map(|(kind, seconds)| (kind.to_string(), seconds.to_string()))
        .collect()
}

#[test]
fn fixture_clips_end_both_streams_at_their_length_under_load() {
    // Sixteen fixtures made at once load the machine as a busy gate does; every one must have
    // a video and an audio stream of exactly CLIP_SECONDS, whatever the encoders' timing.
    let dir = tempfile::tempdir().expect("tempdir");
    let clips: Vec<PathBuf> = (0..16)
        .map(|k| dir.path().join(format!("load{k}.mp4")))
        .collect();
    std::thread::scope(|scope| {
        for (k, clip) in clips.iter().enumerate() {
            scope.spawn(move || {
                make_clip(
                    clip,
                    "1280x720",
                    10 * u32::try_from(k).expect("invariant: k is below 16"),
                    false,
                );
            });
        }
    });
    let exact = format!("{CLIP_SECONDS}.000000");
    for clip in &clips {
        assert_eq!(
            stream_durations(clip),
            vec![
                ("video".to_string(), exact.clone()),
                ("audio".to_string(), exact.clone())
            ],
            "{}",
            clip.display()
        );
    }
}

/// Runs FFmpeg with `args` and asserts that it succeeded.
fn ffmpeg(args: &[&str]) {
    let output = Command::new(FFMPEG)
        .args(["-v", "error", "-y"])
        .args(args)
        .output()
        .expect("run ffmpeg");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// The texts the catalog would send for the bundle identity's `state`.
fn requested(bundle: &Bundle, state: AnimState) -> (String, Option<String>) {
    let data = bundle.data();
    let context = HandinContext {
        catalog: &data.catalog,
        style: &data.style,
        request: &data.request,
        keyframes_dir: &data.keyframes,
        ffprobe: Path::new("/usr/bin/ffprobe"),
        ffmpeg: Path::new(FFMPEG),
        pin_requests: None,
    };
    let texts = context
        .requested_texts(&bundle.slug, state)
        .expect("requested texts");
    (texts.prompt, texts.negative_prompt)
}

/// Writes the clip hand-in of `state` with a real clip of tint `hue`: one rejected attempt
/// without a file, then the proposed one. `edit` changes the record before it is written.
fn clip_handin(
    bundle: &Bundle,
    state: AnimState,
    hue: u32,
    edit: impl FnOnce(&mut Value),
) -> PathBuf {
    let stem = format!("{state:?}").to_lowercase();
    let dir = bundle.folder(&stem);
    let clip = dir.join(format!("{STEM}.mp4"));
    make_clip(&clip, "1280x720", hue, false);
    let (prompt, negative) = requested(bundle, state);
    let pin = bundle.pin_sha();
    let mut record = json!({
        "format_version": 1,
        "slug": bundle.slug,
        "state": stem,
        "request_id": "C-001",
        "generator": {
            "environment": "Vertex AI",
            "agent": "an outside test agent",
            "cost_to_this_project_usd": 0
        },
        "attempts": [
            {
                "operation_stem": "rejected1",
                "operation": null,
                "date_utc": "2026-11-29T10:00:00Z",
                "model": "veo-3.1-fast-generate-001",
                "prompt": prompt,
                "prompt_sha256": sha256_hex(prompt.as_bytes()),
                "negative_prompt": negative,
                "start_image_sha256": pin,
                "last_frame_sha256": pin,
                "parameters": { "aspectRatio": "16:9", "durationSeconds": 4, "sampleCount": 1, "seed": 6 },
                "file_sha256": null,
                "file_committed": false,
                "verdict": "rejected",
                "reason": "criterion 4: the camera pushes in"
            },
            {
                "operation_stem": STEM,
                "operation": format!("projects/p/locations/l/operations/{STEM}"),
                "date_utc": "2026-11-29T10:15:00Z",
                "model": "veo-3.1-fast-generate-001",
                "prompt": prompt,
                "prompt_sha256": sha256_hex(prompt.as_bytes()),
                "negative_prompt": negative,
                "start_image_sha256": pin,
                "last_frame_sha256": pin,
                "parameters": { "aspectRatio": "16:9", "durationSeconds": 4, "sampleCount": 1, "seed": 7 },
                "file_sha256": sha256_hex(&std::fs::read(&clip).expect("clip")),
                "file_committed": true,
                "verdict": "proposed",
                "reason": "meets criteria 1 to 9"
            }
        ],
        "notes": "C-001"
    });
    edit(&mut record);
    std::fs::write(
        dir.join("handin.json"),
        serde_json::to_vec_pretty(&record).expect("json"),
    )
    .expect("handin.json");
    dir
}

/// The proposed attempt of a clip record.
fn proposed(record: &mut Value) -> &mut Value {
    &mut record["attempts"][1]
}

/// Asserts that importing `dir` fails with an error `matches` accepts, and writes nothing.
fn assert_refused(bundle: &Bundle, dir: &Path, matches: impl Fn(&HandinError) -> bool) {
    let before = bundle.ledger_lines().len();
    match bundle.import(dir, None) {
        Ok(imported) => panic!("the hand-in was imported: {imported:?}"),
        Err(error) => assert!(matches(&error), "unexpected refusal: {error:?}"),
    }
    assert_eq!(
        bundle.ledger_lines().len(),
        before,
        "a refusal writes no ledger line"
    );
}

// --- A good hand-in goes all the way ----------------------------------------------------------

/// Imports the clip hand-in of `state` (tint `hue`) through the CLI, checks its ledger line, and
/// installs the clip with `install-clip`.
fn import_and_install(bundle: &Bundle, state: AnimState, hue: u32) {
    let slug = bundle.slug.clone();
    let stem = format!("{state:?}").to_lowercase();
    let dir = clip_handin(bundle, state, hue, |_| {});
    let imported = bundle
        .baker()
        .arg("import-handin")
        .arg(&dir)
        .arg("--ledger")
        .arg(bundle.ledger())
        .output()
        .expect("run baker");
    assert!(imported.status.success(), "{}", text(&imported));
    assert!(
        String::from_utf8_lossy(&imported.stdout).contains("no cost to the budget"),
        "{}",
        text(&imported)
    );
    let line = bundle.ledger_lines().pop().expect("a line");
    assert_eq!(line["event"], "external_downloaded");
    assert_eq!(line["state"], stem.as_str());
    assert_eq!(line["cost_usd_cents"], 0);
    assert_eq!(line["seed"], 7);
    assert_eq!(line["prompt_variant"], Value::Null);
    let installed = bundle
        .baker()
        .args(["install-clip", "--unit", &slug, "--state", &stem, "--clip"])
        .arg(dir.join(format!("{STEM}.mp4")))
        .arg("--ledger")
        .arg(bundle.ledger())
        .arg("--videos-dir")
        .arg(bundle.root().join("videos"))
        .output()
        .expect("run baker");
    assert!(installed.status.success(), "{}", text(&installed));
}

/// Makes the bundle's opaque-route style generation (`media_style.ron` `routes`) its current
/// one and returns its id: the hand-in fixtures are opaque test patterns, and a clip asked on a
/// generation of another route may not be baked opaque.
fn make_opaque_generation_current(bundle: &Bundle) -> String {
    let style = bundle.data().style;
    let opaque = style
        .routes
        .iter()
        .find(|(_, route)| **route == asset_baker::plates::AlphaRoute::Opaque)
        .map(|(id, _)| id.clone())
        .expect("the shipped routes have an opaque generation");
    let path = bundle.root().join(asset_baker::prompts::MEDIA_STYLE_FILE);
    let text = std::fs::read_to_string(&path).expect("style");
    let current = format!("current: \"{}\"", style.style.current().id);
    assert!(
        text.contains(&current),
        "the style names its current generation"
    );
    std::fs::write(
        &path,
        text.replacen(&current, &format!("current: \"{opaque}\""), 1),
    )
    .expect("write style");
    opaque
}

#[test]
#[allow(clippy::too_many_lines)]
fn a_good_handin_imports_installs_bakes_and_audits_verified() {
    let bundle = Bundle::new(true);
    let opaque = make_opaque_generation_current(&bundle);
    let slug = bundle.slug.clone();
    let states = [
        (AnimState::Idle, 0),
        (AnimState::Walk, 120),
        (AnimState::Attack, 240),
    ];
    for (state, hue) in states {
        import_and_install(&bundle, state, hue);
    }
    let videos = bundle.root().join("videos");
    let clip = |stem: &str| videos.join(format!("{slug}_{stem}.mp4"));
    // The hand-in fixtures are not shot on the matte key: the bundle declares the unit Opaque.
    common::cli::declare_opaque(bundle.root(), &[&slug]);
    let baked = bundle
        .baker()
        .args(["bake-unit-videos", "--unit", &slug, "--idle"])
        .arg(clip("idle"))
        .arg("--walk")
        .arg(clip("walk"))
        .arg("--attack")
        .arg(clip("attack"))
        .arg("--output-dir")
        .arg(bundle.root().join("textures"))
        .arg("--videos-dir")
        .arg(&videos)
        .arg("--ledger")
        .arg(bundle.ledger())
        .args(["--size", "32", "--fps", "5"])
        .output()
        .expect("run baker");
    assert!(baked.status.success(), "{}", text(&baked));
    let provenance = std::fs::read_to_string(
        bundle
            .root()
            .join("textures")
            .join(format!("{slug}.provenance.ron")),
    )
    .expect("provenance");
    assert_eq!(provenance.matches("ExternalVeo").count(), 3, "{provenance}");

    let required = bundle.root().join("required.ron");
    std::fs::write(
        &required,
        format!("(format_version: 1, identities: [(slug: \"{slug}\", tier: Required)])"),
    )
    .expect("required set");
    let audit = |ledger: bool, report: &str| {
        let mut command = bundle.baker();
        command
            .args(["audit-media", "--strict", "--required-set"])
            .arg(&required)
            .arg("--report")
            .arg(bundle.root().join(report));
        if ledger {
            command.arg("--ledger").arg(bundle.ledger());
        }
        command.output().expect("run baker")
    };
    let verified = audit(true, "report.json");
    assert!(verified.status.success(), "{}", text(&verified));
    assert!(
        String::from_utf8_lossy(&verified.stdout).contains("1 of 1 verified"),
        "{}",
        text(&verified)
    );
    let without_ledger = audit(false, "report-no-ledger.json");
    assert!(
        !without_ledger.status.success(),
        "an external origin is verified only against the ledger: {}",
        text(&without_ledger)
    );

    // Opaque states of clips asked on a generation whose route is Plates are refused (D-6).
    let style_path = bundle.root().join(asset_baker::prompts::MEDIA_STYLE_FILE);
    let style_text = std::fs::read_to_string(&style_path).expect("style");
    let route = format!("\"{opaque}\": Opaque,");
    assert!(style_text.contains(&route), "the routes are one line each");
    std::fs::write(
        &style_path,
        style_text.replacen(&route, &format!("\"{opaque}\": Plates,"), 1),
    )
    .expect("write style");
    let rerouted = audit(true, "report-rerouted.json");
    assert!(!rerouted.status.success(), "{}", text(&rerouted));
    assert!(
        String::from_utf8_lossy(&rerouted.stdout).contains("alpha route"),
        "{}",
        text(&rerouted)
    );
    std::fs::write(&style_path, style_text).expect("restore style");

    // An origin that no longer says what its ledger line says is not verified.
    let provenance_path = bundle
        .root()
        .join("textures")
        .join(format!("{slug}.provenance.ron"));
    let edited = provenance.replacen("an outside test agent", "another generator", 1);
    assert_ne!(edited, provenance, "the record names its generator");
    std::fs::write(&provenance_path, edited).expect("edit provenance");
    let tampered = audit(true, "report-tampered.json");
    assert!(!tampered.status.success(), "{}", text(&tampered));
    assert!(
        String::from_utf8_lossy(&tampered.stdout).contains("the origin differs"),
        "{}",
        text(&tampered)
    );
}

#[test]
fn importing_a_handin_spends_nothing_against_the_budget() {
    let bundle = Bundle::new(true);
    let committed =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/evidence/veo/ledger.jsonl");
    std::fs::copy(&committed, bundle.ledger()).expect("copy the committed ledger");
    let budget = BudgetConfig::load(&bundle.root().join("media/veo_budget.ron")).expect("budget");
    let spent = || {
        budget
            .spent_cents(&LedgerHistory::load(&bundle.ledger()).expect("history"))
            .expect("priced")
    };
    let before = spent();
    let starts = |b: &Bundle| {
        b.ledger_lines()
            .iter()
            .filter(|line| {
                line["event"]
                    .as_str()
                    .is_some_and(|e| e.ends_with("started"))
            })
            .count()
    };
    let starts_before = starts(&bundle);
    let dir = clip_handin(&bundle, AnimState::Idle, 30, |_| {});
    bundle.import(&dir, None).expect("imported");
    assert_eq!(spent(), before, "an outside generation is not charged");
    assert_eq!(
        starts(&bundle),
        starts_before,
        "no start request is written"
    );
    let history = LedgerHistory::load(&bundle.ledger()).expect("history");
    let clip = history.clip(&bundle.slug, AnimState::Idle).expect("clip");
    assert!(
        clip.downloaded.is_some(),
        "the clip awaits review, so no run pays for it again"
    );
}

// --- Every refusal is typed and writes nothing -----------------------------------------------

#[test]
fn a_hash_mismatch_is_refused() {
    let bundle = Bundle::new(true);
    let dir = clip_handin(&bundle, AnimState::Idle, 0, |record| {
        proposed(record)["file_sha256"] = json!("0".repeat(64));
    });
    assert_refused(&bundle, &dir, |error| {
        matches!(error, HandinError::HashMismatch { .. })
    });
}

#[test]
fn a_missing_file_is_refused() {
    let bundle = Bundle::new(true);
    let dir = clip_handin(&bundle, AnimState::Idle, 0, |_| {});
    std::fs::remove_file(dir.join(format!("{STEM}.mp4"))).expect("remove clip");
    assert_refused(&bundle, &dir, |error| {
        matches!(error, HandinError::FileMissing { .. })
    });
}

#[test]
fn a_prompt_that_is_not_the_catalogs_is_refused() {
    let bundle = Bundle::new(true);
    let dir = clip_handin(&bundle, AnimState::Idle, 0, |record| {
        let prompt = format!(
            "{} Extra words.",
            proposed(record)["prompt"].as_str().unwrap()
        );
        proposed(record)["prompt_sha256"] = json!(sha256_hex(prompt.as_bytes()));
        proposed(record)["prompt"] = json!(prompt);
    });
    assert_refused(&bundle, &dir, |error| {
        matches!(error, HandinError::PromptMismatch { what: "prompt", .. })
    });

    let dir = clip_handin(&bundle, AnimState::Idle, 0, |record| {
        proposed(record)["prompt_sha256"] = json!(sha256_hex(b"another text"));
    });
    assert_refused(&bundle, &dir, |error| {
        matches!(error, HandinError::PromptShaInconsistent { .. })
    });

    let dir = clip_handin(&bundle, AnimState::Idle, 0, |record| {
        proposed(record)["negative_prompt"] = json!("people");
    });
    assert_refused(&bundle, &dir, |error| {
        matches!(
            error,
            HandinError::PromptMismatch {
                what: "negative prompt",
                ..
            }
        )
    });
}

/// The texts the catalog sends for the bundle identity's `state` on every registered style
/// generation, newest first: `(generation id, prompt, negative prompt)`.
fn requested_on_every_generation(
    bundle: &Bundle,
    state: AnimState,
) -> Vec<(String, String, Option<String>)> {
    let data = bundle.data();
    let context = HandinContext {
        catalog: &data.catalog,
        style: &data.style,
        request: &data.request,
        keyframes_dir: &data.keyframes,
        ffprobe: Path::new("/usr/bin/ffprobe"),
        ffmpeg: Path::new(FFMPEG),
        pin_requests: None,
    };
    data.style
        .style
        .newest_first()
        .into_iter()
        .map(|generation| {
            let texts = context
                .requested_texts_on(&bundle.slug, state, generation)
                .expect("requested texts");
            (
                generation.id.to_string(),
                texts.prompt,
                texts.negative_prompt,
            )
        })
        .collect()
}

/// Sets the proposed attempt's texts to `prompt` and `negative`.
fn send_texts(record: &mut Value, prompt: &str, negative: Option<&str>) {
    proposed(record)["prompt"] = json!(prompt);
    proposed(record)["prompt_sha256"] = json!(sha256_hex(prompt.as_bytes()));
    proposed(record)["negative_prompt"] = json!(negative);
}

#[test]
fn a_handin_on_any_registered_style_generation_imports_and_records_it() {
    // Plan 2026-12-03-swarm-media A1.3: the request documents keep the older generation, so a
    // hand-in composed on it imports unchanged, as one on the current generation does.
    let bundle = Bundle::new(true);
    let generations = requested_on_every_generation(&bundle, AnimState::Idle);
    assert!(
        generations.len() >= 2,
        "the shipped style registers an older generation and the current one"
    );
    for (k, (id, prompt, negative)) in generations.iter().enumerate() {
        let hue = 20 * u32::try_from(k + 1).expect("invariant: few generations");
        let dir = clip_handin(&bundle, AnimState::Idle, hue, |record| {
            send_texts(record, prompt, negative.as_deref());
        });
        let imported = bundle.import(&dir, None).expect("the hand-in imports");
        assert_eq!(imported.prompt_variant, None);
        let line = bundle.ledger_lines().pop().expect("a line");
        assert_eq!(line["event"], "external_downloaded");
        assert_eq!(line["style_version"], json!(id), "generation {id}");
    }
}

#[test]
fn a_handin_that_matches_no_style_generation_is_refused() {
    let bundle = Bundle::new(true);
    let generations = requested_on_every_generation(&bundle, AnimState::Idle);
    let (newest, older) = (&generations[0], &generations[1]);
    // One generation's prompt with another's negative prompt matches none.
    let dir = clip_handin(&bundle, AnimState::Idle, 0, |record| {
        send_texts(record, &older.1, newest.2.as_deref());
    });
    assert_refused(&bundle, &dir, |error| {
        matches!(error, HandinError::PromptMismatch { .. })
    });
    // A named generation is the only one tried.
    let dir = clip_handin(&bundle, AnimState::Idle, 0, |record| {
        send_texts(record, &older.1, older.2.as_deref());
        proposed(record)["style_version"] = json!(newest.0);
    });
    assert_refused(&bundle, &dir, |error| {
        matches!(error, HandinError::PromptMismatch { what: "prompt", .. })
    });
    // An unregistered generation is named as such.
    let dir = clip_handin(&bundle, AnimState::Idle, 0, |record| {
        proposed(record)["style_version"] = json!("no-such-generation");
    });
    assert_refused(&bundle, &dir, |error| {
        matches!(error, HandinError::UnknownStyleVersion { .. })
    });
    // Naming the generation the texts were composed on imports and records it.
    let dir = clip_handin(&bundle, AnimState::Idle, 0, |record| {
        send_texts(record, &older.1, older.2.as_deref());
        proposed(record)["style_version"] = json!(older.0);
    });
    bundle
        .import(&dir, None)
        .expect("the named generation matches");
    let line = bundle.ledger_lines().pop().expect("a line");
    assert_eq!(line["style_version"], json!(older.0));
}

#[test]
fn a_wrong_resolution_or_a_silent_clip_is_refused() {
    let bundle = Bundle::new(true);
    let dir = clip_handin(&bundle, AnimState::Idle, 0, |_| {});
    let clip = dir.join(format!("{STEM}.mp4"));
    make_clip(&clip, "640x360", 0, false);
    let sha = sha256_hex(&std::fs::read(&clip).expect("clip"));
    let rewrite = |sha: &str| {
        let path = dir.join("handin.json");
        let mut record: Value =
            serde_json::from_slice(&std::fs::read(&path).expect("record")).expect("json");
        proposed(&mut record)["file_sha256"] = json!(sha);
        std::fs::write(&path, serde_json::to_vec(&record).expect("json")).expect("write");
    };
    rewrite(&sha);
    assert_refused(
        &bundle,
        &dir,
        |error| matches!(error, HandinError::FormatMismatch { reason, .. } if reason.contains("640x360")),
    );

    make_clip(&clip, "1280x720", 0, true);
    rewrite(&sha256_hex(&std::fs::read(&clip).expect("clip")));
    assert_refused(
        &bundle,
        &dir,
        |error| matches!(error, HandinError::FormatMismatch { reason, .. } if reason.contains("no sound track")),
    );
}

#[test]
fn a_start_picture_other_than_the_pin_a_cost_or_a_wrong_folder_is_refused() {
    let bundle = Bundle::new(true);
    let dir = clip_handin(&bundle, AnimState::Walk, 0, |record| {
        proposed(record)["start_image_sha256"] = json!("1".repeat(64));
    });
    assert_refused(&bundle, &dir, |error| {
        matches!(
            error,
            HandinError::PictureMismatch {
                what: "start picture",
                ..
            }
        )
    });
    let dir = clip_handin(&bundle, AnimState::Walk, 0, |record| {
        record["generator"]["cost_to_this_project_usd"] = json!(0.4);
    });
    assert_refused(&bundle, &dir, |error| {
        matches!(error, HandinError::NotFree { .. })
    });
    let dir = clip_handin(&bundle, AnimState::Walk, 0, |record| {
        record["state"] = json!("idle");
    });
    assert_refused(&bundle, &dir, |error| {
        matches!(error, HandinError::WrongFolder { .. })
    });
}

#[test]
fn the_same_bytes_are_not_recorded_twice() {
    let bundle = Bundle::new(true);
    let dir = clip_handin(&bundle, AnimState::Idle, 0, |_| {});
    bundle.import(&dir, None).expect("first import");
    assert_refused(&bundle, &dir, |error| {
        matches!(error, HandinError::AlreadyRecorded { .. })
    });
}

// --- A documented prompt variant -------------------------------------------------------------

#[test]
fn a_documented_prompt_variant_is_recorded_and_review_shows_it() {
    let bundle = Bundle::new(true);
    let reason = "the catalog text made the service filter every attempt; dropped one clause";
    let dir = clip_handin(&bundle, AnimState::Attack, 200, |record| {
        let prompt = proposed(record)["prompt"]
            .as_str()
            .unwrap()
            .replacen(' ', "  ", 1);
        proposed(record)["prompt_sha256"] = json!(sha256_hex(prompt.as_bytes()));
        proposed(record)["prompt"] = json!(prompt);
        proposed(record)["prompt_variant"] = json!(reason);
    });
    let imported = bundle.import(&dir, None).expect("a variant is imported");
    assert_eq!(imported.prompt_variant.as_deref(), Some(reason));
    let line = bundle.ledger_lines().pop().expect("line");
    assert_eq!(line["prompt_variant"], reason);
    assert!(line["prompt"].as_str().unwrap().contains("  "), "{line}");
    assert_ne!(
        line["prompt_sha256"].as_str().unwrap(),
        sha256_hex(requested(&bundle, AnimState::Attack).0.as_bytes())
    );

    let reviewed = bundle
        .baker()
        .args(["review", "--unit", &bundle.slug, "--videos-dir"])
        .arg(bundle.root().join("videos"))
        .arg("--ledger")
        .arg(bundle.ledger())
        .arg("--sheets-dir")
        .arg(bundle.root().join("sheets"))
        .arg("--evidence-dir")
        .arg(bundle.root().join("evidence"))
        .output()
        .expect("run baker");
    assert!(reviewed.status.success(), "{}", text(&reviewed));
    let out = String::from_utf8_lossy(&reviewed.stdout);
    assert!(
        out.contains(&format!("PROMPT VARIANT: {reason}")),
        "{}",
        text(&reviewed)
    );
    assert!(out.contains("outside generation"), "{}", text(&reviewed));
}

// --- Start pictures --------------------------------------------------------------------------

/// The image prompt of the fixture request list.
const IMAGE_PROMPT: &str = "A single test subject, one still picture in 16:9.";

/// Writes a request list with the bundle identity's pin and returns it loaded.
fn requests(bundle: &Bundle) -> PinRequests {
    let path = bundle.root().join("requests.json");
    let list = json!({
        "format_version": 1,
        "requests": [
            { "kind": "pin", "id": "P-01", "slug": bundle.slug, "image_prompt": IMAGE_PROMPT,
              "image_prompt_sha256": sha256_hex(IMAGE_PROMPT.as_bytes()) },
            { "kind": "clip", "id": "C-001", "slug": bundle.slug }
        ]
    });
    std::fs::write(&path, serde_json::to_vec(&list).expect("json")).expect("requests");
    PinRequests::load(&path).expect("request list")
}

/// Writes an image-model pin hand-in: a 1344×768 original, scaled and centre-cropped to
/// 1280×720 by FFmpeg. `edit` changes the record before it is written.
fn image_pin_handin(bundle: &Bundle, edit: impl FnOnce(&mut Value, &Path)) -> PathBuf {
    let dir = bundle.folder("pin");
    let original = dir.join(format!("{}_idle.original.png", bundle.slug));
    let pin = dir.join(format!("{}_idle.png", bundle.slug));
    let original_bytes = write_picture(&original, 1344, 768);
    let transform = "scale=1280:720:force_original_aspect_ratio=increase,crop=1280:720";
    ffmpeg(&[
        "-i",
        original.to_str().unwrap(),
        "-vf",
        transform,
        pin.to_str().unwrap(),
    ]);
    let mut record = json!({
        "format_version": 1,
        "slug": bundle.slug,
        "state": "pin",
        "request_id": "P-01",
        "generator": { "environment": "AI Studio", "agent": "an outside test agent", "cost_to_this_project_usd": 0 },
        "attempts": [{
            "attempt_id": "img-01",
            "method": "image_model",
            "date_utc": "2026-11-29T09:00:00Z",
            "model": "gemini-3.1-flash-image",
            "prompt": IMAGE_PROMPT,
            "prompt_sha256": sha256_hex(IMAGE_PROMPT.as_bytes()),
            "negative_prompt": null,
            "parameters": { "aspect_ratio": "16:9", "seed": 3 },
            "operation": null,
            "original_file_sha256": sha256_hex(&original_bytes),
            "original_size": "1344x768",
            "transform": format!("ffmpeg -i original.png -vf {transform} pin.png"),
            "pin_sha256": sha256_hex(&std::fs::read(&pin).expect("pin")),
            "file_committed": true,
            "verdict": "proposed",
            "reason": "meets 4.4"
        }],
        "notes": "P-01"
    });
    edit(&mut record, &pin);
    std::fs::write(
        dir.join("handin.json"),
        serde_json::to_vec_pretty(&record).expect("json"),
    )
    .expect("handin.json");
    dir
}

#[test]
fn an_image_model_pin_is_recorded_with_both_hashes_and_installed() {
    let bundle = Bundle::new(false);
    let dir = image_pin_handin(&bundle, |_, _| {});
    let pin = dir.join(format!("{}_idle.png", bundle.slug));

    assert_refused(&bundle, &dir, |error| {
        matches!(error, HandinError::PinPromptUnverifiable { .. })
    });

    let install = |pin: &Path| {
        bundle
            .baker()
            .args(["install-pin", "--unit", &bundle.slug, "--pin"])
            .arg(pin)
            .arg("--ledger")
            .arg(bundle.ledger())
            .arg("--keyframes-dir")
            .arg(bundle.root().join("ai_keyframes"))
            .output()
            .expect("run baker")
    };
    let unrecorded = install(&pin);
    assert!(!unrecorded.status.success(), "{}", text(&unrecorded));
    assert!(
        !bundle.pin_path().exists(),
        "nothing unrecorded is installed"
    );

    let imported = bundle
        .import(&dir, Some(&requests(&bundle)))
        .expect("imported");
    assert_eq!(imported.sha256, sha256_hex(&std::fs::read(&pin).unwrap()));
    let records = read_ledger(&bundle.ledger()).expect("ledger");
    let LedgerEvent::ExternalPinDownloaded {
        original_sha256,
        original_width,
        transform,
        cost_usd_cents,
        sha256,
        ..
    } = &records.last().expect("line").event
    else {
        panic!("not a pin line: {records:?}");
    };
    let original = dir.join(format!("{}_idle.original.png", bundle.slug));
    assert_eq!(
        *original_sha256,
        sha256_hex(&std::fs::read(original).unwrap())
    );
    assert_eq!(*original_width, 1344);
    assert!(transform.as_deref().is_some_and(|t| t.contains("crop")));
    assert_eq!(*cost_usd_cents, 0);
    assert_eq!(*sha256, imported.sha256);

    let installed = install(&pin);
    assert!(installed.status.success(), "{}", text(&installed));
    assert_eq!(
        std::fs::read(bundle.pin_path()).unwrap(),
        std::fs::read(&pin).unwrap()
    );
}

#[test]
fn a_composited_pin_is_refused() {
    let bundle = Bundle::new(false);
    let dir = image_pin_handin(&bundle, |record, pin| {
        let mut picture = image::open(pin).expect("pin").to_rgb8();
        for x in 560..720 {
            for y in 280..440 {
                picture.put_pixel(x, y, image::Rgb([250, 250, 250]));
            }
        }
        picture.save(pin).expect("save composite");
        record["attempts"][0]["pin_sha256"] = json!(sha256_hex(&std::fs::read(pin).unwrap()));
    });
    let requests = requests(&bundle);
    let before = bundle.ledger_lines().len();
    let refused = bundle.import(&dir, Some(&requests));
    assert!(
        matches!(refused, Err(HandinError::PinNotDerived { .. })),
        "{refused:?}"
    );
    assert_eq!(bundle.ledger_lines().len(), before);
}

#[test]
fn a_veo_seed_pin_is_frame_zero_of_its_clip_with_the_catalogs_idle_prompt() {
    let bundle = Bundle::new(false);
    let dir = bundle.folder("pin");
    let seed = dir.join("seed0001.mp4");
    // A moving pattern, so that a later frame differs from frame 0.
    make_pattern_clip(
        &seed,
        &format!("testsrc2=s=1280x720:r=24:d={CLIP_SECONDS}"),
        false,
    );
    let pin = dir.join(format!("{}_idle.png", bundle.slug));
    ffmpeg(&[
        "-i",
        seed.to_str().unwrap(),
        "-frames:v",
        "1",
        pin.to_str().unwrap(),
    ]);
    let (prompt, negative) = requested(&bundle, AnimState::Idle);
    let record = |pin_sha: String| {
        json!({
            "format_version": 1, "slug": bundle.slug, "state": "pin",
            "generator": { "environment": "Vertex AI", "agent": "an outside test agent", "cost_to_this_project_usd": 0 },
            "attempts": [{
                "attempt_id": "seed-01", "method": "veo_seed", "date_utc": "2026-11-29T09:30:00Z",
                "model": "veo-3.1-fast-generate-001", "prompt": prompt,
                "prompt_sha256": sha256_hex(prompt.as_bytes()), "negative_prompt": negative,
                "parameters": { "seed": 11 }, "operation": "projects/p/operations/seed0001",
                "original_file_sha256": sha256_hex(&std::fs::read(&seed).unwrap()),
                "original_size": "1280x720",
                "transform": "ffmpeg -i seed0001.mp4 -frames:v 1 pin.png",
                "pin_sha256": pin_sha, "file_committed": true, "verdict": "proposed", "reason": "meets 4.4"
            }]
        })
    };
    let write = |value: Value| {
        std::fs::write(dir.join("handin.json"), serde_json::to_vec(&value).unwrap()).unwrap();
    };
    write(record(sha256_hex(&std::fs::read(&pin).unwrap())));
    let imported = bundle.import(&dir, None).expect("a seed pin imports");
    assert_eq!(imported.attempt_id, "seed-01");

    // Frame 2 s of the same clip is a real frame but not frame 0: refused.
    std::fs::remove_file(&pin).unwrap();
    ffmpeg(&[
        "-ss",
        "2",
        "-i",
        seed.to_str().unwrap(),
        "-frames:v",
        "1",
        pin.to_str().unwrap(),
    ]);
    write(record(sha256_hex(&std::fs::read(&pin).unwrap())));
    assert_refused(&bundle, &dir, |error| {
        matches!(error, HandinError::PinNotDerived { .. })
    });
}

// --- Hand-in v2: clips read from a media checkout ---------------------------------------------

use asset_baker::handin_media::{
    import_media_clip, MediaClipRequest, MediaHandinContext, MediaLayout,
};
use asset_baker::ledger::{ClipGenerator, LedgerRecord};
use std::fmt::Write as _;

/// A media checkout in a temporary directory, laid out as the media repository is for the
/// shipped current style generation, with the bundle's identity's clips.
struct Checkout {
    dir: tempfile::TempDir,
    generation: String,
    layout: MediaLayout,
    log: String,
    prompts: serde_json::Map<String, Value>,
}

impl Checkout {
    fn new(bundle: &Bundle) -> Self {
        let generation = bundle.data().style.style.current().id.to_string();
        let layout = MediaLayout::of(&generation);
        let dir = tempfile::tempdir().expect("tempdir");
        for sub in [&layout.videos, &layout.keyframes, "prompts"] {
            std::fs::create_dir_all(dir.path().join(sub)).expect("checkout dir");
        }
        Self {
            dir,
            generation,
            layout,
            log: String::new(),
            prompts: serde_json::Map::new(),
        }
    }

    fn root(&self) -> &Path {
        self.dir.path()
    }

    /// Adds clip `stem` of tint `hue` (silent when `silent`), its log entry naming `picture`
    /// (`start+end`, or `start` when `start_only`), a 2720×1530 keyframe `picture` unless it
    /// exists, and a prompt carrying the generation's sentence after `look`.
    fn add(
        &mut self,
        bundle: &Bundle,
        stem: &str,
        picture: &str,
        (hue, silent, start_only): (u32, bool, bool),
    ) {
        make_clip(
            &self
                .root()
                .join(&self.layout.videos)
                .join(format!("{stem}.mp4")),
            "1280x720",
            hue,
            silent,
        );
        let keyframe = self
            .root()
            .join(&self.layout.keyframes)
            .join(format!("{picture}.png"));
        if !keyframe.exists() {
            write_picture(&keyframe, 2720, 1530);
        }
        let roles = if start_only { "start" } else { "start+end" };
        writeln!(
            self.log,
            "{stem}.mp4 | Omni 1.2 Flash (Flow, Frames, 720p, 4s, x1) | grey/{picture}.png {roles} | 61s | a test clip"
        )
        .expect("writing to a String cannot fail");
        let sentence = bundle.data().style.style.current().text().to_string();
        self.prompts.insert(
            stem.to_string(),
            json!({ "frame": picture, "prompt": format!("The unit moves. {sentence}") }),
        );
        self.write();
    }

    fn write(&self) {
        std::fs::write(self.root().join(&self.layout.log), &self.log).expect("log");
        std::fs::write(
            self.root().join(&self.layout.prompts),
            serde_json::to_vec(&self.prompts).expect("prompts encode"),
        )
        .expect("prompts");
    }

    /// Hands in clip `stem` through the library with `agent`.
    fn import(
        &self,
        bundle: &Bundle,
        stem: &str,
        agent: &str,
    ) -> Result<HandinImport, HandinError> {
        let data = bundle.data();
        let context = MediaHandinContext {
            catalog: &data.catalog,
            style: &data.style,
            request: &data.request,
            ffprobe: Path::new("/usr/bin/ffprobe"),
        };
        let records = read_ledger(&bundle.ledger()).expect("ledger");
        let mut ledger = Ledger::open(&bundle.ledger(), "test-run".into()).expect("open ledger");
        import_media_clip(
            &context,
            &records,
            &mut ledger,
            &MediaClipRequest {
                checkout: self.root(),
                clip: stem,
                style_version: None,
                agent,
            },
        )
    }
}

/// The bundle identity's clip stem for media state word `word`.
fn stem(bundle: &Bundle, word: &str) -> String {
    format!("{}_{word}", bundle.slug)
}

#[test]
fn a_media_clip_is_recorded_where_it_lies_with_its_generator_keyframe_and_prompt() {
    let bundle = Bundle::new(false);
    let mut checkout = Checkout::new(&bundle);
    let idle = stem(&bundle, "idle");
    let attack = stem(&bundle, "attack");
    checkout.add(&bundle, &idle, &idle, (0, false, false));
    checkout.add(&bundle, &attack, &idle, (40, false, true));
    let imported = checkout
        .import(&bundle, &idle, "the owner's Flow pipeline")
        .expect("imports");
    assert_eq!(imported.attempt_id, idle);
    let keyframe = std::fs::read(
        checkout
            .root()
            .join(&checkout.layout.keyframes)
            .join(format!("{idle}.png")),
    )
    .expect("keyframe");
    let LedgerRecord { event, .. } = &imported.record;
    match event {
        LedgerEvent::ExternalDownloaded {
            model,
            generator_environment,
            generator_agent,
            generator,
            style_version,
            keyframe_sha256,
            last_frame_sha256,
            negative_prompt,
            prompt_variant,
            cost_usd_cents,
            path,
            handin,
            media,
            generated_utc,
            ..
        } => {
            assert_eq!(model, "Omni 1.2 Flash");
            assert_eq!(generator_environment, "Flow, Frames, 720p, 4s, x1");
            assert_eq!(generator_agent, "the owner's Flow pipeline");
            assert_eq!(*generator, ClipGenerator::Other);
            assert_eq!(style_version.as_deref(), Some(checkout.generation.as_str()));
            assert_eq!(
                keyframe_sha256.as_deref(),
                Some(sha256_hex(&keyframe).as_str())
            );
            assert_eq!(last_frame_sha256, keyframe_sha256);
            assert_eq!(*negative_prompt, None);
            assert_eq!(*prompt_variant, None);
            assert_eq!(*cost_usd_cents, 0);
            assert_eq!(generated_utc, "unrecorded");
            assert_eq!(*path, format!("{}/{idle}.mp4", checkout.layout.videos));
            assert_eq!(*handin, checkout.layout.log);
            let media = media.as_ref().expect("a media block");
            assert_eq!(media.clip, *path);
            assert_eq!(media.keyframe_size, Some((2720, 1530)));
            assert_eq!(media.prompts, checkout.layout.prompts);
            assert!(media.log_entry.starts_with(&format!("{idle}.mp4 | ")));
        }
        other => panic!("not an external_downloaded line: {other:?}"),
    }
    // An Attack starts on the Idle keyframe and, sent as the start picture only, has no end.
    let attacked = checkout
        .import(&bundle, &attack, "the owner's Flow pipeline")
        .expect("attack");
    match &attacked.record.event {
        LedgerEvent::ExternalDownloaded {
            keyframe_sha256,
            last_frame_sha256,
            ..
        } => {
            assert_eq!(
                keyframe_sha256.as_deref(),
                Some(sha256_hex(&keyframe).as_str())
            );
            assert_eq!(*last_frame_sha256, None);
        }
        other => panic!("not an external_downloaded line: {other:?}"),
    }
    // Nothing was copied into the bundle, and the import spent nothing.
    assert_eq!(
        std::fs::read_dir(bundle.root().join("videos"))
            .expect("videos")
            .count(),
        0
    );
    let history = LedgerHistory::load(&bundle.ledger()).expect("history");
    let budget = BudgetConfig::load(&bundle.root().join("media/veo_budget.ron")).expect("budget");
    assert_eq!(budget.spent_cents(&history).expect("spent"), 0);
    // The same bytes are never recorded twice.
    let again = checkout.import(&bundle, &idle, "the owner's Flow pipeline");
    assert!(
        matches!(again, Err(HandinError::AlreadyRecorded { .. })),
        "{again:?}"
    );
    assert_eq!(bundle.ledger_lines().len(), 2);
}

#[test]
fn a_media_clip_of_no_published_state_or_with_a_foreign_picture_is_refused() {
    let bundle = Bundle::new(false);
    let mut checkout = Checkout::new(&bundle);
    let idle = stem(&bundle, "idle");
    // `dam` is no state's word and never a shortening of `damaged` (plan
    // `2026-12-16-damaged-media-state.md` §5.4).
    let dam = stem(&bundle, "dam");
    checkout.add(&bundle, &dam, &idle, (0, false, false));
    let refused = checkout.import(&bundle, &dam, "agent");
    assert!(
        matches!(refused, Err(HandinError::MediaClipName { .. })),
        "{refused:?}"
    );
    // A unit publishes no Constructing state.
    let construct = stem(&bundle, "construct");
    checkout.add(&bundle, &construct, &idle, (0, false, false));
    let refused = checkout.import(&bundle, &construct, "agent");
    assert!(matches!(refused, Err(HandinError::Baker(_))), "{refused:?}");
    // A Walk may start on its own keyframe, an Attack not on the Walk's, and no clip on another
    // identity's.
    let walk = stem(&bundle, "walk");
    checkout.add(&bundle, &walk, &walk, (20, false, false));
    checkout
        .import(&bundle, &walk, "agent")
        .expect("a Walk on its own keyframe");
    let attack = stem(&bundle, "attack");
    checkout.add(&bundle, &attack, &walk, (40, false, true));
    let refused = checkout.import(&bundle, &attack, "agent");
    assert!(
        matches!(refused, Err(HandinError::MediaPictureForeign { .. })),
        "{refused:?}"
    );
    let other = common::cli::another_combat_unit(&common::cli::shipped_catalog(), &bundle.slug);
    let mut foreign = Checkout::new(&bundle);
    foreign.add(&bundle, &idle, &format!("{other}_idle"), (0, false, false));
    let refused = foreign.import(&bundle, &idle, "agent");
    assert!(
        matches!(refused, Err(HandinError::MediaPictureForeign { .. })),
        "{refused:?}"
    );
    assert_eq!(bundle.ledger_lines().len(), 1, "only the Walk was recorded");
}

#[test]
fn an_attack_may_start_and_end_on_its_own_keyframe_when_the_checkout_holds_it() {
    let bundle = Bundle::new(false);
    let mut checkout = Checkout::new(&bundle);
    let attack = stem(&bundle, "attack");
    checkout.add(&bundle, &attack, &attack, (40, false, false));
    let keyframe = checkout
        .root()
        .join(&checkout.layout.keyframes)
        .join(format!("{attack}.png"));
    let picture = std::fs::read(&keyframe).expect("keyframe");
    std::fs::remove_file(&keyframe).expect("remove keyframe");
    let refused = checkout.import(&bundle, &attack, "agent");
    assert!(
        matches!(refused, Err(HandinError::FileMissing { .. })),
        "{refused:?}"
    );
    std::fs::write(&keyframe, &picture).expect("keyframe");
    let imported = checkout.import(&bundle, &attack, "agent").expect("imports");
    let LedgerEvent::ExternalDownloaded {
        keyframe_sha256,
        last_frame_sha256,
        ..
    } = &imported.record.event
    else {
        panic!("not an external_downloaded line: {:?}", imported.record);
    };
    assert_eq!(*keyframe_sha256, Some(sha256_hex(&picture)));
    assert_eq!(last_frame_sha256, keyframe_sha256);
}

/// A sentence the current generation registers for clips of some state (`state_texts`) is
/// accepted for a clip of that state and refused for one of another state.
#[test]
fn a_media_clip_may_carry_a_sentence_registered_for_its_own_state_only() {
    let bundle = Bundle::new(false);
    let registered = bundle
        .data()
        .style
        .style
        .current()
        .version
        .state_texts
        .get(&AnimState::Walk)
        .and_then(|texts| texts.first())
        .expect("the shipped generation registers a Walk sentence")
        .clone();
    let mut checkout = Checkout::new(&bundle);
    let (idle, walk) = (stem(&bundle, "idle"), stem(&bundle, "walk"));
    checkout.add(&bundle, &idle, &idle, (0, false, false));
    checkout.add(&bundle, &walk, &walk, (20, false, false));
    for clip in [&idle, &walk] {
        checkout.prompts.insert(
            clip.clone(),
            json!({ "prompt": format!("The unit gallops. {registered}") }),
        );
    }
    checkout.write();
    let refused = checkout.import(&bundle, &idle, "agent");
    assert!(
        matches!(refused, Err(HandinError::MediaPromptStyle { .. })),
        "{refused:?}"
    );
    checkout.import(&bundle, &walk, "agent").expect("the Walk");
    assert_eq!(bundle.ledger_lines().len(), 1);
}

/// The slot an `external_downloaded` line names, as written in the ledger file.
fn ledger_slot(imported: &HandinImport) -> String {
    let line = serde_json::to_value(&imported.record).expect("the record encodes");
    line["state"].as_str().expect("a state field").to_string()
}

/// WP2 (plan `2026-12-16-damaged-media-state.md` §5.4, §6): `<slug>_damaged` is the damaged
/// variant of Idle and is recorded with the slot `damaged`, on its own keyframe;
/// `<slug>_damaged_walk` resolves to the damaged Walk; a damaged clip of an unknown slug, of a
/// state without a damaged variant, and a shortening of `damaged` are refused.
#[test]
fn a_damaged_media_clip_is_recorded_under_its_damaged_slot() {
    let bundle = Bundle::new(false);
    let mut checkout = Checkout::new(&bundle);
    let idle = stem(&bundle, "idle");
    let damaged = stem(&bundle, "damaged");
    let damaged_walk = stem(&bundle, "damaged_walk");
    checkout.add(&bundle, &damaged, &damaged, (10, false, false));
    checkout.add(&bundle, &damaged_walk, &idle, (30, false, true));
    let imported = checkout
        .import(&bundle, &damaged, "the owner's Flow pipeline")
        .expect("the damaged clip imports");
    assert_eq!(imported.kind, HandinKind::Damaged(AnimState::Idle));
    assert_eq!(ledger_slot(&imported), "damaged");
    assert_eq!(
        imported.record.event.damaged_clip(),
        Some((bundle.slug.as_str(), AnimState::Idle))
    );
    assert_eq!(imported.record.event.clip(), None, "not the Idle clip");
    let walk = checkout
        .import(&bundle, &damaged_walk, "agent")
        .expect("the damaged Walk imports");
    assert_eq!(walk.kind, HandinKind::Damaged(AnimState::Walk));
    assert_eq!(ledger_slot(&walk), "damaged_walk");
    let history = LedgerHistory::load(&bundle.ledger()).expect("history");
    assert!(history
        .slice_clip(&bundle.slug, SliceKey::Damaged(AnimState::Idle))
        .is_some_and(|clip| clip.downloaded_sha256.contains(&imported.sha256)));
    assert!(history.clip(&bundle.slug, AnimState::Idle).is_none());
    let again = checkout.import(&bundle, &damaged, "agent");
    assert!(
        matches!(again, Err(HandinError::AlreadyRecorded { .. })),
        "{again:?}"
    );

    // A unit has no damaged Constructing; an unknown slug and a shortening name nothing.
    let refusals = [
        stem(&bundle, "damaged_construct"),
        "no_such_identity_damaged".to_string(),
        stem(&bundle, "damage"),
    ];
    for clip in &refusals {
        checkout.add(&bundle, clip, &idle, (50, false, true));
        let refused = checkout.import(&bundle, clip, "agent");
        assert!(
            matches!(
                refused,
                Err(HandinError::MediaClipName { .. } | HandinError::Baker(_))
            ),
            "{clip}: {refused:?}"
        );
    }
    assert_eq!(bundle.ledger_lines().len(), 2, "only the two damaged clips");
}

#[test]
fn a_media_clip_without_its_log_entry_keyframe_or_prompt_is_refused() {
    let bundle = Bundle::new(false);
    let idle = stem(&bundle, "idle");
    let fresh = || {
        let mut checkout = Checkout::new(&bundle);
        checkout.add(&bundle, &idle, &idle, (0, false, false));
        checkout
    };
    let mut checkout = fresh();
    checkout.log = checkout
        .log
        .replace(&format!("{idle}.mp4 | "), "other.mp4 | ");
    checkout.write();
    let refused = checkout.import(&bundle, &idle, "agent");
    assert!(
        matches!(refused, Err(HandinError::MediaLogEntry { .. })),
        "{refused:?}"
    );

    let checkout = fresh();
    std::fs::remove_file(
        checkout
            .root()
            .join(&checkout.layout.keyframes)
            .join(format!("{idle}.png")),
    )
    .expect("remove keyframe");
    let refused = checkout.import(&bundle, &idle, "agent");
    assert!(
        matches!(refused, Err(HandinError::FileMissing { .. })),
        "{refused:?}"
    );

    let checkout = fresh();
    std::fs::write(
        checkout
            .root()
            .join(&checkout.layout.keyframes)
            .join(format!("{idle}.png")),
        b"not a png",
    )
    .expect("overwrite keyframe");
    let refused = checkout.import(&bundle, &idle, "agent");
    assert!(
        matches!(refused, Err(HandinError::FormatMismatch { .. })),
        "{refused:?}"
    );

    let mut checkout = fresh();
    checkout.prompts.clear();
    checkout.write();
    let refused = checkout.import(&bundle, &idle, "agent");
    assert!(
        matches!(refused, Err(HandinError::MediaPromptMissing { .. })),
        "{refused:?}"
    );

    let mut checkout = fresh();
    checkout.prompts.insert(
        idle.clone(),
        json!({ "prompt": "The unit moves, on another backdrop." }),
    );
    checkout.write();
    let refused = checkout.import(&bundle, &idle, "agent");
    assert!(
        matches!(refused, Err(HandinError::MediaPromptStyle { .. })),
        "{refused:?}"
    );

    let checkout = fresh();
    let refused = checkout.import(&bundle, &idle, "  ");
    assert!(
        matches!(refused, Err(HandinError::MediaAgentBlank)),
        "{refused:?}"
    );
    assert!(bundle.ledger_lines().is_empty(), "a refusal writes nothing");
}

#[test]
fn a_silent_media_clip_is_refused_and_the_cli_needs_clip_and_agent() {
    let bundle = Bundle::new(false);
    let mut checkout = Checkout::new(&bundle);
    let idle = stem(&bundle, "idle");
    checkout.add(&bundle, &idle, &idle, (0, true, false));
    let refused = checkout.import(&bundle, &idle, "agent");
    assert!(
        matches!(refused, Err(HandinError::FormatMismatch { .. })),
        "{refused:?}"
    );
    let output = bundle
        .baker()
        .arg("import-handin")
        .arg("--media")
        .arg(checkout.root())
        .arg("--ledger")
        .arg(bundle.ledger())
        .output()
        .expect("run baker");
    assert!(
        !output.status.success(),
        "--media without --clip and --agent"
    );
    let mut sound = Checkout::new(&bundle);
    sound.add(&bundle, &idle, &idle, (0, false, false));
    let output = bundle
        .baker()
        .arg("import-handin")
        .arg("--media")
        .arg(sound.root())
        .args([
            "--clip",
            &idle,
            "--agent",
            "the owner's Flow pipeline",
            "--ledger",
        ])
        .arg(bundle.ledger())
        .output()
        .expect("run baker");
    assert!(output.status.success(), "{}", text(&output));
    assert_eq!(bundle.ledger_lines()[0]["generator"], "other");
}

/// `record-external-spend` records each paid start of a spend log once, at the shipped budget's
/// price of its model, and prints the spend before and after.
#[test]
fn record_external_spend_adds_an_outside_drivers_starts_to_the_budget_once() {
    let budget = BudgetConfig::load(&shipped_assets().join(asset_baker::budget::BUDGET_FILE))
        .expect("shipped budget");
    let (model, price) = budget
        .price_per_generation_usd_cents
        .iter()
        .next()
        .expect("a priced model");
    let checkout = tempfile::tempdir().expect("checkout");
    std::fs::create_dir_all(checkout.path().join("raw")).expect("raw dir");
    std::fs::write(
        checkout.path().join("raw/api_spend.md"),
        format!(
            "# Spend\n\n| time (UTC) | stem | model | interaction id | outcome | cents | running total (cents) |\n\
             |---|---|---|---|---|---|---|\n\
             | 2026-12-17T14:37:49Z | fixture-burrowed_idle | {model} | ID-1 | started | {price} | {price} |\n\
             | 2026-12-17T14:38:38Z | fixture-burrowed_idle | {model} | ID-1 | completed, downloaded (96 frames) | 0 | {price} |\n"
        ),
    )
    .expect("spend log");
    let ledger_dir = tempfile::tempdir().expect("ledger dir");
    let ledger = ledger_dir.path().join("ledger.jsonl");
    let run = || {
        common::cli::baker()
            .arg("record-external-spend")
            .arg("--media")
            .arg(checkout.path())
            .args([
                "--spend-log",
                "raw/api_spend.md",
                "--driver",
                "flow/omni_api.py",
            ])
            .args(["--agent", "fixture agent", "--ledger"])
            .arg(&ledger)
            .output()
            .expect("run baker")
    };

    let first = run();
    assert!(first.status.success(), "{}", text(&first));
    let stdout = String::from_utf8_lossy(&first.stdout);
    let spent = asset_baker::budget::format_usd(*price);
    assert!(stdout.contains("Budget before: $0.00 spent"), "{stdout}");
    assert!(
        stdout.contains(&format!("Budget after: {spent} spent")),
        "{stdout}"
    );
    let records = read_ledger(&ledger).expect("ledger");
    assert_eq!(records.len(), 1);
    assert!(matches!(
        &records[0].event,
        LedgerEvent::ExternalPaidStart { service_request_id, outcome, .. }
            if service_request_id == "ID-1" && outcome == "completed, downloaded (96 frames)"
    ));

    let second = run();
    assert!(second.status.success(), "{}", text(&second));
    assert!(
        String::from_utf8_lossy(&second.stdout).contains("Recorded 0 of the 1 paid starts"),
        "{}",
        text(&second)
    );
    assert_eq!(read_ledger(&ledger).expect("ledger").len(), 1);
    let history = LedgerHistory::load(&ledger).expect("history");
    assert_eq!(budget.spent_cents(&history).expect("spent"), *price);
}

// --- Hand-in v2 of mode clips (plan 2026-12-17-mode-handin-v2, T-MH3 and T-MH4) --------------

use asset_baker::handin_media::allowed_mode_pictures;
use asset_baker::manifest::Morph;
use asset_baker::mode_media::ModeAtlasId;

/// A styled catalog mode of the shipped data, picked at run time: the first whose `modes` entry
/// has a reframe when `reframed`, else the first without one. Returns `(slug, mode)`.
fn styled_mode(bundle: &Bundle, reframed: bool) -> (String, String) {
    let data = bundle.data();
    let found = data
        .style
        .modes
        .modes()
        .find(|(_, spec)| spec.reframe.is_some() == reframed)
        .map(|(id, _)| (id.slug.to_string(), id.stance.to_string()));
    found.expect("the shipped media style names a mode of this kind")
}

/// Writes a small RGBA keyframe of tint `tint` with a transparent border, so that keyframes of
/// different tints have different bytes.
fn write_keyframe(path: &Path, tint: u8) {
    let image = image::RgbaImage::from_fn(272, 153, |x, y| {
        let inside = (16..256).contains(&x) && (16..137).contains(&y);
        image::Rgba([tint, 128, 255 - tint, if inside { 255 } else { 0 }])
    });
    image
        .save_with_format(path, image::ImageFormat::Png)
        .expect("write keyframe");
}

impl Checkout {
    /// Adds mode clip `stem` of tint `hue`, its log entry with the picture column `pictures`,
    /// the keyframes `keyframes` (each written with its own tint unless it exists) and a prompt
    /// carrying the generation's sentence.
    fn add_mode(
        &mut self,
        bundle: &Bundle,
        stem: &str,
        pictures: &str,
        keyframes: &[&str],
        hue: u32,
    ) {
        make_clip(
            &self
                .root()
                .join(&self.layout.videos)
                .join(format!("{stem}.mp4")),
            "1280x720",
            hue,
            false,
        );
        for (index, keyframe) in keyframes.iter().enumerate() {
            let path = self.keyframe_path(keyframe);
            if !path.exists() {
                write_keyframe(&path, u8::try_from(index * 60 + 20).expect("small tint"));
            }
        }
        writeln!(
            self.log,
            "{stem}.mp4 | Omni 1.2 Flash (Flow, Frames, 720p, 4s, x1) | {pictures} | 61s | a mode clip"
        )
        .expect("writing to a String cannot fail");
        let sentence = bundle.data().style.style.current().text().to_string();
        self.prompts.insert(
            stem.to_string(),
            json!({ "prompt": format!("The unit changes its stance. {sentence}") }),
        );
        self.write();
    }

    fn keyframe_path(&self, stem: &str) -> PathBuf {
        self.root()
            .join(&self.layout.keyframes)
            .join(format!("{stem}.png"))
    }

    fn keyframe_sha(&self, stem: &str) -> String {
        sha256_hex(&std::fs::read(self.keyframe_path(stem)).expect("keyframe"))
    }
}

/// The picture column of `pictures` as the media pipeline writes it (`grey/<frame>.png ...`).
fn grey(pictures: &str) -> String {
    pictures
        .split(", ")
        .map(|part| format!("grey/{part}"))
        .collect::<Vec<_>>()
        .join(", ")
}

#[test]
#[allow(clippy::too_many_lines)]
fn a_mode_enter_clip_is_recorded_once_with_both_keyframes_and_nothing_copied() {
    let bundle = Bundle::new(false);
    let (slug, stance) = styled_mode(&bundle, false);
    let atlas = ModeAtlasId {
        slug: &slug,
        stance: &stance,
    }
    .atlas_name();
    let idle = format!("{slug}_idle");
    let enter = format!("{atlas}_enter");
    let mut checkout = Checkout::new(&bundle);
    checkout.add_mode(
        &bundle,
        &enter,
        &format!("grey/{idle}.png start, grey/{atlas}.png end"),
        &[&idle, &atlas],
        0,
    );
    let imported = checkout
        .import(&bundle, &enter, "the owner's Flow pipeline")
        .expect("a mode enter clip imports");
    assert_eq!(
        imported.kind,
        HandinKind::ModeClip(SliceKey::Morph(Morph::Enter))
    );
    assert_eq!(imported.attempt_id, enter);
    assert_eq!(imported.slug, slug);
    match &imported.record.event {
        LedgerEvent::ExternalModeClipDownloaded {
            slug: line_slug,
            stance: line_stance,
            slot,
            model,
            generator_environment,
            generator_agent,
            generated_utc,
            prompt,
            prompt_sha256,
            style_version,
            keyframe_sha256,
            last_frame_sha256,
            cost_usd_cents,
            path,
            media,
            width,
            height,
            ..
        } => {
            assert_eq!((line_slug, line_stance), (&slug, &stance));
            assert_eq!(*slot, SliceKey::Morph(Morph::Enter));
            assert_eq!(model, "Omni 1.2 Flash");
            assert_eq!(generator_environment, "Flow, Frames, 720p, 4s, x1");
            assert_eq!(generator_agent, "the owner's Flow pipeline");
            assert_eq!(generated_utc, "unrecorded");
            assert!(prompt.starts_with("The unit changes its stance."));
            assert_eq!(*prompt_sha256, sha256_hex(prompt.as_bytes()));
            assert_eq!(*style_version, checkout.generation);
            assert_eq!(*keyframe_sha256, checkout.keyframe_sha(&idle));
            assert_eq!(
                last_frame_sha256.as_deref(),
                Some(checkout.keyframe_sha(&atlas).as_str())
            );
            assert_ne!(Some(keyframe_sha256), last_frame_sha256.as_ref());
            assert_eq!(*cost_usd_cents, 0);
            assert_eq!((*width, *height), (1280, 720));
            assert_eq!(*path, format!("{}/{enter}.mp4", checkout.layout.videos));
            assert_eq!(media.clip, *path);
            assert_eq!(
                media.keyframe.as_deref(),
                Some(format!("{}/{idle}.png", checkout.layout.keyframes).as_str())
            );
            assert_eq!(
                media.end_keyframe.as_deref(),
                Some(format!("{}/{atlas}.png", checkout.layout.keyframes).as_str())
            );
            assert_eq!(media.keyframe_size, Some((272, 153)));
            assert!(media.log_entry.starts_with(&format!("{enter}.mp4 | ")));
        }
        other => panic!("not an external_mode_clip_downloaded line: {other:?}"),
    }
    let line = &bundle.ledger_lines()[0];
    assert_eq!(line["event"], "external_mode_clip_downloaded");
    assert_eq!(line["slot"], "enter");
    // The ledger's mode history knows the bytes, so the same clip is never recorded twice.
    let history = LedgerHistory::load(&bundle.ledger()).expect("history");
    assert!(history
        .mode_clip(&slug, &stance, SliceKey::Morph(Morph::Enter))
        .is_some_and(|clip| clip.downloaded_sha256.contains(&imported.sha256)));
    let again = checkout.import(&bundle, &enter, "the owner's Flow pipeline");
    assert!(
        matches!(again, Err(HandinError::AlreadyRecorded { .. })),
        "{again:?}"
    );
    assert_eq!(bundle.ledger_lines().len(), 1);
    // Nothing is copied into the bundle, and the import spends nothing.
    for sub in ["videos", "textures", "ai_keyframes"] {
        assert_eq!(
            std::fs::read_dir(bundle.root().join(sub))
                .expect("bundle dir")
                .count(),
            0,
            "{sub}"
        );
    }
    let budget = BudgetConfig::load(&bundle.root().join("media/veo_budget.ron")).expect("budget");
    assert_eq!(budget.spent_cents(&history).expect("spent"), 0);
    // A state in the mode starts on the mode keyframe, as its loop treatment says.
    let data = bundle.data();
    let id = ModeAtlasId {
        slug: &slug,
        stance: &stance,
    };
    let spec = data.style.modes.spec(id).expect("styled");
    let idle_slot = SliceKey::Action(AnimState::Idle);
    let pictures = allowed_mode_pictures(id, spec, idle_slot)[0].to_string();
    let mode_idle = format!("{atlas}_idle");
    checkout.add_mode(&bundle, &mode_idle, &grey(&pictures), &[&atlas], 10);
    let imported = checkout
        .import(&bundle, &mode_idle, "agent")
        .expect("a mode Idle clip imports");
    match &imported.record.event {
        LedgerEvent::ExternalModeClipDownloaded {
            keyframe_sha256,
            last_frame_sha256,
            media,
            ..
        } => {
            assert_eq!(*keyframe_sha256, checkout.keyframe_sha(&atlas));
            assert_eq!(
                last_frame_sha256.is_some(),
                spec.pins_end(idle_slot),
                "a pinned loop ends on its start picture"
            );
            assert_eq!(media.end_keyframe, None, "one picture is not written twice");
        }
        other => panic!("not an external_mode_clip_downloaded line: {other:?}"),
    }
}

/// Asserts that `stem` is refused with [`HandinError::MediaPicture`].
fn assert_picture_refused(checkout: &Checkout, bundle: &Bundle, stem: &str) {
    let refused = checkout.import(bundle, stem, "agent");
    assert!(
        matches!(refused, Err(HandinError::MediaPicture { .. })),
        "{stem}: {refused:?}"
    );
}

#[test]
fn a_mode_clip_that_breaks_its_slices_picture_rule_is_refused() {
    let bundle = Bundle::new(false);
    let (slug, stance) = styled_mode(&bundle, false);
    let atlas = format!("{slug}-{stance}");
    let idle = format!("{slug}_idle");
    let mut checkout = Checkout::new(&bundle);
    // An Idle that ends on the unit's Idle keyframe.
    let mode_idle = format!("{atlas}_idle");
    checkout.add_mode(
        &bundle,
        &mode_idle,
        &format!("grey/{atlas}.png start, grey/{idle}.png end"),
        &[&atlas, &idle],
        0,
    );
    assert_picture_refused(&checkout, &bundle, &mode_idle);
    // An enter that starts on the mode keyframe.
    let enter = format!("{atlas}_enter");
    checkout.add_mode(
        &bundle,
        &enter,
        &format!("grey/{atlas}.png start, grey/{atlas}.png end"),
        &[],
        10,
    );
    assert_picture_refused(&checkout, &bundle, &enter);
    // A leave without its end picture, and one made from text.
    let leave = format!("{atlas}_leave");
    checkout.add_mode(&bundle, &leave, &format!("grey/{atlas}.png start"), &[], 20);
    assert_picture_refused(&checkout, &bundle, &leave);
    checkout.add_mode(&bundle, &leave, "text", &[], 20);
    assert_picture_refused(&checkout, &bundle, &leave);

    // A slice whose mode keyframe was never made.
    let bare_bundle = Bundle::new(false);
    let mut bare = Checkout::new(&bare_bundle);
    let data = bare_bundle.data();
    let id = ModeAtlasId {
        slug: &slug,
        stance: &stance,
    };
    let spec = data.style.modes.spec(id).expect("styled");
    let pictures =
        allowed_mode_pictures(id, spec, SliceKey::Action(AnimState::Idle))[0].to_string();
    bare.add_mode(&bare_bundle, &mode_idle, &grey(&pictures), &[], 0);
    assert_picture_refused(&bare, &bare_bundle, &mode_idle);
    assert!(
        bare_bundle.ledger_lines().is_empty(),
        "a refusal writes nothing"
    );

    // A unit clip sent the two-picture form.
    let unit_idle = format!("{slug}_idle");
    checkout.add_mode(
        &bundle,
        &unit_idle,
        &format!("grey/{idle}.png start, grey/{atlas}.png end"),
        &[],
        30,
    );
    let refused = checkout.import(&bundle, &unit_idle, "agent");
    assert!(
        matches!(refused, Err(HandinError::MediaLogEntry { .. })),
        "{refused:?}"
    );
    assert!(bundle.ledger_lines().is_empty(), "a refusal writes nothing");
}

#[test]
fn a_reframed_mode_morph_needs_its_logged_reframed_idle_keyframe() {
    let bundle = Bundle::new(false);
    let (slug, stance) = styled_mode(&bundle, true);
    let id = ModeAtlasId {
        slug: &slug,
        stance: &stance,
    };
    let atlas = id.atlas_name();
    let idle = format!("{slug}_idle");
    let reframed = id.reframed_idle_stem();
    let enter = format!("{atlas}_enter");
    let mut checkout = Checkout::new(&bundle);
    // The plain Idle keyframe is not the reframed mode's start.
    checkout.add_mode(
        &bundle,
        &enter,
        &format!("grey/{idle}.png start, grey/{atlas}.png end"),
        &[&idle, &atlas],
        0,
    );
    assert_picture_refused(&checkout, &bundle, &enter);
    // The reframed keyframe, without its keyframe log line.
    checkout.add_mode(
        &bundle,
        &enter,
        &format!("grey/{reframed}.png start, grey/{atlas}.png end"),
        &[&reframed],
        0,
    );
    assert_picture_refused(&checkout, &bundle, &enter);
    let keyframe_log = checkout.root().join(&checkout.layout.keyframe_log);
    std::fs::write(
        &keyframe_log,
        format!("{reframed}.png | Nano Banana 3 (Flow) | {idle}.png ingredient | 1s | drawn\n"),
    )
    .expect("keyframe log");
    assert_picture_refused(&checkout, &bundle, &enter);
    assert!(bundle.ledger_lines().is_empty(), "a refusal writes nothing");
    // Logged as reframe-mode-picture wrote it from the Idle keyframe: accepted.
    std::fs::write(
        &keyframe_log,
        format!(
            "{reframed}.png | asset_baker reframe-mode-picture (0123abc) | {idle}.png | - | scale 700 permille\n"
        ),
    )
    .expect("keyframe log");
    let imported = checkout
        .import(&bundle, &enter, "agent")
        .expect("a reframed enter imports");
    match &imported.record.event {
        LedgerEvent::ExternalModeClipDownloaded {
            keyframe_sha256, ..
        } => assert_eq!(*keyframe_sha256, checkout.keyframe_sha(&reframed)),
        other => panic!("not an external_mode_clip_downloaded line: {other:?}"),
    }
}

/// Q0254's default (plan `2026-12-17-mode-handin-v2.md`, WP4 As-built): a reframed Idle keyframe
/// with no keyframe log line is accepted when it has `reframe-mode-picture`'s geometry, i.e. it
/// is the transparent reframe of the Idle keyframe at the mode's scale; the same picture moved
/// by a few pixels is refused, and so is a picture of another scale.
#[test]
fn an_unlogged_reframed_idle_keyframe_is_accepted_only_with_the_tools_geometry() {
    let bundle = Bundle::new(false);
    let (slug, stance) = styled_mode(&bundle, true);
    let id = ModeAtlasId {
        slug: &slug,
        stance: &stance,
    };
    let scale = bundle
        .data()
        .style
        .modes
        .spec(id)
        .and_then(|spec| spec.reframe)
        .expect("a reframed mode")
        .scale_permille;
    let atlas = id.atlas_name();
    let idle = format!("{slug}_idle");
    let reframed = id.reframed_idle_stem();
    let enter = format!("{atlas}_enter");
    let mut checkout = Checkout::new(&bundle);
    write_keyframe(&checkout.keyframe_path(&idle), 20);
    let source = image::open(checkout.keyframe_path(&idle))
        .expect("idle keyframe")
        .to_rgba8();
    let tool = asset_baker::framing::reframe_picture(&source, scale, 0)
        .expect("the fixture's border is transparent")
        .image;
    let reframed_path = checkout.keyframe_path(&reframed);
    let write_reframed = |picture: &image::RgbaImage| {
        picture
            .save_with_format(&reframed_path, image::ImageFormat::Png)
            .expect("reframed keyframe");
    };
    // The keyframe log has no line for the reframed keyframe, only a note naming it, as the
    // media repository's log has.
    std::fs::create_dir_all(checkout.root().join(&checkout.layout.keyframes)).expect("dir");
    std::fs::write(
        checkout.root().join(&checkout.layout.keyframe_log),
        format!("({reframed}.png is not generated: it is the RGBA twin of the reframe.)\n"),
    )
    .expect("keyframe log");
    // Moved four pixels to the right.
    let mut moved = image::RgbaImage::new(tool.width(), tool.height());
    image::imageops::replace(&mut moved, &tool, 4, 0);
    write_reframed(&moved);
    checkout.add_mode(
        &bundle,
        &enter,
        &format!("grey/{reframed}.png start, grey/{atlas}.png end"),
        &[&reframed, &atlas],
        0,
    );
    assert_geometry_refused(&checkout, &bundle, &enter);
    // Another scale.
    let other = asset_baker::framing::reframe_picture(&source, scale - 100, 0)
        .expect("another scale")
        .image;
    write_reframed(&other);
    assert_geometry_refused(&checkout, &bundle, &enter);
    assert!(bundle.ledger_lines().is_empty(), "a refusal writes nothing");
    // The tool's own geometry, with no keyframe log line: accepted, and its hash recorded.
    write_reframed(&tool);
    let imported = checkout
        .import(&bundle, &enter, "agent")
        .expect("an unlogged reframed keyframe of the tool's geometry imports");
    match &imported.record.event {
        LedgerEvent::ExternalModeClipDownloaded {
            keyframe_sha256, ..
        } => assert_eq!(*keyframe_sha256, checkout.keyframe_sha(&reframed)),
        other => panic!("not an external_mode_clip_downloaded line: {other:?}"),
    }
}

/// Asserts that `stem` is refused because its reframed Idle keyframe lacks the tool's geometry.
fn assert_geometry_refused(checkout: &Checkout, bundle: &Bundle, stem: &str) {
    let refused = checkout.import(bundle, stem, "agent");
    assert!(
        matches!(&refused, Err(HandinError::MediaPicture { reason, .. })
            if reason.contains("is not the picture `asset_baker reframe-mode-picture` computes")),
        "{stem}: {refused:?}"
    );
}
