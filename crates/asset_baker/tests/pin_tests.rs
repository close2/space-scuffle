//! The key-backdrop commands of the Swarm media plan's Amendment 1 (A1.4): `key-check`,
//! `generate-pin` and `install-pin --from-ledger`, end to end through the built binary.
//!
//! # Responsibility
//! Proves that `key-check` passes a backdrop on the key and fails a dim mauve or fading one
//! with the limits of `media_style.ron`; that `generate-pin` checks its prompt and the budget
//! before any credential, sends 16:9 seeded requests on the current style generation to the
//! `global` location by default and records each in the ledger; and that `install-pin --from-ledger` installs only the recorded
//! picture, untouched or scaled to cover and centre-cropped, keeps the original and records the
//! installation.
//!
//! # Fixtures
//! No paid request is made: every request goes through [`common::CurlShim`] to a loopback
//! [`common::FakeServer`] whose replies are recorded `generateContent` shapes carrying pictures
//! the test draws, with an obviously fake key. Clips are made by the real FFmpeg. Every picture
//! and clip is a test fixture in a temporary directory and never reaches `assets/` (charter
//! §1.2). Identities are chosen by what they publish, never by name.

#![cfg(unix)]
#![allow(
    clippy::doc_markdown,
    clippy::expect_used,
    clippy::panic,
    clippy::unwrap_used
)]

mod common;

use asset_baker::handin_pin::matches_cover_crop;
use asset_baker::ledger::{sha256_hex, LedgerHistory};
use asset_baker::MediaStyle;
use base64::prelude::*;
use common::cli::{baker, fake_vertex_credentials, shipped_assets, shipped_catalog, text};
use common::{CurlShim, FakeServer, Reply};
use image::{Rgb, RgbImage};
use serde_json::{json, Value};
use sim_types::AnimState;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// The image model the tests ask for; priced in the shipped budget.
const MODEL: &str = "gemini-nano-banana-2.1";

/// The FFmpeg executable.
const FFMPEG: &str = "/usr/bin/ffmpeg";

/// The shipped media style.
fn style() -> MediaStyle {
    MediaStyle::load(&shipped_assets()).expect("the shipped style loads")
}

/// The first catalog identity with an authored Idle prompt.
fn authored_unit() -> String {
    shipped_catalog()
        .archetypes()
        .find(|archetype| archetype.veo_prompt(AnimState::Idle).is_some())
        .map(|archetype| archetype.slug.clone())
        .expect("an identity with an authored Idle prompt")
}

/// Another identity with an authored Idle prompt.
fn another_authored_unit(other: &str) -> String {
    shipped_catalog()
        .archetypes()
        .find(|archetype| {
            archetype.slug != other && archetype.veo_prompt(AnimState::Idle).is_some()
        })
        .map(|archetype| archetype.slug.clone())
        .expect("a second identity with an authored Idle prompt")
}

/// A `width`×`height` picture of `backdrop` with a grey disc in the middle, as PNG bytes.
fn subject_on(backdrop: [u8; 3], (width, height): (u32, u32)) -> Vec<u8> {
    let (cx, cy) = (f64::from(width) / 2.0, f64::from(height) / 2.0);
    let radius = f64::from(height) / 4.0;
    let picture = RgbImage::from_fn(width, height, |x, y| {
        if (f64::from(x) - cx).hypot(f64::from(y) - cy) < radius {
            Rgb([90, 110, 70])
        } else {
            Rgb(backdrop)
        }
    });
    let mut bytes = std::io::Cursor::new(Vec::new());
    picture
        .write_to(&mut bytes, image::ImageFormat::Png)
        .expect("encode");
    bytes.into_inner()
}

/// A recorded `generateContent` reply carrying `bytes` as an inline PNG.
fn image_reply(bytes: &[u8]) -> String {
    json!({"candidates": [{"content": {"role": "model", "parts": [
        {"inlineData": {"mimeType": "image/png", "data": BASE64_STANDARD.encode(bytes)}}
    ]}, "finishReason": "STOP"}]})
    .to_string()
}

fn ledger_lines(path: &Path) -> Vec<Value> {
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .map(|line| serde_json::from_str(line).expect("ledger line"))
        .collect()
}

// --- key-check ---------------------------------------------------------------------------------

fn key_check(flag: &str, path: &Path) -> Output {
    baker()
        .args(["key-check", flag])
        .arg(path)
        .output()
        .expect("run baker")
}

/// What a start picture's prompt ends with on the current generation: its
/// `pin_text_by_generation` text, else `pin_text` and the generation's sentence.
fn pin_ending(style: &MediaStyle) -> String {
    let current = style.style.current();
    style.style.pin_text(current.id).map_or_else(
        || format!("{} {}", style.pin_text, current.text()),
        str::to_string,
    )
}

#[test]
fn key_check_passes_a_still_on_the_key_and_fails_a_dim_mauve_one() {
    let dir = tempfile::tempdir().expect("tempdir");
    let key = style().matte.key.srgb;
    let on_key = dir.path().join("on_key.png");
    std::fs::write(&on_key, subject_on(key, (1280, 720))).expect("write");
    let output = key_check("--still", &on_key);
    let report = text(&output);
    assert!(output.status.success(), "{report}");
    assert_eq!(report.matches(") PASS").count(), 2, "{report}");
    assert!(report.contains("matte.key.declared_tolerance"), "{report}");
    assert!(report.contains("matte.uniformity_p99"), "{report}");
    assert!(
        !report.contains("per-frame drift"),
        "a still has no drift line: {report}"
    );

    // The backdrop Veo drew for the first wording (Swarm media plan WP1).
    let mauve = dir.path().join("mauve.png");
    std::fs::write(&mauve, subject_on([0x73, 0x2b, 0x3f], (1280, 720))).expect("write");
    let output = key_check("--still", &mauve);
    let report = text(&output);
    assert!(!output.status.success(), "{report}");
    assert!(report.contains("Measured key: sRGB #732B3F"), "{report}");
    assert!(
        report.contains("matte.key.declared_tolerance) FAIL"),
        "{report}"
    );
}

/// Encodes a 1280×720, 24 fps, 1 s H.264 clip of the FFmpeg source `source` to `path`.
fn encode(source: &str, path: &Path) {
    assert!(
        Path::new(FFMPEG).is_file(),
        "/usr/bin/ffmpeg is missing: video tests cannot run and must not be skipped"
    );
    let output = Command::new(FFMPEG)
        .args(["-v", "error", "-y", "-f", "lavfi", "-i", source])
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
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn key_check_measures_every_frame_of_a_clip() {
    let dir = tempfile::tempdir().expect("tempdir");
    let [r, g, b] = style().matte.key.srgb;
    let colour = format!("0x{r:02X}{g:02X}{b:02X}");
    let steady = dir.path().join("steady.mp4");
    encode(
        &format!("color=c={colour}:s=1280x720:r=24:d=1,drawbox=x=480:y=200:w=320:h=320:color=0x405030:t=fill"),
        &steady,
    );
    let output = key_check("--clip", &steady);
    let report = text(&output);
    assert!(output.status.success(), "{report}");
    assert!(
        report.contains("Measured 24 frame(s) of 1280x720"),
        "{report}"
    );
    assert_eq!(report.matches(") PASS").count(), 3, "{report}");

    // The backdrop fades to black over the last third: the border is not uniform.
    let fading = dir.path().join("fading.mp4");
    encode(
        &format!("color=c={colour}:s=1280x720:r=24:d=1,fade=t=out:st=0.66:d=0.34"),
        &fading,
    );
    let output = key_check("--clip", &fading);
    let report = text(&output);
    assert!(!output.status.success(), "{report}");
    assert!(report.contains("matte.uniformity_p99) FAIL"), "{report}");
}

#[test]
fn key_check_takes_exactly_one_subject() {
    let output = baker().arg("key-check").output().expect("run baker");
    assert!(!output.status.success());
    let dir = tempfile::tempdir().expect("tempdir");
    let still = dir.path().join("s.png");
    std::fs::write(&still, subject_on([0, 0, 0], (64, 36))).expect("write");
    let output = baker()
        .args(["key-check", "--still"])
        .arg(&still)
        .arg("--clip")
        .arg(&still)
        .output()
        .expect("run baker");
    assert!(!output.status.success(), "{}", text(&output));
}

// --- generate-pin ----------------------------------------------------------------------------

/// `generate-pin` for `unit` with `extra` arguments, the ledger and pictures in `dir`.
fn generate_pin(
    dir: &Path,
    unit: &str,
    credentials: &Path,
    shim: &CurlShim,
    extra: &[&str],
) -> Output {
    baker()
        .args(["generate-pin", "--unit", unit, "--model", MODEL])
        .args(extra)
        .arg("--ledger")
        .arg(dir.join("ledger.jsonl"))
        .arg("--out-dir")
        .arg(dir.join("pins"))
        .arg("--credentials-dir")
        .arg(credentials)
        .arg("--curl-path")
        .arg(shim.path())
        .output()
        .expect("run baker")
}

#[test]
fn a_dry_run_prints_the_pin_prompt_on_the_current_generation_and_reads_no_credential() {
    let server = FakeServer::start(|_, _| Reply::json("{}"));
    let shim = CurlShim::new(&server);
    let dir = tempfile::tempdir().expect("tempdir");
    let trap = common::cli::trapped_credentials(dir.path());
    let unit = authored_unit();
    let output = generate_pin(
        dir.path(),
        &unit,
        &trap,
        &shim,
        &["--max-images", "2", "--seed", "1", "--dry-run"],
    );
    let report = text(&output);
    assert!(output.status.success(), "{report}");
    let style = style();
    let current = style.style.current();
    assert!(
        report.contains(&format!("style generation {}", current.id)),
        "{report}"
    );
    assert!(report.contains(&pin_ending(&style)), "{report}");
    assert!(report.contains("Dry run"), "{report}");
    assert!(server.requests().is_empty());
    assert!(!dir.path().join("ledger.jsonl").exists());
}

#[test]
fn an_unpriced_model_or_an_unauthored_identity_is_refused_before_any_credential() {
    let server = FakeServer::start(|_, _| Reply::json("{}"));
    let shim = CurlShim::new(&server);
    let dir = tempfile::tempdir().expect("tempdir");
    let trap = common::cli::trapped_credentials(dir.path());
    let unit = authored_unit();
    let output = baker()
        .args([
            "generate-pin",
            "--unit",
            &unit,
            "--model",
            "gemini-unpriced-image",
        ])
        .args(["--max-images", "1", "--seed", "1"])
        .arg("--ledger")
        .arg(dir.path().join("ledger.jsonl"))
        .arg("--out-dir")
        .arg(dir.path().join("pins"))
        .arg("--credentials-dir")
        .arg(&trap)
        .arg("--curl-path")
        .arg(shim.path())
        .output()
        .expect("run baker");
    assert!(!output.status.success());
    assert!(text(&output).contains("has no price"), "{}", text(&output));
    if let Some(unauthored) = shipped_catalog()
        .archetypes()
        .find(|archetype| archetype.veo_prompt(AnimState::Idle).is_none())
    {
        let output = generate_pin(
            dir.path(),
            &unauthored.slug,
            &trap,
            &shim,
            &["--max-images", "1", "--seed", "1"],
        );
        assert!(!output.status.success());
        assert!(
            text(&output).contains("cannot be paid for"),
            "{}",
            text(&output)
        );
    }
    assert!(server.requests().is_empty());
    assert!(!dir.path().join("ledger.jsonl").exists());
}

/// Runs a paid `generate-pin` of `images` pictures from `seed` against a fake server that
/// returns `picture` each time; returns the run's directory, its unit and the request ids.
fn paid_pins(picture: &[u8], images: u32, seed: u32) -> (tempfile::TempDir, String, Vec<String>) {
    let reply = image_reply(picture);
    let server = FakeServer::start(move |_, _| Reply::json(&reply));
    let shim = CurlShim::new(&server);
    let dir = tempfile::tempdir().expect("tempdir");
    let credentials = fake_vertex_credentials(dir.path());
    let unit = authored_unit();
    let output = generate_pin(
        dir.path(),
        &unit,
        &credentials,
        &shim,
        &[
            "--max-images",
            &images.to_string(),
            "--seed",
            &seed.to_string(),
        ],
    );
    assert!(output.status.success(), "{}", text(&output));
    let requests = server.requests();
    assert_eq!(requests.len(), images as usize, "one request per picture");
    let style = style();
    for (k, request) in requests.iter().enumerate() {
        let body: Value = serde_json::from_slice(&request.body).expect("JSON body");
        assert_eq!(
            body["generationConfig"]["imageConfig"]["aspectRatio"],
            "16:9"
        );
        assert_eq!(body["generationConfig"]["imageConfig"]["imageSize"], "1K");
        assert_eq!(
            body["generationConfig"]["seed"],
            json!(seed + u32::try_from(k).expect("few pictures"))
        );
        let prompt = body["contents"][0]["parts"][0]["text"]
            .as_str()
            .expect("text");
        assert!(prompt.ends_with(&pin_ending(&style)), "{prompt}");
    }
    let ids = ledger_lines(&dir.path().join("ledger.jsonl"))
        .iter()
        .filter(|line| line["event"] == "image_downloaded")
        .map(|line| line["request_id"].as_str().expect("id").to_string())
        .collect();
    (dir, unit, ids)
}

#[test]
fn paid_pins_are_seeded_sixteen_by_nine_and_recorded_at_the_image_price() {
    let picture = subject_on(style().matte.key.srgb, (1376, 768));
    let (dir, unit, ids) = paid_pins(&picture, 2, 5);
    assert_eq!(ids.len(), 2);
    let lines = ledger_lines(&dir.path().join("ledger.jsonl"));
    let events: Vec<&str> = lines.iter().map(|l| l["event"].as_str().unwrap()).collect();
    assert_eq!(
        events,
        [
            "image_request_started",
            "image_downloaded",
            "image_request_started",
            "image_downloaded"
        ]
    );
    let current = style().style.current().id.to_string();
    for (k, started) in lines.iter().step_by(2).enumerate() {
        assert_eq!(started["kind"], "unit_pin");
        assert_eq!(started["set"], asset_baker::ledger::UNIT_PIN_SET);
        assert_eq!(started["element"], unit.as_str());
        assert_eq!(started["seed"], json!(5 + k));
        assert_eq!(started["style_version"], json!(current));
        assert_eq!(started["model"], MODEL);
    }
    for downloaded in lines.iter().skip(1).step_by(2) {
        assert_eq!(downloaded["sha256"], json!(sha256_hex(&picture)));
        assert_eq!(
            (downloaded["width"].clone(), downloaded["height"].clone()),
            (json!(1376), json!(768))
        );
        let path = PathBuf::from(downloaded["path"].as_str().unwrap());
        assert!(
            path.starts_with(dir.path().join("pins").join(&unit)),
            "{}",
            path.display()
        );
        assert_eq!(std::fs::read(&path).expect("saved"), picture);
    }
    // Each picture is a paid start at the model's price.
    let history = LedgerHistory::load(&dir.path().join("ledger.jsonl")).expect("history");
    let budget = asset_baker::budget::BudgetConfig::load(
        &shipped_assets().join(asset_baker::budget::BUDGET_FILE),
    )
    .expect("budget");
    let price = budget.price_cents(MODEL).expect("priced");
    assert_eq!(budget.spent_cents(&history).expect("spent"), 2 * price);
}

/// Plan `2026-12-03-swarm-media` Amendment 2, A2.2 item 2: `generate-pin` asks the `global`
/// location unless `--location` names another, because the image model is not served at
/// `us-central1` for this project and the tool records a failed request there as paid.
#[test]
fn generate_pin_asks_the_global_location_by_default() {
    let picture = subject_on(style().matte.key.srgb, (1376, 768));
    let reply = image_reply(&picture);
    let server = FakeServer::start(move |_, _| Reply::json(&reply));
    let shim = CurlShim::new(&server);
    let dir = tempfile::tempdir().expect("tempdir");
    let credentials = fake_vertex_credentials(dir.path());
    let unit = authored_unit();
    let default = generate_pin(
        dir.path(),
        &unit,
        &credentials,
        &shim,
        &["--max-images", "1", "--seed", "1"],
    );
    assert!(default.status.success(), "{}", text(&default));
    let explicit = generate_pin(
        dir.path(),
        &unit,
        &credentials,
        &shim,
        &[
            "--max-images",
            "1",
            "--seed",
            "2",
            "--location",
            "us-central1",
        ],
    );
    assert!(explicit.status.success(), "{}", text(&explicit));
    let paths: Vec<String> = server
        .requests()
        .into_iter()
        .map(|request| request.path)
        .collect();
    assert_eq!(paths.len(), 2, "{paths:?}");
    assert!(
        paths[0].starts_with("/aiplatform.googleapis.com/")
            && paths[0].contains("/locations/global/"),
        "the default is global: {}",
        paths[0]
    );
    assert!(
        paths[1].starts_with("/us-central1-aiplatform.googleapis.com/")
            && paths[1].contains("/locations/us-central1/"),
        "--location still chooses: {}",
        paths[1]
    );
}

#[test]
fn a_quota_refusal_is_recorded_free_and_exits_with_the_quota_status() {
    let server = FakeServer::start(|_, _| {
        Reply::status(
            429,
            r#"{"error":{"code":429,"message":"Quota exceeded","status":"RESOURCE_EXHAUSTED"}}"#,
        )
    });
    let shim = CurlShim::new(&server);
    let dir = tempfile::tempdir().expect("tempdir");
    let credentials = fake_vertex_credentials(dir.path());
    let output = generate_pin(
        dir.path(),
        &authored_unit(),
        &credentials,
        &shim,
        &["--max-images", "2", "--seed", "1"],
    );
    assert_eq!(output.status.code(), Some(3), "{}", text(&output));
    let events: Vec<String> = ledger_lines(&dir.path().join("ledger.jsonl"))
        .iter()
        .map(|line| line["event"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(events, ["image_request_started", "image_quota_refused"]);
    assert_eq!(server.requests().len(), 1, "the run stops at the refusal");
    let output_text = text(&output);
    assert!(!output_text.contains(common::cli::FAKE_VERTEX_KEY));
}

// --- install-pin --from-ledger -----------------------------------------------------------------

/// `install-pin --from-ledger` of `request` for `unit`, into `dir`'s keyframes and originals.
fn install_from_ledger(dir: &Path, unit: &str, request: &str, replace: bool) -> Output {
    let mut command = baker();
    command
        .args(["install-pin", "--unit", unit, "--from-ledger", request])
        .arg("--ledger")
        .arg(dir.join("ledger.jsonl"))
        .arg("--keyframes-dir")
        .arg(dir.join("keyframes"))
        .arg("--originals-dir")
        .arg(dir.join("originals"));
    if replace {
        command.arg("--replace");
    }
    command.output().expect("run baker")
}

#[test]
fn a_larger_picture_is_installed_scaled_to_cover_and_centre_cropped_and_recorded() {
    let picture = subject_on(style().matte.key.srgb, (1376, 768));
    let (dir, unit, ids) = paid_pins(&picture, 2, 1);
    let output = install_from_ledger(dir.path(), &unit, &ids[0], false);
    assert!(output.status.success(), "{}", text(&output));
    let pin_path = dir
        .path()
        .join("keyframes")
        .join(format!("{unit}_idle.png"));
    let pin = image::open(&pin_path).expect("the pin decodes");
    assert_eq!((pin.width(), pin.height()), (1280, 720));
    let original = image::load_from_memory(&picture).expect("original");
    assert_eq!(matches_cover_crop(&original, &pin), Ok(()));
    assert_eq!(asset_baker::prompts::check_pin(&pin_path), None);
    let kept = dir
        .path()
        .join("originals")
        .join(format!("{unit}_idle.original.png"));
    assert_eq!(std::fs::read(&kept).expect("original kept"), picture);

    let line = ledger_lines(&dir.path().join("ledger.jsonl"))
        .pop()
        .expect("a line");
    assert_eq!(line["event"], "pin_installed");
    assert_eq!(line["request_id"], ids[0].as_str());
    assert_eq!(line["slug"], unit.as_str());
    assert_eq!(line["original_sha256"], json!(sha256_hex(&picture)));
    assert_eq!(
        line["sha256"],
        json!(sha256_hex(&std::fs::read(&pin_path).unwrap()))
    );
    assert_eq!(
        (
            line["original_width"].clone(),
            line["original_height"].clone()
        ),
        (json!(1376), json!(768))
    );
    assert!(line["transform"]
        .as_str()
        .expect("a transform")
        .contains("1365x768"));
    assert_eq!(line["style_version"], json!(style().style.current().id));

    // An installed pin is replaced only on request.
    let again = install_from_ledger(dir.path(), &unit, &ids[1], false);
    assert!(!again.status.success(), "{}", text(&again));
    let replaced = install_from_ledger(dir.path(), &unit, &ids[1], true);
    assert!(replaced.status.success(), "{}", text(&replaced));
}

#[test]
fn a_1280_by_720_png_is_installed_untouched() {
    let picture = subject_on(style().matte.key.srgb, (1280, 720));
    let (dir, unit, ids) = paid_pins(&picture, 1, 1);
    let output = install_from_ledger(dir.path(), &unit, &ids[0], false);
    assert!(output.status.success(), "{}", text(&output));
    let pin_path = dir
        .path()
        .join("keyframes")
        .join(format!("{unit}_idle.png"));
    assert_eq!(std::fs::read(&pin_path).expect("pin"), picture);
    let line = ledger_lines(&dir.path().join("ledger.jsonl"))
        .pop()
        .expect("a line");
    assert_eq!(line["transform"], Value::Null);
    assert_eq!(line["sha256"], line["original_sha256"]);
}

#[test]
fn only_the_recorded_picture_of_the_named_identity_is_installed() {
    let picture = subject_on(style().matte.key.srgb, (1376, 768));
    let (dir, unit, ids) = paid_pins(&picture, 1, 1);
    let keyframes = dir.path().join("keyframes");
    // Another identity's request.
    let other = another_authored_unit(&unit);
    let output = install_from_ledger(dir.path(), &other, &ids[0], false);
    assert!(!output.status.success());
    assert!(
        text(&output).contains("is the start picture of"),
        "{}",
        text(&output)
    );
    // A request the ledger never made.
    let output = install_from_ledger(dir.path(), &unit, "no-such-run/1", false);
    assert!(!output.status.success());
    assert!(
        text(&output).contains("no image_request_started line"),
        "{}",
        text(&output)
    );
    // A picture changed after download.
    let downloaded = ledger_lines(&dir.path().join("ledger.jsonl"))
        .into_iter()
        .find(|line| line["event"] == "image_downloaded")
        .expect("downloaded");
    let path = PathBuf::from(downloaded["path"].as_str().unwrap());
    std::fs::write(&path, subject_on([0, 0, 0], (1376, 768))).expect("tamper");
    let output = install_from_ledger(dir.path(), &unit, &ids[0], false);
    assert!(!output.status.success());
    assert!(
        text(&output).contains("but the ledger recorded"),
        "{}",
        text(&output)
    );
    // Nothing was installed or recorded by any refusal.
    assert!(!keyframes.join(format!("{unit}_idle.png")).exists());
    assert!(!keyframes.join(format!("{other}_idle.png")).exists());
    assert!(ledger_lines(&dir.path().join("ledger.jsonl"))
        .iter()
        .all(|line| line["event"] != "pin_installed"));
}

#[test]
fn install_pin_takes_exactly_one_of_a_picture_and_a_ledger_request() {
    let dir = tempfile::tempdir().expect("tempdir");
    let unit = authored_unit();
    let output = baker()
        .args(["install-pin", "--unit", &unit, "--ledger"])
        .arg(dir.path().join("ledger.jsonl"))
        .output()
        .expect("run baker");
    assert!(!output.status.success());
    let output = baker()
        .args([
            "install-pin",
            "--unit",
            &unit,
            "--from-ledger",
            "r/1",
            "--pin",
        ])
        .arg(dir.path().join("p.png"))
        .arg("--ledger")
        .arg(dir.path().join("ledger.jsonl"))
        .output()
        .expect("run baker");
    assert!(!output.status.success());
}
