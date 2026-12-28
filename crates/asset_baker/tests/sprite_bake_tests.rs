//! Neutral stills with real transparency end to end (plan
//! `docs/plans/2026-12-16-neutral-images-with-alpha.md`, T-1 to T-3 and Amendment 1).
//!
//! # Responsibility
//! Proves through the public API and the built binary that:
//! - the still checks P-S1 to P-S5 pass the real fixture and refuse each of its mutations with
//!   the typed error and the measured value (T-1);
//! - `import-still` records a Flow still of a media checkout as exactly one free
//!   `external_still_downloaded` line, refuses the same bytes a second time and a still outside
//!   the checkout (T-3);
//! - `bake-sprite` writes the sprite and its record from the line, the record cites the line,
//!   and the re-bake of `verify-media` gives the same bytes (T-3, T-6);
//! - `generate-still` asks for a 16:9 2K transparent PNG with no seed, records each request with
//!   the `generationConfig` sent, and saves `<id>_c<k>.png`.
//!
//! # Fixtures
//! `tests/fixtures/still/ossuary_c1.png` is real: the g3 keyframe
//! `raw/keyframes_g3/alchemical_ossuary_idle.png` of the media repository (commit
//! `1301eac5d0ae6bc70270d4f88f99db9b5a126774`, SHA-256
//! `4a4707075626aa6f906ad097841a76c7e0d9a15f4d433576ada816f4bd5916e5`), scaled to 640×360 by
//! `asset_baker resample-still` (the bake's own resampler). Mutations are made in memory. No
//! paid request is made: `generate-still` goes through [`common::CurlShim`] to a loopback
//! [`common::FakeServer`] with an obviously fake key. Nothing reaches `assets/` (charter §1.2).

#![cfg(unix)]
#![allow(
    clippy::doc_markdown,
    clippy::expect_used,
    clippy::panic,
    clippy::unwrap_used
)]

mod common;

use asset_baker::ledger::{read_ledger_numbered, sha256_hex};
use asset_baker::sprite_bake::{
    load_provenance, rebake_sprite, sprite_records, verify_sprite, SpriteAnchor,
};
use asset_baker::still::{check_still, read_still, StillError};
use asset_baker::still_handin::{check_still_prompt, find_still_line};
use asset_baker::MediaStyle;
use base64::prelude::*;
use common::cli::{baker, fake_vertex_credentials, shipped_assets, text};
use common::{CurlShim, FakeServer, Reply};
use image::{Rgba, RgbaImage};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

/// A commit id for the temporary media checkouts.
const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/still/ossuary_c1.png")
}

fn style() -> MediaStyle {
    MediaStyle::load(&shipped_assets()).expect("the shipped style loads")
}

/// The full prompt of a test still: a subject, a space and the g3 still text.
fn prompt(style: &MediaStyle) -> String {
    let ending = style.style.pin_text("g3").expect("g3 has a still text");
    format!("A small gothic chapel of grey stone. {ending}")
}

fn ledger_lines(path: &Path) -> Vec<Value> {
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .map(|line| serde_json::from_str(line).expect("JSON line"))
        .collect()
}

/// A media checkout in a temporary directory with the fixture as `raw/neutral_g3/<id>_c1.png`,
/// its request list and its log.
fn checkout(id: &str) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().expect("tempdir");
    let folder = dir.path().join("media/raw/neutral_g3");
    std::fs::create_dir_all(&folder).expect("folder");
    let still = folder.join(format!("{id}_c1.png"));
    std::fs::copy(fixture(), &still).expect("copy fixture");
    let requests = json!({ id: { "prompt": prompt(&style()), "catalog_entry": "mineral" } });
    std::fs::write(folder.join("prompts.json"), requests.to_string()).expect("prompts");
    std::fs::write(
        folder.join("log.md"),
        format!("{id}_c1.png | Nano Banana 3 (Flow, 2K, x1, thinking medium) | text | 40s | 2026-12-16T10:00:00Z\n"),
    )
    .expect("log");
    (dir, still)
}

fn import(dir: &Path, still: &Path) -> std::process::Output {
    baker()
        .args(["import-still", "--agent", "test"])
        .arg("--still")
        .arg(still)
        .arg("--media-source")
        .arg(format!("{}={COMMIT}", dir.join("media").display()))
        .arg("--ledger")
        .arg(dir.join("ledger.jsonl"))
        .output()
        .expect("run baker")
}

// --- T-1 ------------------------------------------------------------------------------------

#[test]
fn the_real_fixture_passes_and_each_mutation_is_refused_with_its_measure() {
    let limits = style().stills.limits;
    let (_, still) = read_still(&fixture()).expect("fixture reads");
    check_still(&still, &limits).expect("the real keyframe passes P-S1 to P-S5");

    let mut flat = still.clone();
    flat.pixels_mut().for_each(|p| p[3] = 255);
    assert!(matches!(
        check_still(&flat, &limits),
        Err(StillError::TooFewClear {
            measured_ppm: 0,
            ..
        })
    ));

    let mut shifted = still.clone();
    shifted.put_pixel(0, 180, Rgba([40, 40, 40, 255]));
    assert!(matches!(
        check_still(&shifted, &limits),
        Err(StillError::MarginNotClear { max_alpha: 255, .. })
    ));

    let mut second = still.clone();
    for y in 20..60 {
        for x in 20..60 {
            second.put_pixel(x, y, Rgba([200, 30, 30, 255]));
        }
    }
    assert!(matches!(
        check_still(&second, &limits),
        Err(StillError::StrayMatter { .. })
    ));

    let mut veiled = still.clone();
    veiled
        .pixels_mut()
        .filter(|p| p[3] <= limits.clear_alpha_max)
        .for_each(|p| *p = Rgba([128, 128, 128, 60]));
    // The veil fills the margin too; keep the margin clear so P-S4 is the check that refuses.
    let (w, h) = veiled.dimensions();
    for (x, y, p) in veiled.enumerate_pixels_mut() {
        if x < 8 || y < 8 || x + 8 >= w || y + 8 >= h {
            *p = Rgba([0, 0, 0, 0]);
        }
    }
    assert!(matches!(
        check_still(&veiled, &limits),
        Err(StillError::TooFewClear { .. } | StillError::SoftResidue { .. })
    ));

    let mut premultiplied = still;
    for p in premultiplied.pixels_mut() {
        let a = u32::from(p[3]);
        for c in 0..3 {
            p[c] = u8::try_from(u32::from(p[c]) * a / 255).expect("byte");
        }
    }
    assert!(matches!(
        check_still(&premultiplied, &limits),
        Err(StillError::Premultiplied { .. })
    ));
}

#[test]
fn an_rgb_png_is_refused_as_having_no_alpha_channel() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("flat.png");
    image::DynamicImage::ImageRgba8(read_still(&fixture()).expect("reads").1)
        .to_rgb8()
        .save(&path)
        .expect("save");
    assert!(matches!(
        read_still(&path),
        Err(StillError::NotRgba8 { .. })
    ));
}

// --- T-3: import-still and bake-sprite ------------------------------------------------------

#[test]
fn import_still_writes_one_free_line_and_refuses_the_same_bytes_twice() {
    let (dir, still) = checkout("chapel");
    let output = import(dir.path(), &still);
    assert!(output.status.success(), "{}", text(&output));
    let lines = ledger_lines(&dir.path().join("ledger.jsonl"));
    assert_eq!(lines.len(), 1);
    let line = &lines[0];
    assert_eq!(line["event"], "external_still_downloaded");
    assert_eq!(line["catalog_entry"], "mineral");
    assert_eq!(
        line["model"],
        "Nano Banana 3 (Flow, 2K, x1, thinking medium)"
    );
    assert_eq!(line["media_commit"], COMMIT);
    assert_eq!(line["media_path"], "raw/neutral_g3/chapel_c1.png");
    assert_eq!(line["cost_usd_cents"], 0);
    assert_eq!(line["style_version"], "g3");
    assert_eq!(
        line["sha256"],
        json!(sha256_hex(&std::fs::read(&still).unwrap()))
    );
    assert_eq!(
        (line["width"].clone(), line["height"].clone()),
        (json!(640), json!(360))
    );

    let again = import(dir.path(), &still);
    assert!(!again.status.success());
    assert!(
        text(&again).contains("already recorded"),
        "{}",
        text(&again)
    );
    assert_eq!(ledger_lines(&dir.path().join("ledger.jsonl")).len(), 1);
}

#[test]
fn a_still_without_its_log_line_or_outside_the_checkout_is_refused() {
    let (dir, still) = checkout("chapel");
    std::fs::write(still.with_file_name("log.md"), "").expect("empty log");
    let output = import(dir.path(), &still);
    assert!(!output.status.success());
    assert!(
        text(&output).contains("exactly one well-formed line"),
        "{}",
        text(&output)
    );

    let outside = dir.path().join("chapel_c1.png");
    std::fs::copy(fixture(), &outside).expect("copy");
    let output = import(dir.path(), &outside);
    assert!(!output.status.success());
    assert!(
        text(&output).contains("not inside the media checkout"),
        "{}",
        text(&output)
    );
    assert_eq!(
        ledger_lines(&dir.path().join("ledger.jsonl")),
        Vec::<Value>::new()
    );
}

#[test]
fn bake_sprite_writes_the_sprite_and_a_record_that_re_bakes_byte_for_byte() {
    let (dir, still) = checkout("chapel");
    assert!(import(dir.path(), &still).status.success());
    let out = dir.path().join("sprites");
    let bake = |entry: &str| {
        baker()
            .args(["bake-sprite", "--name", "chapel", "--catalog-entry", entry])
            .arg("--still")
            .arg(&still)
            .arg("--media-source")
            .arg(format!("{}={COMMIT}", dir.path().join("media").display()))
            .arg("--ledger")
            .arg(dir.path().join("ledger.jsonl"))
            .arg("--out-dir")
            .arg(&out)
            .output()
            .expect("run baker")
    };
    let wrong = bake("gas");
    assert!(!wrong.status.success());
    assert!(
        text(&wrong).contains("is for 'mineral'"),
        "{}",
        text(&wrong)
    );

    let output = bake("mineral");
    assert!(output.status.success(), "{}", text(&output));
    let record_path = out.join("chapel.provenance.ron");
    let record = load_provenance(&record_path).expect("strict record");
    let sprite = std::fs::read(out.join("chapel.png")).expect("sprite");
    assert_eq!(record.sprite_sha256, sha256_hex(&sprite));
    assert_eq!(record.catalog_entry, "mineral");
    assert_eq!(record.source.media.commit.as_deref(), Some(COMMIT));
    assert_eq!(record.source.media.path, "raw/neutral_g3/chapel_c1.png");
    assert_eq!(record.source.ledger_line, 1);
    assert_eq!(
        record.source.prompt_sha256,
        sha256_hex(prompt(&style()).as_bytes())
    );
    assert_eq!(record.bake.anchor, SpriteAnchor::BottomCentre);
    assert_eq!(record.bake.size_px, style().stills.bake.size_px);
    let decoded = image::load_from_memory(&sprite).expect("decodes");
    let rgba: RgbaImage = match decoded {
        image::DynamicImage::ImageRgba8(rgba) => rgba,
        other => panic!("sprite is {:?}", other.color()),
    };
    assert!(rgba.enumerate_pixels().all(|(x, y, p)| {
        let edge = x == 0 || y == 0 || x + 1 == rgba.width() || y + 1 == rgba.height();
        !edge || p[3] == 0
    }));
    assert!(rgba.pixels().any(|p| p[3] == 255));

    // T-6: the re-bake from a checkout at the record's commit gives the same bytes.
    let checkouts = dir.path().join("checkouts");
    std::fs::create_dir_all(&checkouts).expect("checkouts");
    std::os::unix::fs::symlink(dir.path().join("media"), checkouts.join(COMMIT)).expect("link");
    assert_eq!(
        rebake_sprite(&record, &checkouts.join(COMMIT)).expect("re-bakes"),
        sprite
    );
    assert_eq!(
        verify_sprite(&record_path, &record, &checkouts),
        Vec::<String>::new()
    );
    std::fs::write(out.join("chapel.png"), b"tampered").expect("tamper");
    assert_ne!(
        verify_sprite(&record_path, &record, &checkouts),
        Vec::<String>::new()
    );
}

/// A picture of the image API ships before the media repository's owner files it: its record
/// names no commit, and `verify-media` still checks the committed sprite.
#[test]
fn a_still_that_is_not_filed_yet_bakes_the_same_sprite_and_says_so() {
    let (dir, still) = checkout("chapel");
    assert!(import(dir.path(), &still).status.success());
    let out = dir.path().join("sprites");
    let output = baker()
        .args(["bake-sprite", "--name", "chapel"])
        .args(["--catalog-entry", "mineral", "--still"])
        .arg(&still)
        .arg("--unfiled-media")
        .arg(dir.path().join("media"))
        .arg("--ledger")
        .arg(dir.path().join("ledger.jsonl"))
        .arg("--out-dir")
        .arg(&out)
        .output()
        .expect("run baker");
    assert!(output.status.success(), "{}", text(&output));
    let record_path = out.join("chapel.provenance.ron");
    let record = load_provenance(&record_path).expect("strict record");
    assert_eq!(record.source.media.commit, None);
    assert_eq!(record.source.media.path, "raw/neutral_g3/chapel_c1.png");
    assert_eq!(
        rebake_sprite(&record, &dir.path().join("media")).expect("re-bakes"),
        std::fs::read(out.join("chapel.png")).expect("sprite")
    );
    let checkouts = dir.path().join("none");
    assert_eq!(
        verify_sprite(&record_path, &record, &checkouts),
        Vec::<String>::new()
    );
    std::fs::write(out.join("chapel.png"), b"tampered").expect("tamper");
    assert_eq!(verify_sprite(&record_path, &record, &checkouts).len(), 1);
}

/// An entry of the shipped `map_entity_visuals.ron` as this test reads it.
#[derive(serde::Deserialize)]
struct ShippedEntry {
    sprites: Vec<String>,
    prompt: String,
}

/// The billboard entries of the shipped `map_entity_visuals.ron`.
#[derive(serde::Deserialize)]
struct ShippedVisuals {
    mineral: ShippedEntry,
    gas: ShippedEntry,
    watchtower: ShippedEntry,
}

/// T-4 and T-5: every map-object sprite the game draws is the recorded bake of a download the
/// ledger holds, made for that entry from the prompt the catalog shows.
#[test]
fn every_shipped_map_object_sprite_has_its_record_and_ledger_line() {
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let catalog = std::fs::read_to_string(assets.join("catalog/map_entity_visuals.ron"))
        .expect("the visual catalog");
    let visuals: ShippedVisuals = ron::from_str(&catalog).expect("the visual catalog parses");
    let ledger = read_ledger_numbered(&assets.join("../docs/evidence/veo/ledger.jsonl"))
        .expect("the shipped ledger");
    let style = style();
    let mut drawn = 0;
    for (entry, visual) in [
        ("mineral", &visuals.mineral),
        ("gas", &visuals.gas),
        ("watchtower", &visuals.watchtower),
    ] {
        check_still_prompt(&style.style, "g3", entry, &visual.prompt).expect("the g3 still text");
        for sprite in &visual.sprites {
            let path = assets.join(sprite);
            let record = load_provenance(&path.with_extension("provenance.ron")).expect(sprite);
            let bytes = std::fs::read(&path).expect(sprite);
            assert_eq!(record.sprite_sha256, sha256_hex(&bytes), "{sprite}");
            assert_eq!(record.catalog_entry, entry, "{sprite}");
            let line = find_still_line(&ledger, &record.source.sha256).expect(sprite);
            assert_eq!(line.line, record.source.ledger_line, "{sprite}");
            assert_eq!(line.catalog_entry, entry, "{sprite}");
            assert_eq!(line.prompt, visual.prompt, "{sprite}");
            drawn += 1;
        }
    }
    let records = sprite_records(&assets.join("textures/map_entities")).expect("records");
    assert_eq!(records.len(), drawn, "a record without a drawn sprite");
}

#[test]
fn bake_sprite_refuses_a_still_the_ledger_never_recorded() {
    let (dir, still) = checkout("chapel");
    let output = baker()
        .args([
            "bake-sprite",
            "--name",
            "chapel",
            "--catalog-entry",
            "mineral",
        ])
        .arg("--still")
        .arg(&still)
        .arg("--media-source")
        .arg(format!("{}={COMMIT}", dir.path().join("media").display()))
        .arg("--ledger")
        .arg(dir.path().join("ledger.jsonl"))
        .arg("--out-dir")
        .arg(dir.path().join("sprites"))
        .output()
        .expect("run baker");
    assert!(!output.status.success());
    assert!(
        text(&output).contains("no ledger line"),
        "{}",
        text(&output)
    );
    assert!(!dir.path().join("sprites").exists());
}

// --- generate-still (Amendment 1) -------------------------------------------------------------

#[test]
fn generate_still_asks_for_a_transparent_png_and_records_the_settings_sent() {
    let picture = std::fs::read(fixture()).expect("fixture");
    let reply = json!({"candidates": [{"content": {"role": "model", "parts": [
        {"inlineData": {"mimeType": "image/png", "data": "AAAA"}, "thought": true},
        {"inlineData": {"mimeType": "image/png", "data": BASE64_STANDARD.encode(&picture)}}
    ]}, "finishReason": "STOP"}]})
    .to_string();
    let server = FakeServer::start(move |_, _| Reply::json(&reply));
    let shim = CurlShim::new(&server);
    let dir = tempfile::tempdir().expect("tempdir");
    let credentials = fake_vertex_credentials(dir.path());
    let requests = dir.path().join("neutral_g3.json");
    std::fs::write(
        &requests,
        json!({"chapel": {"prompt": prompt(&style()), "catalog_entry": "mineral"}}).to_string(),
    )
    .expect("requests");
    let output = baker()
        .args(["generate-still", "--id", "chapel", "--candidates", "2"])
        .arg("--requests")
        .arg(&requests)
        .arg("--ledger")
        .arg(dir.path().join("ledger.jsonl"))
        .arg("--out-dir")
        .arg(dir.path().join("raw"))
        .arg("--credentials-dir")
        .arg(&credentials)
        .arg("--curl-path")
        .arg(shim.path())
        .output()
        .expect("run baker");
    assert!(output.status.success(), "{}", text(&output));
    for request in server.requests() {
        let body: Value = serde_json::from_slice(&request.body).expect("JSON body");
        let config = &body["generationConfig"];
        assert_eq!(config["imageConfig"]["aspectRatio"], "16:9");
        assert_eq!(config["imageConfig"]["imageSize"], "2K");
        assert_eq!(config["imageConfig"]["background"], "TRANSPARENT");
        assert_eq!(
            config["imageConfig"]["imageOutputOptions"]["mimeType"],
            "image/png"
        );
        assert_eq!(config["thinkingConfig"]["thinkingLevel"], "MEDIUM");
        assert!(config.get("seed").is_none(), "the service refuses a seed");
        assert!(
            request.path.contains("/locations/global/"),
            "{}",
            request.path
        );
        assert!(
            request.path.contains("gemini-nano-banana-3"),
            "{}",
            request.path
        );
    }
    for k in 1..=2 {
        let saved = dir.path().join(format!("raw/chapel_c{k}.png"));
        assert_eq!(
            std::fs::read(&saved).expect("saved"),
            picture,
            "the final, not the thought"
        );
    }
    let lines = ledger_lines(&dir.path().join("ledger.jsonl"));
    let started = &lines[0];
    assert_eq!(started["event"], "image_request_started");
    assert_eq!(started["kind"], "neutral_still");
    assert_eq!(started["set"], asset_baker::ledger::NEUTRAL_STILL_SET);
    assert_eq!(started["element"], "mineral");
    assert_eq!(started["style_version"], "g3");
    assert_eq!(
        started["generation_config"]["imageConfig"]["background"],
        "TRANSPARENT"
    );
    let numbered = read_ledger_numbered(&dir.path().join("ledger.jsonl")).expect("ledger");
    let line =
        find_still_line(&numbered, &sha256_hex(&picture)).expect("the download is a still line");
    assert_eq!(line.catalog_entry, "mineral");
    assert!(
        line.generator.starts_with("gemini-nano-banana-3 ("),
        "{}",
        line.generator
    );
    assert!(
        line.generator.contains("background TRANSPARENT"),
        "{}",
        line.generator
    );
}
