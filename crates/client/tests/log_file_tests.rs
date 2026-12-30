//! The log file of a start, through the game's own plugins: what the log and a panic leave in it.
//!
//! One test, because the log and what is done about a panic belong to the whole process.

use std::time::SystemTime;

use bevy::log::{info, warn, LogPlugin};
use bevy::prelude::App;
use client::log_file::{layer, LogFile};

type TestResult = Result<(), Box<dyn std::error::Error>>;

#[test]
fn the_log_and_a_panic_are_in_the_file_when_the_game_is_gone() -> TestResult {
    let folder = tempfile::tempdir()?;
    let log = LogFile::within(&folder.path().join("space-scuffle"), SystemTime::now())?;
    log.note_panics();
    let mut app = App::new();
    app.insert_resource(log.clone());
    // As `GamePresentationPlugins` has it, whose other plugins open a window.
    app.add_plugins(LogPlugin {
        custom_layer: layer,
        ..LogPlugin::default()
    });

    info!("a line for the file");
    warn!("joined 203.0.113.77:7250");
    let ended = std::thread::Builder::new()
        .name("a worker".into())
        .spawn(|| {
            let nothing: [u8; 0] = [];
            nothing[std::hint::black_box(3)]
        })?
        .join();
    assert!(ended.is_err());

    // The panic has waited for the file, so nothing is flushed here.
    let text = std::fs::read_to_string(log.path())?;
    let mut lines = text.lines();
    assert!(lines
        .next()
        .is_some_and(|line| line.contains("Space Scuffle, commit ")));
    assert!(lines
        .next()
        .is_some_and(|line| line.contains(std::env::consts::OS)));
    assert!(
        text.contains(" INFO log_file_tests: a line for the file\n"),
        "{text}"
    );
    assert!(
        text.contains(" WARN log_file_tests: joined 203.0.…:7250\n"),
        "{text}"
    );
    assert!(
        text.contains(" ERROR thread 'a worker' panicked at "),
        "{text}"
    );
    assert!(text.contains("log_file_tests.rs:"), "{text}");
    assert!(text.contains("the index is 3"), "{text}");
    assert!(!text.contains('\u{1b}'), "colours: {text}");
    Ok(())
}
