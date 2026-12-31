//! The origin of the game's sounds (`assets/audio/`, `tools/sounds/`): every clip that is shipped is
//! the one its record names, has a licence, and is played; and nothing is recorded or played that is
//! not there.

#![allow(clippy::expect_used)]

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use asset_baker::ledger::sha256_file;
use serde::Deserialize;

/// `assets/audio/origins.json`, as `take_in.py` writes it.
#[derive(Deserialize)]
struct Origins {
    repository: String,
    clips: BTreeMap<String, Origin>,
}

/// Where one clip is from.
#[derive(Deserialize)]
struct Origin {
    ogg_sha256: String,
    wav_sha256: String,
    commit: String,
    file: String,
    tool: String,
    prompt: String,
    source: String,
    licence: String,
}

/// The part of `assets/catalog/sounds.ron` that names files; the client checks the rest.
#[derive(Deserialize)]
struct Catalog {
    sounds: Vec<Sound>,
}

/// One entry of it.
#[derive(Deserialize)]
struct Sound {
    files: Vec<String>,
}

/// The files under `directory`, relative to `root`, with `/` between the parts.
fn files_under(root: &Path, directory: &Path, found: &mut BTreeSet<String>) {
    for entry in std::fs::read_dir(directory).expect("a directory") {
        let path = entry.expect("an entry").path();
        if path.is_dir() {
            files_under(root, &path, found);
        } else {
            let parts = path.strip_prefix(root).expect("inside the root").iter();
            let parts: Vec<_> = parts.map(|part| part.to_string_lossy()).collect();
            found.insert(parts.join("/"));
        }
    }
}

#[test]
fn every_shipped_clip_has_an_origin_and_a_use() {
    let assets: PathBuf = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let audio = assets.join("audio");
    let text = std::fs::read_to_string(audio.join("origins.json")).expect("a record");
    let origins: Origins = serde_json::from_str(&text).expect("a record of origins");
    assert!(origins
        .repository
        .ends_with("close2/space-scuffle-media-pipeline"));
    for (name, origin) in &origins.clips {
        let found = sha256_file(&audio.join(name)).expect("a shipped clip");
        assert_eq!(found, origin.ogg_sha256, "{name}");
        assert!(
            origin.wav_sha256.len() == 64 && origin.commit.len() == 40,
            "{name}"
        );
        assert!(origin.file.starts_with("audio/"), "{name}");
        assert!(
            !origin.tool.is_empty() && !origin.licence.is_empty(),
            "{name}"
        );
        assert!(
            !origin.source.is_empty() || !origin.prompt.is_empty(),
            "{name}"
        );
    }

    let mut shipped = BTreeSet::new();
    files_under(&audio, &audio, &mut shipped);
    for beside in ["README.md", "origins.json"] {
        assert!(shipped.remove(beside), "{beside}");
    }
    let recorded: BTreeSet<String> = origins.clips.into_keys().collect();
    assert_eq!(shipped, recorded, "files and assets/audio/origins.json");

    let text = std::fs::read_to_string(assets.join("catalog/sounds.ron")).expect("the catalog");
    let catalog: Catalog = ron::from_str(&text).expect("a catalog of sounds");
    let played: BTreeSet<String> = catalog.sounds.into_iter().flat_map(|s| s.files).collect();
    assert_eq!(shipped, played, "files and assets/catalog/sounds.ron");
}
