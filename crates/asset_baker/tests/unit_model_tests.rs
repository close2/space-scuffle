//! The provenance of the 3D look's unit models (`assets/models/`, `tools/unit_models/`): every
//! shipped file is the one its record names, and nothing else lies there.

#![allow(clippy::expect_used)]

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use asset_baker::ledger::sha256_file;
use serde::Deserialize;

/// `assets/models/provenance.ron`, as `reduce.py` writes it.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Provenance {
    origin: String,
    repository: String,
    commit: String,
    triangles: u32,
    atlas_side: u32,
    models: BTreeMap<String, ModelSource>,
}

/// One model's source and the hashes of what was made from it.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ModelSource {
    source: String,
    source_sha256: String,
    model_sha256: String,
    atlas_sha256: String,
}

#[test]
fn every_shipped_unit_model_is_the_one_its_provenance_names() {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/models");
    let text = std::fs::read_to_string(directory.join("provenance.ron")).expect("a record");
    let record: Provenance = ron::from_str(&text).expect("a provenance record");
    assert!(!record.origin.is_empty() && record.repository.contains("space-scuffle-3d-models"));
    assert_eq!(record.commit.len(), 40);
    assert!(record.triangles > 0 && record.atlas_side.is_power_of_two());

    let mut named = BTreeSet::from(["provenance.ron".to_owned()]);
    for (name, model) in &record.models {
        assert!(!model.source.is_empty() && model.source_sha256.len() == 64);
        for (kind, sha256) in [
            ("unitmodel", &model.model_sha256),
            ("png", &model.atlas_sha256),
        ] {
            let file = format!("{name}.{kind}");
            let found = sha256_file(&directory.join(&file)).expect("a shipped file");
            assert_eq!(&found, sha256, "{file}");
            named.insert(file);
        }
    }
    let shipped: BTreeSet<String> = std::fs::read_dir(&directory)
        .expect("the directory")
        .map(|entry| {
            entry
                .expect("an entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    assert_eq!(shipped, named);
}
