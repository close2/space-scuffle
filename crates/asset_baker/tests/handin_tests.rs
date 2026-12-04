//! Clips and start pictures handed in by an outside generator (`docs/media/README.md`): the
//! `import-handin` checks, the `external_downloaded` and `external_pin_downloaded` ledger lines,
//! and the path of a recorded clip through `review`, `install-clip`, `bake-unit-videos` and
//! `audit-media --strict` with the `ExternalVeo` provenance origin.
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
use asset_baker::handin::{import_handin, HandinContext, HandinError, HandinImport};
use asset_baker::handin_pin::PinRequests;
use asset_baker::ledger::{read_ledger, sha256_hex, Ledger, LedgerEvent, LedgerHistory};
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

#[test]
fn a_good_handin_imports_installs_bakes_and_audits_verified() {
    let bundle = Bundle::new(true);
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
