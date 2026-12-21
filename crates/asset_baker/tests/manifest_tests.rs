//! Integration tests for FlipbookAtlasMeta serialization, deserialization, and validation invariants.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::doc_markdown
)]

use asset_baker::manifest::{ActionSlice, FlipbookAtlasMeta, FlipbookLayout};
use asset_baker::BakerError;
use sim_types::enums::AnimState;
use std::collections::BTreeMap;

#[test]
fn test_manifest_validation_success() {
    let mut actions = BTreeMap::new();
    actions.insert(
        AnimState::Idle,
        ActionSlice {
            start_frame: 0,
            frame_count: 8,
            looping: true,
            hold_last_frame: false,
            duration_ms: None,
        },
    );
    actions.insert(
        AnimState::Attack,
        ActionSlice {
            start_frame: 8,
            frame_count: 8,
            looping: false,
            hold_last_frame: true,
            duration_ms: None,
        },
    );

    let meta = FlipbookAtlasMeta {
        name: "test_marine".into(),
        frame_width: 192,
        frame_height: 192,
        fps: 15,
        total_frames: 16,
        layout: FlipbookLayout::VerticalStrip,
        damaged: BTreeMap::new(),
        morphs: BTreeMap::new(),
        actions,
        alpha: asset_baker::manifest::AtlasAlpha::Opaque,
    };

    assert!(meta.validate().is_ok());
}

#[test]
fn test_manifest_validation_zero_dimensions() {
    let mut actions = BTreeMap::new();
    actions.insert(
        AnimState::Idle,
        ActionSlice {
            start_frame: 0,
            frame_count: 4,
            looping: true,
            hold_last_frame: false,
            duration_ms: None,
        },
    );

    let meta_zero_width = FlipbookAtlasMeta {
        name: "zero_width".into(),
        frame_width: 0,
        frame_height: 192,
        fps: 15,
        total_frames: 4,
        layout: FlipbookLayout::VerticalStrip,
        damaged: BTreeMap::new(),
        morphs: BTreeMap::new(),
        actions: actions.clone(),
        alpha: asset_baker::manifest::AtlasAlpha::Opaque,
    };
    match meta_zero_width.validate() {
        Err(BakerError::ValidationFailed { reason, .. }) => {
            assert!(reason.contains("dimensions"));
        }
        other => panic!("Expected ValidationFailed, got {other:?}"),
    }

    let meta_zero_fps = FlipbookAtlasMeta {
        name: "zero_fps".into(),
        frame_width: 192,
        frame_height: 192,
        fps: 0,
        total_frames: 4,
        layout: FlipbookLayout::VerticalStrip,
        damaged: BTreeMap::new(),
        morphs: BTreeMap::new(),
        actions,
        alpha: asset_baker::manifest::AtlasAlpha::Opaque,
    };
    match meta_zero_fps.validate() {
        Err(BakerError::ValidationFailed { reason, .. }) => {
            assert!(reason.contains("FPS"));
        }
        other => panic!("Expected ValidationFailed, got {other:?}"),
    }
}

#[test]
fn test_manifest_validation_frame_range_overflow() {
    let mut actions = BTreeMap::new();
    actions.insert(
        AnimState::Idle,
        ActionSlice {
            start_frame: 10,
            frame_count: 8, // 10 + 8 = 18 > 16
            looping: true,
            hold_last_frame: false,
            duration_ms: None,
        },
    );

    let meta = FlipbookAtlasMeta {
        name: "overflow".into(),
        frame_width: 192,
        frame_height: 192,
        fps: 15,
        total_frames: 16,
        layout: FlipbookLayout::VerticalStrip,
        damaged: BTreeMap::new(),
        morphs: BTreeMap::new(),
        actions,
        alpha: asset_baker::manifest::AtlasAlpha::Opaque,
    };

    match meta.validate() {
        Err(BakerError::ValidationFailed { reason, .. }) => {
            assert!(reason.contains("exceeds total frames"));
        }
        other => panic!("Expected ValidationFailed, got {other:?}"),
    }
}

#[test]
fn test_manifest_validation_zero_frame_count() {
    let mut actions = BTreeMap::new();
    actions.insert(
        AnimState::Idle,
        ActionSlice {
            start_frame: 0,
            frame_count: 0,
            looping: true,
            hold_last_frame: false,
            duration_ms: None,
        },
    );

    let meta = FlipbookAtlasMeta {
        name: "zero_frames".into(),
        frame_width: 192,
        frame_height: 192,
        fps: 15,
        total_frames: 16,
        layout: FlipbookLayout::VerticalStrip,
        damaged: BTreeMap::new(),
        morphs: BTreeMap::new(),
        actions,
        alpha: asset_baker::manifest::AtlasAlpha::Opaque,
    };

    match meta.validate() {
        Err(BakerError::ValidationFailed { reason, .. }) => {
            assert!(reason.contains("frame count of 0"));
        }
        other => panic!("Expected ValidationFailed, got {other:?}"),
    }
}

#[test]
fn test_manifest_ron_roundtrip() {
    let temp_dir = tempfile::tempdir().expect("tempdir creation failed");
    let ron_path = temp_dir.path().join("test_atlas.flipbook.ron");

    let mut actions = BTreeMap::new();
    actions.insert(
        AnimState::Idle,
        ActionSlice {
            start_frame: 0,
            frame_count: 8,
            looping: true,
            hold_last_frame: false,
            duration_ms: None,
        },
    );
    actions.insert(
        AnimState::Walk,
        ActionSlice {
            start_frame: 8,
            frame_count: 8,
            looping: true,
            hold_last_frame: false,
            duration_ms: None,
        },
    );
    actions.insert(
        AnimState::Attack,
        ActionSlice {
            start_frame: 16,
            frame_count: 8,
            looping: false,
            hold_last_frame: false,
            duration_ms: None,
        },
    );
    actions.insert(
        AnimState::Die,
        ActionSlice {
            start_frame: 24,
            frame_count: 8,
            looping: false,
            hold_last_frame: true,
            duration_ms: None,
        },
    );

    let meta = FlipbookAtlasMeta {
        name: "marine_roundtrip".into(),
        frame_width: 192,
        frame_height: 192,
        fps: 15,
        total_frames: 32,
        layout: FlipbookLayout::VerticalStrip,
        damaged: BTreeMap::new(),
        morphs: BTreeMap::new(),
        actions,
        alpha: asset_baker::manifest::AtlasAlpha::Opaque,
    };

    meta.save_to_ron(&ron_path).expect("save_to_ron failed");
    let loaded = FlipbookAtlasMeta::load_from_ron(&ron_path).expect("load_from_ron failed");

    assert_eq!(meta, loaded);
}

// --- Per-slice clip duration (plan `2026-11-04-battle-flipbook-animation.md`, WP3, D-6) -------

/// Every committed `assets/textures/*.flipbook.ron`; all of them predate `duration_ms`.
fn committed_manifests() -> Vec<std::path::PathBuf> {
    let textures = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/textures");
    let mut paths: Vec<_> = std::fs::read_dir(&textures)
        .expect("assets/textures is readable")
        .map(|entry| entry.expect("directory entry").path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.ends_with(".flipbook.ron"))
        })
        .collect();
    paths.sort();
    paths
}

/// Every committed manifest, whether it predates `duration_ms` (no field) or was baked since
/// (a duration per slice), re-serialises to its own bytes, so loading and saving can never
/// change the hash its provenance record holds.
#[test]
fn committed_manifests_reserialise_byte_for_byte() {
    let paths = committed_manifests();
    assert!(!paths.is_empty(), "no committed manifest was found");
    let mut without_duration = 0;
    for path in paths {
        let text = std::fs::read_to_string(&path).expect("manifest text");
        let meta = FlipbookAtlasMeta::load_from_ron(&path).expect("committed manifest loads");
        if meta
            .actions
            .values()
            .all(|slice| slice.duration_ms.is_none())
        {
            assert!(!text.contains("duration_ms"), "{}", path.display());
            without_duration += 1;
        }
        let out = tempfile::tempdir().expect("tempdir");
        let written = out.path().join("rewritten.flipbook.ron");
        meta.save_to_ron(&written).expect("re-serialise");
        let rewritten = std::fs::read_to_string(&written).expect("rewritten text");
        assert_eq!(
            rewritten,
            text,
            "{} must keep its bytes, and so its provenance hash",
            path.display()
        );
    }
    assert!(
        without_duration > 0,
        "the bundle still ships manifests that predate duration_ms"
    );
}

fn timed_meta(duration_ms: Option<u32>) -> FlipbookAtlasMeta {
    let slice = |start_frame, looping, duration_ms| ActionSlice {
        start_frame,
        frame_count: 10,
        looping,
        hold_last_frame: false,
        duration_ms,
    };
    FlipbookAtlasMeta {
        name: "timed".into(),
        frame_width: 64,
        frame_height: 64,
        fps: 15,
        total_frames: 20,
        layout: FlipbookLayout::VerticalStrip,
        damaged: BTreeMap::new(),
        morphs: BTreeMap::new(),
        actions: BTreeMap::from([
            (AnimState::Idle, slice(0, true, duration_ms)),
            (AnimState::Attack, slice(10, false, None)),
        ]),
        alpha: asset_baker::manifest::AtlasAlpha::Opaque,
    }
}

#[test]
fn a_manifest_with_a_duration_round_trips() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("timed.flipbook.ron");
    let meta = timed_meta(Some(4010));
    meta.save_to_ron(&path).expect("save");
    let text = std::fs::read_to_string(&path).expect("text");
    assert!(text.contains("duration_ms: Some(4010)"), "{text}");
    assert_eq!(
        text.matches("duration_ms").count(),
        1,
        "an absent duration is not written: {text}"
    );
    let loaded = FlipbookAtlasMeta::load_from_ron(&path).expect("load");
    assert_eq!(loaded, meta);
    assert_eq!(loaded.actions[&AnimState::Idle].duration_ms, Some(4010));
    assert_eq!(loaded.actions[&AnimState::Attack].duration_ms, None);
}

/// The atlas alpha (plan `2026-12-09-grey-backdrop-ml-matting.md`, D-8): `Straight` is written
/// and read back; `Opaque`, the default, is not written, so every manifest from before the
/// field keeps its exact text and reads as opaque.
#[test]
fn the_atlas_alpha_round_trips_and_opaque_is_not_written() {
    use asset_baker::manifest::AtlasAlpha;
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("alpha.flipbook.ron");
    let straight = FlipbookAtlasMeta {
        alpha: AtlasAlpha::Straight,
        ..timed_meta(None)
    };
    straight.save_to_ron(&path).expect("save");
    let text = std::fs::read_to_string(&path).expect("text");
    assert!(text.contains("alpha: Straight"), "{text}");
    assert_eq!(
        FlipbookAtlasMeta::load_from_ron(&path).expect("load"),
        straight
    );

    let opaque = timed_meta(None);
    opaque.save_to_ron(&path).expect("save");
    let text = std::fs::read_to_string(&path).expect("text");
    assert!(!text.contains("alpha"), "{text}");
    let loaded = FlipbookAtlasMeta::load_from_ron(&path).expect("load");
    assert_eq!(loaded.alpha, AtlasAlpha::Opaque);
}

#[test]
fn a_zero_duration_is_refused() {
    match timed_meta(Some(0)).validate() {
        Err(BakerError::ValidationFailed { reason, .. }) => {
            assert!(reason.contains("duration"), "{reason}");
        }
        other => panic!("expected ValidationFailed, got {other:?}"),
    }
}

/// An effect texture manifest (plan `2026-11-09-effect-visualization.md` §6.4) with every
/// field set, including both blends and a noise element's channel labels.
fn effect_manifest() -> asset_baker::effects::texture_set::EffectTextureSet {
    use asset_baker::effects::texture_set::{
        ChannelLayout, EffectElement, EffectTextureSet, ElementBlend,
    };
    EffectTextureSet {
        format_version: 1,
        set: "fx_test".to_string(),
        cell_size: 256,
        padding_px: 2,
        channels: ChannelLayout::PackedV1,
        layers: 33,
        mip_files: (0..5)
            .map(|level| asset_baker::effects::texture_set::mip_file_name("fx_test", level))
            .collect(),
        elements: vec![
            EffectElement {
                name: "fireball_flipbook".to_string(),
                first_layer: 0,
                frames: 32,
                duration_ms: Some(1_400),
                pivot_px: [128, 128],
                blend: ElementBlend::Additive,
                channel_labels: None,
            },
            EffectElement {
                name: "scorch".to_string(),
                first_layer: 32,
                frames: 1,
                duration_ms: None,
                pivot_px: [128, 128],
                blend: ElementBlend::Premultiplied,
                channel_labels: Some(["perlin", "worley", "curl_x", "curl_y"].map(String::from)),
            },
        ],
    }
}

#[test]
fn an_effect_texture_manifest_round_trips_and_checks_its_layers() {
    use asset_baker::effects::texture_set::{check_manifest, load_ron, to_ron_text};
    let manifest = effect_manifest();
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("fx_test.texture.ron");
    let text = to_ron_text(&manifest, "manifest").expect("ron");
    assert!(!text.contains('\r'), "written with \\n line ends");
    std::fs::write(&path, &text).expect("write");
    let read: asset_baker::effects::texture_set::EffectTextureSet = load_ron(&path).expect("read");
    assert_eq!(read, manifest);
    assert_eq!(
        to_ron_text(&read, "manifest").expect("ron"),
        text,
        "byte for byte"
    );
    check_manifest(&read, &path).expect("consistent");
    assert_eq!(read.mip_files[0], "fx_test.png");
    assert_eq!(read.mip_files[2], "fx_test.mip2.png");

    let mut gap = manifest.clone();
    gap.elements[1].first_layer = 33;
    assert!(
        check_manifest(&gap, &path).is_err(),
        "elements must tile the layers"
    );
    let mut count = manifest.clone();
    count.layers = 40;
    assert!(check_manifest(&count, &path).is_err());
    let mut foreign = manifest;
    foreign.mip_files[1] = "../other.png".to_string();
    assert!(
        check_manifest(&foreign, &path).is_err(),
        "strips are the set's own files"
    );
}

// --- Damaged slices (plan `2026-12-16-damaged-media-state.md`, D-1 and Amendment 1) ----------

/// A looping slice of `frame_count` frames from `start_frame`.
fn loop_slice(start_frame: u32, frame_count: u32) -> ActionSlice {
    ActionSlice {
        start_frame,
        frame_count,
        looping: true,
        hold_last_frame: false,
        duration_ms: Some(4000),
    }
}

/// The packed layout of plan §5.1: Constructing and Idle, then the damaged Idle.
fn packed_meta() -> FlipbookAtlasMeta {
    FlipbookAtlasMeta {
        name: "packed".into(),
        frame_width: 64,
        frame_height: 64,
        fps: 15,
        total_frames: 30,
        layout: FlipbookLayout::VerticalStrip,
        actions: BTreeMap::from([
            (
                AnimState::Constructing,
                ActionSlice {
                    looping: false,
                    hold_last_frame: true,
                    ..loop_slice(10, 10)
                },
            ),
            (AnimState::Idle, loop_slice(0, 10)),
        ]),
        damaged: BTreeMap::from([(AnimState::Idle, loop_slice(20, 10))]),
        morphs: BTreeMap::new(),
        alpha: asset_baker::manifest::AtlasAlpha::Straight,
    }
}

/// The damaged companion `packed.damaged` of [`packed_meta`] (Amendment 1): damaged Idle only.
fn companion_meta() -> FlipbookAtlasMeta {
    FlipbookAtlasMeta {
        name: "packed.damaged".into(),
        total_frames: 24,
        actions: BTreeMap::new(),
        damaged: BTreeMap::from([(AnimState::Idle, loop_slice(0, 24))]),
        ..packed_meta()
    }
}

/// The reason of a `ValidationFailed`, or a panic naming what came instead.
fn refusal(result: Result<(), BakerError>) -> String {
    match result {
        Err(BakerError::ValidationFailed { reason, .. }) => reason,
        other => panic!("expected ValidationFailed, got {other:?}"),
    }
}

#[test]
fn a_manifest_with_a_damaged_slice_round_trips() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("packed.flipbook.ron");
    let meta = packed_meta();
    meta.save_to_ron(&path).expect("save");
    let text = std::fs::read_to_string(&path).expect("text");
    assert!(text.contains("damaged: {"), "{text}");
    assert!(text.contains("start_frame: 20"), "{text}");
    assert_eq!(FlipbookAtlasMeta::load_from_ron(&path).expect("load"), meta);

    let companion = companion_meta();
    companion.save_to_ron(&path).expect("save the companion");
    assert_eq!(
        FlipbookAtlasMeta::load_from_ron(&path).expect("load the companion"),
        companion
    );

    timed_meta(None).save_to_ron(&path).expect("save");
    let text = std::fs::read_to_string(&path).expect("text");
    assert!(
        !text.contains("damaged"),
        "an empty map is not written: {text}"
    );
}

#[test]
fn slices_walk_actions_then_damaged_variants_then_morphs() {
    use asset_baker::manifest::{Morph, SliceKey};
    let mut meta = packed_meta();
    let slots: Vec<SliceKey> = meta.slices().map(|(slot, _)| slot).collect();
    assert_eq!(
        slots,
        vec![
            SliceKey::Action(AnimState::Constructing),
            SliceKey::Action(AnimState::Idle),
            SliceKey::Damaged(AnimState::Idle),
        ]
    );
    assert_eq!(
        meta.slice(SliceKey::Damaged(AnimState::Idle)),
        Some(&loop_slice(20, 10))
    );
    assert_eq!(meta.slice(SliceKey::Damaged(AnimState::Walk)), None);
    meta.damaged.clear();
    meta.morphs = BTreeMap::from([(Morph::Enter, loop_slice(20, 10))]);
    assert_eq!(
        meta.slice(SliceKey::Morph(Morph::Enter)),
        Some(&loop_slice(20, 10))
    );
    assert_eq!(meta.slices().count(), 3);
}

#[test]
fn a_damaged_constructing_or_die_slice_is_refused() {
    for state in [AnimState::Constructing, AnimState::Die] {
        let mut meta = packed_meta();
        meta.actions.insert(AnimState::Die, loop_slice(20, 5));
        meta.damaged = BTreeMap::from([(state, loop_slice(25, 5))]);
        let reason = refusal(meta.validate());
        assert!(reason.contains("no damaged variant"), "{state:?}: {reason}");
    }
    let mut meta = packed_meta();
    meta.actions.insert(AnimState::Walk, loop_slice(20, 5));
    meta.damaged = BTreeMap::from([(AnimState::Walk, loop_slice(25, 5))]);
    meta.validate()
        .expect("a damaged Walk with its base is valid");
}

#[test]
fn a_damaged_slice_without_its_base_is_refused() {
    let mut meta = packed_meta();
    meta.damaged = BTreeMap::from([(AnimState::Attack, loop_slice(20, 10))]);
    let reason = refusal(meta.validate());
    assert!(reason.contains("damaged_attack"), "{reason}");
    assert!(reason.contains("no base slice 'attack'"), "{reason}");
}

#[test]
fn an_out_of_range_or_empty_damaged_slice_is_refused() {
    let mut meta = packed_meta();
    meta.damaged = BTreeMap::from([(AnimState::Idle, loop_slice(25, 10))]);
    let reason = refusal(meta.validate());
    assert!(reason.contains("'damaged'"), "{reason}");
    assert!(reason.contains("exceeds total frames"), "{reason}");

    meta.damaged = BTreeMap::from([(AnimState::Idle, loop_slice(20, 0))]);
    assert!(refusal(meta.validate()).contains("frame count of 0"));

    meta.damaged = BTreeMap::from([(
        AnimState::Idle,
        ActionSlice {
            duration_ms: Some(0),
            ..loop_slice(20, 10)
        },
    )]);
    assert!(refusal(meta.validate()).contains("duration of 0 ms"));
}

#[test]
fn a_damaged_slice_in_a_mode_atlas_is_refused() {
    use asset_baker::manifest::Morph;
    let mut meta = packed_meta();
    meta.name = "packed-sieged".into();
    meta.total_frames = 40;
    meta.morphs = BTreeMap::from([
        (Morph::Enter, loop_slice(30, 5)),
        (Morph::Leave, loop_slice(35, 5)),
    ]);
    let reason = refusal(meta.validate());
    assert!(reason.contains("mode atlas"), "{reason}");
    meta.damaged.clear();
    meta.validate().expect("the mode atlas without it is valid");
}

#[test]
fn a_duplicate_damaged_state_is_refused_on_load() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("dup.flipbook.ron");
    let slice = "(start_frame: 10, frame_count: 10, looping: true, hold_last_frame: false)";
    let text = format!(
        "(name: \"dup\", frame_width: 64, frame_height: 64, fps: 15, total_frames: 20, \
         layout: VerticalStrip, actions: {{ Idle: (start_frame: 0, frame_count: 10, \
         looping: true, hold_last_frame: false) }}, damaged: {{ Idle: {slice}, Idle: {slice} }})"
    );
    std::fs::write(&path, &text).expect("write");
    let single = text.replacen(&format!(", Idle: {slice}"), "", 1);
    std::fs::write(dir.path().join("single.flipbook.ron"), single).expect("write");
    FlipbookAtlasMeta::load_from_ron(&dir.path().join("single.flipbook.ron"))
        .expect("the same text with one damaged Idle loads");
    match FlipbookAtlasMeta::load_from_ron(&path) {
        Err(BakerError::RonDeError(error)) => {
            assert!(error.to_string().contains("duplicate"), "{error}");
        }
        other => panic!("expected a RON error, got {other:?}"),
    }
}

#[test]
fn a_companion_validates_against_its_identity() {
    use asset_baker::manifest::damaged_companion_name;
    let identity = packed_meta();
    let companion = companion_meta();
    assert_eq!(damaged_companion_name("packed"), "packed.damaged");
    companion.validate().expect("a companion alone is valid");
    companion
        .validate_companion(&identity)
        .expect("the companion fits its identity");
    // A default identity keeps a packed damaged slice valid too (Amendment 1 A1.2).
    identity.validate().expect("the packed layout stays valid");
}

/// A change to a companion and its identity that breaks one companion rule.
type Breakage = fn(&mut FlipbookAtlasMeta, &mut FlipbookAtlasMeta);

#[test]
fn a_companion_that_does_not_fit_its_identity_is_refused() {
    use asset_baker::manifest::Morph;
    let identity = packed_meta();
    let cases: [(&str, Breakage); 6] = [
        ("must be named", |companion, _| {
            companion.name = "other.damaged".into();
        }),
        ("damaged slices only", |companion, _| {
            companion.total_frames = 34;
            companion.actions = BTreeMap::from([(AnimState::Idle, loop_slice(24, 10))]);
        }),
        ("at least one damaged slice", |companion, _| {
            companion.damaged.clear();
        }),
        ("Frame size", |companion, _| {
            companion.frame_width = 32;
            companion.frame_height = 32;
        }),
        ("no base slice 'walk'", |companion, _| {
            companion.damaged = BTreeMap::from([(AnimState::Walk, loop_slice(0, 24))]);
        }),
        ("mode atlas", |_, identity| {
            identity.damaged.clear();
            identity.total_frames = 40;
            identity.morphs = BTreeMap::from([
                (Morph::Enter, loop_slice(30, 5)),
                (Morph::Leave, loop_slice(35, 5)),
            ]);
        }),
    ];
    for (expected, change) in cases {
        let mut companion = companion_meta();
        let mut owner = identity.clone();
        change(&mut companion, &mut owner);
        let reason = refusal(companion.validate_companion(&owner));
        assert!(reason.contains(expected), "{expected}: {reason}");
    }
}
