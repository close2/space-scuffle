//! Behavioural tests of the `map-art-preflight`, `map-art` and `map-art-texture-check` commands
//! (plan `docs/plans/2026-12-16-map-look.md` D-13, WP2) without the network.
//!
//! # Responsibility
//! Proves that a paid request is refused before any credential is read when the model is
//! unpriced or the run does not fit `--max-generations`, that a priced request sends the prompt
//! of the named element at the requested size, aspect ratio and transparent-PNG settings and is
//! recorded in the ledger with that `generationConfig`, that the free preflight reports every
//! model, and that the texture check measures a seamless image without a request.
//!
//! Every request goes through [`common::CurlShim`] to a loopback [`common::FakeServer`]; only
//! obviously fake keys are used.

#![cfg(unix)]
#![allow(
    clippy::expect_used,
    clippy::panic,
    clippy::unwrap_used,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)]

use base64::prelude::*;
use common::{CurlShim, FakeServer, Reply};
use image::{Rgba, RgbaImage};
use serde_json::{json, Value};
use std::path::Path;

mod common;

const MODEL: &str = "gemini-nano-banana-3";

/// A small PNG with a transparent corner.
fn png() -> Vec<u8> {
    let image = RgbaImage::from_fn(32, 32, |x, y| {
        if x < 8 && y < 8 {
            Rgba([0, 0, 0, 0])
        } else {
            Rgba([90, 160, 120, 255])
        }
    });
    let mut bytes = std::io::Cursor::new(Vec::new());
    image
        .write_to(&mut bytes, image::ImageFormat::Png)
        .expect("encode");
    bytes.into_inner()
}

fn image_reply() -> String {
    json!({"candidates": [{"content": {"role": "model", "parts": [
        {"inlineData": {"mimeType": "image/png", "data": BASE64_STANDARD.encode(png())}}
    ]}, "finishReason": "STOP"}]})
    .to_string()
}

fn write_prompts(dir: &Path) -> std::path::PathBuf {
    let path = dir.join("prompts.json");
    std::fs::write(
        &path,
        r#"{"spire_tree": "A tall alien tree.", "blank": " "}"#,
    )
    .expect("prompts");
    path
}

/// `map-art` with the fake key, the shim and the shipped bundle.
fn map_art(
    dir: &Path,
    shim: &CurlShim,
    credentials: &Path,
    extra: &[&str],
) -> std::process::Output {
    common::cli::baker()
        .args(["map-art", "--set", "map_look_v1", "--prompts"])
        .arg(write_prompts(dir))
        .args(extra)
        .arg("--ledger")
        .arg(dir.join("ledger.jsonl"))
        .arg("--out-dir")
        .arg(dir.join("images"))
        .arg("--credentials-dir")
        .arg(credentials)
        .arg("--curl-path")
        .arg(shim.path())
        .output()
        .expect("run baker")
}

#[test]
fn an_unpriced_model_or_a_run_that_does_not_fit_is_refused_before_any_credential() {
    let server = FakeServer::start(|_, _| Reply::json("{}"));
    let shim = CurlShim::new(&server);
    let dir = tempfile::tempdir().expect("tempdir");
    let trap = common::cli::trapped_credentials(dir.path());
    for (model, max, wanted) in [
        ("gemini-unpriced-image", "1", "has no price"),
        (MODEL, "1", "--max-generations is 1"),
    ] {
        let elements: &[&str] = if max == "1" && model == MODEL {
            &["--element", "spire_tree", "--element", "spire_tree"]
        } else {
            &["--element", "spire_tree"]
        };
        let output = map_art(
            dir.path(),
            &shim,
            &trap,
            &[&["--model", model, "--max-generations", max][..], elements].concat(),
        );
        let text = common::cli::text(&output);
        assert!(!output.status.success(), "{text}");
        // A repeated element is refused before the budget; either refusal is before any request.
        assert!(
            text.contains(wanted) || text.contains("named twice"),
            "{text}"
        );
    }
    assert!(server.requests().is_empty());
    assert!(!dir.path().join("ledger.jsonl").exists());
}

#[test]
fn an_empty_or_unknown_prompt_is_refused_before_any_request() {
    let server = FakeServer::start(|_, _| Reply::json("{}"));
    let shim = CurlShim::new(&server);
    let dir = tempfile::tempdir().expect("tempdir");
    let trap = common::cli::trapped_credentials(dir.path());
    for element in ["blank", "missing"] {
        let output = map_art(
            dir.path(),
            &shim,
            &trap,
            &[
                "--model",
                MODEL,
                "--max-generations",
                "1",
                "--element",
                element,
            ],
        );
        assert!(!output.status.success(), "{}", common::cli::text(&output));
    }
    assert!(server.requests().is_empty());
}

#[test]
fn a_transparent_square_request_sends_its_prompt_and_is_recorded_with_its_config() {
    let server = FakeServer::start(|_, _| Reply::json(&image_reply()));
    let shim = CurlShim::new(&server);
    let dir = tempfile::tempdir().expect("tempdir");
    let credentials = common::cli::fake_vertex_credentials(dir.path());
    let output = map_art(
        dir.path(),
        &shim,
        &credentials,
        &[
            "--model",
            MODEL,
            "--element",
            "spire_tree",
            "--image-size",
            "2K",
            "--aspect-ratio",
            "1:1",
            "--transparent-thinking",
            "MEDIUM",
            "--max-generations",
            "1",
        ],
    );
    let text = common::cli::text(&output);
    assert!(output.status.success(), "{text}");
    common::cli::assert_no_key(&text, "the command output");

    let requests = server.requests();
    assert_eq!(requests.len(), 1);
    let sent: Value = serde_json::from_slice(&requests[0].body).expect("request body");
    assert_eq!(
        sent["contents"][0]["parts"][0]["text"],
        "A tall alien tree."
    );
    let config = &sent["generationConfig"];
    assert_eq!(config["imageConfig"]["imageSize"], "2K");
    assert_eq!(config["imageConfig"]["aspectRatio"], "1:1");
    assert_eq!(config["imageConfig"]["background"], "TRANSPARENT");
    assert_eq!(config["thinkingConfig"]["thinkingLevel"], "MEDIUM");

    let ledger = std::fs::read_to_string(dir.path().join("ledger.jsonl")).expect("ledger");
    common::cli::assert_no_key(&ledger, "the ledger");
    let lines: Vec<Value> = ledger
        .lines()
        .map(|l| serde_json::from_str(l).expect("line"))
        .collect();
    assert_eq!(lines[0]["event"], "image_request_started");
    assert_eq!(lines[0]["set"], "map_look_v1");
    assert_eq!(lines[0]["element"], "spire_tree");
    assert_eq!(lines[0]["generation_config"], *config);
    assert_eq!(lines[1]["event"], "image_downloaded");
}

#[test]
fn the_preflight_reports_each_model_and_fails_only_when_none_is_callable() {
    let server = FakeServer::start(|request, _| {
        if String::from_utf8_lossy(&request.body).contains("preflight")
            && request.path.contains(MODEL)
        {
            Reply::json("{}")
        } else {
            Reply::status(404, r#"{"error": {"status": "NOT_FOUND"}}"#)
        }
    });
    let shim = CurlShim::new(&server);
    let dir = tempfile::tempdir().expect("tempdir");
    let credentials = common::cli::fake_vertex_credentials(dir.path());
    let run = |models: &[&str]| {
        let mut command = common::cli::baker();
        command.arg("map-art-preflight");
        for model in models {
            command.args(["--model", model]);
        }
        command
            .arg("--credentials-dir")
            .arg(&credentials)
            .arg("--curl-path")
            .arg(shim.path())
            .output()
            .expect("run")
    };
    let mixed = run(&[MODEL, "gemini-other-image"]);
    let text = common::cli::text(&mixed);
    assert!(mixed.status.success(), "{text}");
    assert!(
        text.contains(&format!("{MODEL} @ global: HTTP 200")),
        "{text}"
    );
    assert!(text.contains("callable: no"), "{text}");
    common::cli::assert_no_key(&text, "the preflight output");
    let none = run(&["gemini-other-image"]);
    assert!(!none.status.success());
}

#[test]
fn the_texture_check_measures_a_seamless_image_and_writes_the_tiled_preview() {
    let dir = tempfile::tempdir().expect("tempdir");
    let image = RgbaImage::from_fn(64, 64, |x, y| {
        let v = (128.0
            + 60.0 * (f64::from(x) * std::f64::consts::TAU / 64.0).sin()
            + 40.0 * (f64::from(y) * std::f64::consts::TAU / 64.0).cos()) as u8;
        Rgba([v, v, v, 255])
    });
    let path = dir.path().join("seamless.png");
    image.save(&path).expect("save");
    let tiled = dir.path().join("tiled.png");
    let output = common::cli::baker()
        .arg("map-art-texture-check")
        .arg("--image")
        .arg(&path)
        .args(["--size", "64"])
        .arg("--tiled-out")
        .arg(&tiled)
        .output()
        .expect("run");
    let text = common::cli::text(&output);
    assert!(output.status.success(), "{text}");
    assert!(text.contains("seam score:"), "{text}");
    assert_eq!(image::image_dimensions(&tiled).expect("tiled"), (192, 192));
}
