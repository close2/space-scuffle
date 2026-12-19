//! Exact-media admission and truthful read-only audit through public APIs.
//!
//! Real checked-in files establish availability; tiny test PNGs exercise only
//! malformed-input algorithms and never serve as game or visual acceptance art.

use asset_baker::{
    media::{
        load_unit_media, media_paths, read_unit_media, require_action, MediaLoadError,
        TextureLimits,
    },
    media_audit::{audit_media, AuditInputs, MediaAuditRecord, MediaAuditStatus},
    placeholders::{PlaceholderList, PLACEHOLDER_LIST_FILE},
    provenance::{RequiredSet, REQUIRED_SET_FILE},
    ActionSlice, FlipbookAtlasMeta, FlipbookLayout,
};
use sim_core::catalog::RuntimeCatalogs;
use sim_types::AnimState;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets")
}

fn fixture() -> FlipbookAtlasMeta {
    FlipbookAtlasMeta {
        name: "fixture_identity".into(),
        frame_width: 2,
        frame_height: 2,
        fps: 12,
        total_frames: 2,
        layout: FlipbookLayout::VerticalStrip,
        damaged: BTreeMap::new(),
        morphs: BTreeMap::new(),
        actions: BTreeMap::from([(
            AnimState::Idle,
            ActionSlice {
                start_frame: 0,
                frame_count: 2,
                looping: true,
                hold_last_frame: false,
                duration_ms: None,
            },
        )]),
        alpha: asset_baker::manifest::AtlasAlpha::Opaque,
    }
}

fn write_meta(directory: &Path, meta: &FlipbookAtlasMeta) -> TestResult {
    std::fs::write(
        directory.join("fixture_identity.flipbook.ron"),
        ron::to_string(meta)?,
    )?;
    Ok(())
}

/// The committed ledger of every Veo request (`docs/evidence/veo/ledger.jsonl`).
fn shipped_ledger() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/evidence/veo/ledger.jsonl")
}

/// An identity is `MissingAsset` exactly when it ships no atlas. Since Amendment 2 of plan
/// `2026-12-15-swarm-playable` every catalog identity may ship one, so no gap is required.
fn assert_missing_exactly_without_atlas(report: &asset_baker::media_audit::MediaAuditReport) {
    for entry in &report.entries {
        let ships = root()
            .join("textures")
            .join(format!("{}.png", entry.slug))
            .is_file();
        assert_eq!(
            entry.status == MediaAuditStatus::MissingAsset,
            !ships,
            "{}",
            entry.slug
        );
    }
}

/// P-4 and P-5 of plan `2026-12-15-swarm-playable` on the shipped report.
fn assert_placeholders_agree(
    report: &asset_baker::media_audit::MediaAuditReport,
    list: &PlaceholderList,
) {
    // P-4 (plan 2026-12-15-swarm-playable): every listed placeholder is installed and graded
    // `InterimPlaceholder`, never `Verified`, and none is in the required set.
    assert_eq!(report.interim_placeholders().count(), list.len());
    assert_eq!(report.placeholder_problems, Vec::<String>::new());
    assert!(report
        .entries
        .iter()
        .all(|entry| entry.placeholder_donor.is_none()
            || (entry.status == MediaAuditStatus::InterimPlaceholder
                && entry.required_tier.is_none())));
    // P-5: the only PNGs shared by two identities are a donor and exactly its listed
    // placeholders; any other duplicate is a copy the audit must keep reporting.
    for group in &report.duplicate_groups {
        let donors: Vec<&str> = group
            .iter()
            .filter(|slug| list.donor_of(slug).is_none())
            .map(String::as_str)
            .collect();
        assert_eq!(donors.len(), 1, "one donor per shared PNG: {group:?}");
        let mut listed: Vec<&str> = list
            .entries()
            .filter(|(_, entry)| entry.donor == donors[0])
            .map(|(_, entry)| entry.slug.as_str())
            .chain(donors.iter().copied())
            .collect();
        listed.sort_unstable();
        let mut shared: Vec<&str> = group.iter().map(String::as_str).collect();
        shared.sort_unstable();
        assert_eq!(
            shared, listed,
            "the donor and exactly its listed placeholders"
        );
    }
}

#[test]
fn real_catalog_media_audit_is_ordered_and_strict_passes_only_with_the_ledger() -> TestResult {
    let catalogs = RuntimeCatalogs::load_from_directory(root().join("catalog"))?;
    let required = RequiredSet::load(&root().join(REQUIRED_SET_FILE), &catalogs.units)?;
    // Batches 1 and 2 (Veo plan WP4, WP5) gave every required identity verified media, but a
    // `Veo` origin is verified only against its `downloaded` line in the ledger.
    let unverified = audit_media(
        &root(),
        &catalogs.units,
        &AuditInputs {
            required: &required,
            ledger: None,
            styles: None,
            plates: None,
            routes: None,
            media_repository: None,
            placeholders: None,
        },
    );
    assert!(!unverified.strict_accepted);
    assert!(matches!(
        unverified.require_verified(),
        Err(asset_baker::media_audit::MediaAuditError::Unverified { identities }) if !identities.is_empty()
    ));
    let ledger = asset_baker::ledger::read_ledger_numbered(&shipped_ledger())?;
    // The shipped g3 atlases (plan 2026-12-09-grey-backdrop-ml-matting, Amendment 7, WP-H4) are
    // plated and name their clips and plate sets in the media repository, so the strict audit
    // reads what `audit-media` reads: the plates block (P-8), the alpha routes, the declared
    // media repository and the interim placeholder list (Q0223 (b)).
    let list = PlaceholderList::load(
        &root().join(PLACEHOLDER_LIST_FILE),
        &catalogs.units,
        &required,
    )?;
    let style = asset_baker::MediaStyle::load(&root())?;
    let media_repository = asset_baker::provenance::MediaRepository::load(&root())?;
    let listed = AuditInputs {
        required: &required,
        ledger: Some(&ledger),
        styles: Some(&style.style),
        plates: Some(&style.plates),
        routes: Some(&style.routes),
        media_repository: Some(&media_repository),
        placeholders: Some(&list),
    };
    let report = audit_media(&root(), &catalogs.units, &listed);
    assert_eq!(report.entries.len(), catalogs.units.archetypes().count());
    assert!(report
        .entries
        .windows(2)
        .all(|pair| pair[0].slug < pair[1].slug));
    assert!(report.strict_accepted);
    assert!(report.require_verified().is_ok());
    let output = tempfile::tempdir()?;
    let report_path = output.path().join("audit.json");
    report.write_json(&report_path)?;
    let original = std::fs::read(&report_path)?;
    assert!(
        matches!(report.write_json(&report_path), Err(asset_baker::media_audit::MediaAuditError::Io { path, .. }) if path == report_path)
    );
    assert_eq!(std::fs::read(&report_path)?, original);
    let invalid_path = output.path().join("missing/audit.json");
    assert!(
        matches!(report.write_json(&invalid_path), Err(asset_baker::media_audit::MediaAuditError::Io { path, .. }) if path == invalid_path)
    );

    assert!(report.concept_failure.is_none());
    assert_missing_exactly_without_atlas(&report);
    // Batch 2 replaced the last copies of the concept atlas (B-1).
    assert!(report
        .entries
        .iter()
        .all(|entry| entry.status != MediaAuditStatus::KnownConceptDuplicate));
    assert_placeholders_agree(&report, &list);
    // T-MH11 (plan 2026-12-17-mode-handin-v2, WP4): every shipped mode atlas is a g3 bake whose
    // slices name their media, graded `Verified`, and none is a retained interim placeholder.
    assert!(
        !report.mode_entries.is_empty(),
        "the bundle ships mode atlases"
    );
    for mode in &report.mode_entries {
        assert_eq!(mode.status, MediaAuditStatus::Verified, "{mode:?}");
        assert_eq!(mode.placeholder_authority, None, "{mode:?}");
        assert!(mode.unchecked.is_empty(), "{mode:?}");
    }
    // The strict audit without the list refuses every placeholder (unlisted).
    let unlisted = audit_media(
        &root(),
        &catalogs.units,
        &AuditInputs {
            placeholders: None,
            ..listed
        },
    );
    assert_eq!(list.is_empty(), unlisted.require_verified().is_ok());
    assert_legacy_entry_describes_its_atlas(&report, &catalogs, &listed)
}

/// An atlas without a provenance record audits `LegacyUnverified`, with the digest and alpha
/// range `load_unit_media` reads. The shipped bundle's last legacy atlases (`psi_grey`,
/// `rhino_beetle`) were re-baked with g3 records (grey matting plan WP-H4b, WP-H4d), so when the
/// bundle has none, the claim is checked on a bundle holding only the first verified identity's
/// real atlas and manifest, without its record.
fn assert_legacy_entry_describes_its_atlas(
    report: &asset_baker::media_audit::MediaAuditReport,
    catalogs: &RuntimeCatalogs,
    listed: &AuditInputs<'_>,
) -> TestResult {
    let legacy = |entries: &[MediaAuditRecord]| {
        entries
            .iter()
            .find(|entry| entry.status == MediaAuditStatus::LegacyUnverified)
            .cloned()
    };
    let bundle = tempfile::tempdir()?;
    let (textures, real) = if let Some(real) = legacy(&report.entries) {
        (root().join("textures"), real)
    } else {
        let donor = report
            .entries
            .iter()
            .find(|entry| entry.status == MediaAuditStatus::Verified)
            .ok_or("no verified media")?;
        let textures = bundle.path().join("textures");
        std::fs::create_dir(&textures)?;
        for file in [
            format!("{}.png", donor.slug),
            format!("{}.flipbook.ron", donor.slug),
        ] {
            std::fs::copy(root().join("textures").join(&file), textures.join(&file))?;
        }
        let stripped = audit_media(bundle.path(), &catalogs.units, listed);
        let real = legacy(&stripped.entries).ok_or("no legacy media without its record")?;
        assert_eq!(real.slug, donor.slug);
        (textures, real)
    };
    let loaded = load_unit_media(&textures, &real.slug, None)?;
    assert_eq!(real.png_digest.as_ref(), Some(&loaded.png_digest));
    assert_eq!(
        loaded.png_digest,
        blake3::hash(&std::fs::read(textures.join(format!("{}.png", real.slug)))?)
            .to_hex()
            .as_str()
    );
    assert_eq!(real.alpha_range, Some(loaded.alpha_range));
    Ok(())
}

#[test]
fn no_shipped_texture_is_a_copy_of_the_concept_atlas() -> TestResult {
    // B-1 (Veo plan WP5 step 2): identities once shipped byte-identical copies of the concept
    // atlas. Only the concept atlas itself (the Visual Lab's demo) may hold those bytes.
    let textures = root().join("textures");
    let concept = std::fs::read(textures.join("concept_video.png"))?;
    let mut copies = Vec::new();
    for entry in std::fs::read_dir(&textures)? {
        let path = entry?.path();
        let is_png = path.extension().is_some_and(|extension| extension == "png");
        let is_concept = path
            .file_name()
            .is_some_and(|name| name == "concept_video.png");
        if path.is_file() && is_png && !is_concept && std::fs::read(&path)? == concept {
            copies.push(path);
        }
    }
    assert!(copies.is_empty(), "copies of the concept atlas: {copies:?}");
    Ok(())
}

#[test]
fn representation_checks_dimensions_actions_identity_and_device_limits() -> TestResult {
    let dir = tempfile::tempdir()?;
    let mut meta = fixture();
    write_meta(dir.path(), &meta)?;
    image::RgbaImage::new(2, 4).save(dir.path().join("fixture_identity.png"))?;
    let loaded = load_unit_media(dir.path(), &meta.name, None)?;
    assert!(matches!(
        require_action(
            &loaded.metadata,
            &dir.path().join("fixture_identity.flipbook.ron"),
            AnimState::Attack
        ),
        Err(MediaLoadError::MissingAction {
            action: AnimState::Attack,
            ..
        })
    ));
    assert!(matches!(
        load_unit_media(
            dir.path(),
            &meta.name,
            Some(TextureLimits {
                max_dimension_2d: 3,
                max_array_layers: 2
            })
        ),
        Err(MediaLoadError::Representation { .. })
    ));
    assert!(matches!(
        load_unit_media(
            dir.path(),
            &meta.name,
            Some(TextureLimits {
                max_dimension_2d: 4,
                max_array_layers: 1
            })
        ),
        Err(MediaLoadError::Representation { .. })
    ));
    // Same pixel count but wrong actual dimensions used to be admitted by the client.
    image::RgbaImage::new(4, 2).save(dir.path().join("fixture_identity.png"))?;
    assert!(matches!(
        load_unit_media(dir.path(), &meta.name, None),
        Err(MediaLoadError::Representation { .. })
    ));
    meta.name = "different_identity".into();
    write_meta(dir.path(), &meta)?;
    assert!(matches!(
        load_unit_media(dir.path(), "fixture_identity", None),
        Err(MediaLoadError::Representation { .. })
    ));
    meta = fixture();
    meta.frame_height = u32::MAX;
    write_meta(dir.path(), &meta)?;
    assert!(matches!(
        load_unit_media(dir.path(), &meta.name, None),
        Err(MediaLoadError::Representation { .. })
    ));
    meta = fixture();
    meta.total_frames = u32::MAX;
    meta.actions
        .get_mut(&AnimState::Idle)
        .ok_or("fixture idle")?
        .start_frame = u32::MAX;
    write_meta(dir.path(), &meta)?;
    assert!(matches!(
        load_unit_media(dir.path(), &meta.name, None),
        Err(MediaLoadError::Representation { .. })
    ));
    Ok(())
}

#[test]
fn reading_then_decoding_is_loading_and_a_byte_copy_shares_the_decode_evidence() -> TestResult {
    let dir = tempfile::tempdir()?;
    let meta = fixture();
    write_meta(dir.path(), &meta)?;
    let mut pixels = image::RgbaImage::new(2, 4);
    for (index, pixel) in pixels.pixels_mut().enumerate() {
        let value = u8::try_from(index * 30)?;
        *pixel = image::Rgba([value, 255 - value, 7, 40 + value]);
    }
    pixels.save(dir.path().join("fixture_identity.png"))?;
    let loaded = load_unit_media(dir.path(), &meta.name, None)?;
    let files = read_unit_media(dir.path(), &meta.name, None)?;
    assert_eq!(files.png_digest, loaded.png_digest);
    assert_eq!(files.metadata_digest, loaded.metadata_digest);
    assert_eq!(files.strip_height, 4);
    let decoded = files.decode()?;
    assert_eq!(decoded.rgba, loaded.rgba);
    assert_eq!(decoded.alpha_range, [40, 250]);
    assert_eq!(decoded.alpha_range, loaded.alpha_range);

    // A byte copy of the PNG under its own renamed metadata, as an interim placeholder is: its
    // evidence built from the read alone and the first decode's alpha equals a full load's.
    std::fs::copy(
        dir.path().join("fixture_identity.png"),
        dir.path().join("fixture_copy.png"),
    )?;
    let mut copy_meta = fixture();
    copy_meta.name = "fixture_copy".into();
    std::fs::write(
        dir.path().join("fixture_copy.flipbook.ron"),
        ron::to_string(&copy_meta)?,
    )?;
    let copy_files = read_unit_media(dir.path(), "fixture_copy", None)?;
    assert_eq!(copy_files.png_digest, loaded.png_digest);
    let shared = MediaAuditRecord::loaded_shared(
        "fixture_copy",
        &copy_files,
        loaded.alpha_range,
        Some(&loaded.png_digest),
    );
    let full = MediaAuditRecord::loaded(
        "fixture_copy",
        &load_unit_media(dir.path(), "fixture_copy", None)?,
        Some(&loaded.png_digest),
    );
    assert_eq!(format!("{shared:?}"), format!("{full:?}"));
    assert_eq!(shared.status, MediaAuditStatus::KnownConceptDuplicate);

    // The read checks the header only; a body that does not decode fails at the decode, with
    // the PNG's exact path.
    let encoded = std::fs::read(dir.path().join("fixture_identity.png"))?;
    std::fs::write(
        dir.path().join("fixture_identity.png"),
        encoded.get(..encoded.len() - 20).ok_or("fixture PNG")?,
    )?;
    let truncated = read_unit_media(dir.path(), &meta.name, None)?;
    assert!(matches!(
        truncated.decode(),
        Err(MediaLoadError::Image { path, .. }) if path == dir.path().join("fixture_identity.png")
    ));
    Ok(())
}

#[test]
fn missing_corrupt_and_ambiguous_metadata_preserve_exact_paths() -> TestResult {
    let dir = tempfile::tempdir()?;
    let meta = fixture();
    assert!(
        matches!(load_unit_media(dir.path(), &meta.name, None), Err(MediaLoadError::Io { path, .. }) if path == dir.path().join("fixture_identity.flipbook.ron"))
    );
    write_meta(dir.path(), &meta)?;
    assert!(
        matches!(load_unit_media(dir.path(), &meta.name, None), Err(MediaLoadError::Io { path, .. }) if path == dir.path().join("fixture_identity.png"))
    );
    std::fs::write(dir.path().join("fixture_identity.png"), "not a PNG")?;
    assert!(matches!(
        load_unit_media(dir.path(), &meta.name, None),
        Err(MediaLoadError::Image { .. })
    ));
    let encoded = ron::to_string(&meta)?;
    let action = ron::to_string(meta.actions.get(&AnimState::Idle).ok_or("fixture idle")?)?;
    let duplicate = encoded.replace("actions:{", &format!("actions:{{Idle:{action},"));
    std::fs::write(dir.path().join("fixture_identity.flipbook.ron"), duplicate)?;
    assert!(matches!(
        load_unit_media(dir.path(), &meta.name, None),
        Err(MediaLoadError::Metadata { .. })
    ));
    let unknown = encoded.replacen('(', "(unsupported_control:1,", 1);
    std::fs::write(dir.path().join("fixture_identity.flipbook.ron"), unknown)?;
    assert!(matches!(
        load_unit_media(dir.path(), &meta.name, None),
        Err(MediaLoadError::Metadata { .. })
    ));
    Ok(())
}

#[test]
fn portable_paths_reject_reserved_and_traversing_identities() {
    for slug in [
        "",
        " ",
        ".",
        "..",
        "../escape",
        "a/b",
        "a\\b",
        "a:b",
        "a?b",
        "a*b",
        "a|b",
        "a<b",
        "a>b",
        "a\"b",
        "a\nb",
        "trailing.",
        "trailing ",
        "CON",
        "con.ext",
        "NUL",
        "AUX",
        "PRN",
        "COM1",
        "lpt9",
        "COM¹",
    ] {
        assert!(
            matches!(
                media_paths(Path::new("textures"), slug),
                Err(MediaLoadError::InvalidSlug { .. })
            ),
            "{slug:?}"
        );
    }
    assert!(media_paths(Path::new("textures"), "Fixture-Identity_42").is_ok());
}

#[test]
#[allow(deprecated)]
fn retired_batch_and_cli_do_not_write_or_fall_back() -> TestResult {
    let dir = tempfile::tempdir()?;
    let output = dir.path().join("uncreated");
    assert!(matches!(
        asset_baker::bake_starter_units_from_real_video(Path::new("missing.mp4"), &output, 512, 15),
        Err(asset_baker::BakerError::ExplicitSourcesRequired)
    ));
    assert!(!output.exists());
    let result = std::process::Command::new(env!("CARGO_BIN_EXE_asset_baker"))
        .args([
            "generate-defaults",
            "--concept-mp4",
            "missing.mp4",
            "--output-dir",
        ])
        .arg(&output)
        .output()?;
    assert!(!result.status.success());
    assert!(!output.exists());
    Ok(())
}

/// The shipped-set check (plan `2026-12-16-flipbook-media-memory` §7 as amended by Amendment 2
/// §A2.3; WP1b): every shipped atlas (each `<name>.flipbook.ron` of `assets/textures`) with a
/// provenance record ships its GPU file `<name>.ktx2`, which `check_atlas` accepts against its
/// PNG master, manifest and `media_style.ron`'s `gpu_format` (master digest, layers, size,
/// levels, keys, the format rule, one format per identity) and which the client's admission
/// (`read_unit_gpu_media`: manifest, provenance digest, KTX2 header) admits. An atlas without a
/// record (the concept atlas) cannot be admitted from a GPU file (§A2.4 keys it by the record's
/// digest), so it ships none and stays on its PNG master; no GPU file ships without its
/// manifest. The D-7 and D-7′ numbers are information only (§A2.3), so nothing is measured
/// here; byte reproduction is `encode-gpu --check --exact` in `tools/media_verify/run`.
#[test]
fn every_shipped_atlas_ships_a_gpu_file_its_check_and_admission_accept() -> TestResult {
    use asset_baker::gpu_media::read_unit_gpu_media;
    use asset_baker::gpu_texture::{atlas_names, check_atlas};
    use asset_baker::prompts::MediaStyle;

    let root = root();
    let textures = root.join("textures");
    let style = MediaStyle::load(&root)?;
    let atlases = atlas_names(&textures)?;
    assert!(!atlases.is_empty(), "the shipped bundle holds atlases");
    for name in &style.gpu_format.rgba8 {
        assert!(
            atlases.contains(name),
            "gpu_format.rgba8 names {name}, which is not shipped"
        );
    }
    let mut failures = Vec::new();
    let mut converted = 0_usize;
    for atlas in &atlases {
        let gpu_file = textures.join(format!("{atlas}.ktx2"));
        if !textures.join(format!("{atlas}.provenance.ron")).is_file() {
            if gpu_file.exists() {
                failures.push(format!("{atlas}: a GPU file without a provenance record"));
            }
            continue;
        }
        converted += 1;
        if let Err(error) = check_atlas(textures.as_path(), atlas, &style.gpu_format, false) {
            failures.push(format!("{atlas}: {error}"));
        } else if let Err(error) = read_unit_gpu_media(&textures, atlas, None) {
            failures.push(format!("{atlas}: admission: {error}"));
        }
    }
    assert!(
        failures.is_empty(),
        "shipped GPU files refused: {failures:#?}"
    );
    assert!(
        converted * 2 > atlases.len(),
        "most shipped atlases carry a record and a GPU file ({converted} of {})",
        atlases.len()
    );
    let mut orphans = Vec::new();
    for entry in std::fs::read_dir(&textures)? {
        let file = entry?.file_name();
        if let Some(stem) = file.to_str().and_then(|f| f.strip_suffix(".ktx2")) {
            if !atlases.iter().any(|atlas| atlas == stem) {
                orphans.push(stem.to_owned());
            }
        }
    }
    assert!(
        orphans.is_empty(),
        "GPU files without a manifest: {orphans:?}"
    );
    Ok(())
}
