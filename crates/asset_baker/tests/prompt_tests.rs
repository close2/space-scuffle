//! Behavioural tests of prompt composition and validation over the shipped data (plan
//! `2026-11-04-phase-8-5-veo-media.md`, D-1 and D-2).
//!
//! # Responsibility
//! Proves that prompts are composed from data only (no style text in Rust), that the plan lists
//! exactly the published actions with Idle first, and that validation reports every problem of
//! every paid clip while ignoring clips that cost nothing.
//!
//! # Invariants
//! - Identities are chosen from the shipped catalog by capability, never by name.
//!
//! The actions section covers the action text per drawing kind of plan
//! `2026-11-04-veo-structure-action-text.md` (D-1 to D-3): unit prompts stay byte for byte as
//! they were (a golden list of SHA-256 hashes), structures get their own texts, and the
//! policy is checked against the catalog at load.
//!
//! The loops section covers the loop policy of plan `2026-11-04-veo-seamless-loops.md` (D-1)
//! and the pictures a plan resolves for each state (D-2, D-3).

#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

mod common;

use asset_baker::ledger::LedgerHistory;
use asset_baker::prompts::{atlas_loops, KeyframeSource, PromptIssue, MEDIA_STYLE_FILE};
use asset_baker::prompts::{check_prompt, ActionSource, ComposedPrompt, DrawingKind};
use asset_baker::style_generations::{StyleGenerations, StyleVersion};
use asset_baker::veo_plan::{published_states, ClipAction};
use asset_baker::{
    build_action_prompt, plan_run, BakerError, MediaStyle, VeoDirs, VeoParameters,
    VeoRequestSettings,
};
use asset_baker::{can_ever_move, publishable_actions};
use common::style_text::with_section_overrides;
use sim_types::enums::{AnimState, ShapeKind};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

fn assets() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets")
}

fn catalog() -> sim_core::UnitCatalog {
    asset_baker::load_catalogs(&assets())
        .expect("catalogs")
        .units
}

fn style() -> MediaStyle {
    MediaStyle::load(&assets()).expect("style")
}

/// The run-wide parameters of the shipped `media/veo_request.ron`, without a seed.
fn request() -> VeoParameters {
    VeoRequestSettings::load(&assets().join(asset_baker::VEO_REQUEST_FILE))
        .expect("shipped request settings")
        .parameters()
}

fn dirs(root: &Path) -> VeoDirs {
    VeoDirs {
        keyframes: root.join("keyframes"),
        videos: root.join("videos"),
        clips: root.join("clips"),
    }
}

/// An identity with authored prompts for every state it publishes, and one without any.
fn authored_and_unauthored(catalog: &sim_core::UnitCatalog) -> (String, String) {
    let all_authored = |a: &sim_core::UnitArchetype| {
        publishable_actions(catalog, a)
            .iter()
            .all(|state| a.veo_prompt(state).is_some())
    };
    let authored = catalog
        .archetypes()
        .find(|a| all_authored(a))
        .expect("an authored identity");
    let unauthored = catalog
        .archetypes()
        .find(|a| a.veo_prompts.is_empty())
        .expect("an identity without prompts");
    (authored.slug.clone(), unauthored.slug.clone())
}

#[test]
fn prompts_are_composed_from_the_catalog_and_the_style_file() {
    let catalog = catalog();
    let style = style();
    let (authored, unauthored) = authored_and_unauthored(&catalog);
    let archetype = catalog.get_by_slug(&authored).expect("archetype");

    let prompt = build_action_prompt(&catalog, &style, &authored, AnimState::Idle).expect("prompt");

    assert!(prompt.authored);
    assert_eq!(
        prompt.text,
        format!(
            "{} {} {}",
            archetype.veo_prompt(AnimState::Idle).expect("idle"),
            style
                .actions
                .text_for(&authored, &archetype.shape, AnimState::Idle)
                .expect("an Idle text")
                .text,
            style.style.current().text()
        )
    );
    let fallback =
        build_action_prompt(&catalog, &style, &unauthored, AnimState::Idle).expect("prompt");
    assert!(!fallback.authored);
}

#[test]
fn a_style_edit_changes_every_prompt_without_a_rebuild() {
    let catalog = catalog();
    let mut style = style();
    let (authored, _) = authored_and_unauthored(&catalog);
    let current = style.style.current().id.to_string();
    style.style = StyleGenerations::new(
        &current,
        std::collections::BTreeMap::from([(
            current.clone(),
            StyleVersion {
                since: "2026-12-03".to_string(),
                text: "Flat watercolour look.".to_string(),
                negative_terms: None,
                state_texts: std::collections::BTreeMap::new(),
            },
        )]),
    )
    .expect("a valid generation");

    let prompt = build_action_prompt(&catalog, &style, &authored, AnimState::Walk).expect("prompt");

    assert!(
        prompt.text.ends_with("Flat watercolour look."),
        "{}",
        prompt.text
    );
}

#[test]
fn published_states_put_idle_first_and_refuse_unpublished_filters() {
    let catalog = catalog();
    for archetype in catalog.archetypes() {
        let states = published_states(&catalog, &archetype.slug, None).expect("states");
        assert_eq!(states.first(), Some(&AnimState::Idle), "{}", archetype.slug);
        assert_eq!(
            states.len(),
            publishable_actions(&catalog, archetype).iter().count()
        );
        assert!(!states.contains(&AnimState::Die), "Die is never published");
    }
    let immobile = catalog
        .archetypes()
        .find(|a| !can_ever_move(a))
        .expect("an immobile identity");
    assert!(matches!(
        published_states(&catalog, &immobile.slug, Some(&[AnimState::Walk])),
        Err(BakerError::StateNotPublished { .. })
    ));
}

#[test]
fn validation_reports_every_problem_of_paid_clips_only() {
    let catalog = catalog();
    let style = style();
    let (authored, unauthored) = authored_and_unauthored(&catalog);
    let root = tempfile::tempdir().expect("tempdir");
    let dirs = dirs(root.path());
    std::fs::create_dir_all(&dirs.videos).expect("videos");
    // The unauthored identity's Idle is installed, so only its other states are paid for.
    std::fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/luma_ramp_4s.mp4"),
        dirs.installed_clip(&unauthored, AnimState::Idle),
    )
    .expect("install");

    let plan = plan_run(
        &catalog,
        &style,
        &request(),
        &[authored.clone(), unauthored.clone()],
        None,
        &dirs,
        &LedgerHistory::default(),
    )
    .expect("plan");
    let problems = plan.problems(&style);

    assert!(
        problems.iter().all(|p| p.slug == unauthored),
        "{problems:?}"
    );
    let expected: Vec<AnimState> = published_states(&catalog, &unauthored, None)
        .expect("states")
        .into_iter()
        .filter(|state| *state != AnimState::Idle)
        .collect();
    let reported: Vec<AnimState> = problems.iter().map(|p| p.state).collect();
    assert_eq!(reported, expected);
    assert!(problems.iter().all(|p| p.issue == PromptIssue::NotAuthored));
    let idle = plan
        .clips
        .iter()
        .find(|c| c.slug == unauthored && c.state == AnimState::Idle)
        .expect("idle clip");
    assert!(matches!(idle.action, ClipAction::Reuse(_)));
    assert!(plan
        .clips
        .iter()
        .filter(|c| c.slug == unauthored && c.state != AnimState::Idle)
        .all(|c| c.keyframe == KeyframeSource::ChainedFromIdle));
}

// --- Loops ----------------------------------------------------------------------------------

/// The shipped media style file as text.
fn style_text() -> String {
    std::fs::read_to_string(assets().join(MEDIA_STYLE_FILE)).expect("style text")
}

/// Loads the style text `edit` makes of the shipped one, checked against the shipped catalog.
fn load_edited(edit: impl Fn(String) -> String) -> Result<MediaStyle, BakerError> {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join(MEDIA_STYLE_FILE);
    std::fs::create_dir_all(path.parent().expect("catalog dir")).expect("catalog dir");
    std::fs::write(&path, edit(style_text())).expect("write style");
    MediaStyle::load_for_catalog(dir.path(), &catalog())
}

/// Replaces the shipped `loops.states` entry of `state` (one line) with `entry`.
fn with_state_entry(text: &str, state: &str, entry: Option<&str>) -> String {
    let start = text
        .find(&format!("            {state}: ("))
        .unwrap_or_else(|| panic!("the shipped {state} entry"));
    let end = start + text[start..].find('\n').expect("end of line") + 1;
    let replacement = entry.map_or(String::new(), |entry| format!("            {entry}\n"));
    format!("{}{replacement}{}", &text[..start], &text[end..])
}

/// Replaces the loop policy's `overrides` map with `overrides`.
fn with_loop_overrides(text: &str, overrides: &str) -> String {
    with_section_overrides(text, "    loops: (", overrides)
}

#[test]
fn loops_the_shipped_policy_pins_every_looping_state_and_constructing() {
    let style = MediaStyle::load_for_catalog(&assets(), &catalog()).expect("shipped style");
    for state in AnimState::ALL {
        let spec = style.loops.spec_for("any_identity", state);
        if atlas_loops(state) {
            let spec = spec.expect("a looping state has an entry");
            assert!(spec.pin_end, "{state:?}");
            assert!(spec.seam.is_some(), "{state:?}");
        }
    }
    assert!(style
        .loops
        .pins_end("any_identity", AnimState::Constructing));
    assert!(!style.loops.pins_end("any_identity", AnimState::Attack));
    assert!(!style.loops.pins_end("any_identity", AnimState::Die));
}

#[test]
fn loops_invalid_policies_are_refused_at_load() {
    let data_error = |result: Result<MediaStyle, BakerError>, needle: &str| match result {
        Err(BakerError::DataFile { reason, .. }) => {
            assert!(reason.contains(needle), "{reason}");
        }
        other => panic!("expected a data file error naming '{needle}', got {other:?}"),
    };

    let seam_on_attack = load_edited(|text| {
        with_state_entry(
            &text,
            "Constructing",
            Some("Attack: (pin_end: false, seam: Some((scale_lock: true, crossfade_frames: 2))),"),
        )
    });
    data_error(seam_on_attack, "does not loop Attack");

    let no_idle = load_edited(|text| with_state_entry(&text, "Idle", None));
    data_error(no_idle, "no entry for Idle");

    let long_fade =
        load_edited(|text| text.replacen("crossfade_frames: 2", "crossfade_frames: 5", 1));
    data_error(long_fade, "crossfade_frames 5");

    let unknown = load_edited(|text| {
        with_loop_overrides(
            &text,
            "{ \"no_such_identity\": { Idle: (pin_end: false) } }",
        )
    });
    assert!(
        matches!(unknown, Err(BakerError::UnknownLoopOverride { ref slug, .. }) if slug == "no_such_identity"),
        "{unknown:?}"
    );

    // With 8 frames per slice (the shipped 48 edited down, plan
    // 2026-12-16-flipbook-media-memory D-6), a quarter is 2.
    let catalog = catalog();
    let four = catalog
        .archetypes()
        .find(|a| publishable_actions(&catalog, a).iter().count() == 4)
        .expect("an identity publishing four states");
    let over_budget = load_edited(|text| {
        let text = text.replacen(
            "frame_budget: (per_slice: 48,",
            "frame_budget: (per_slice: 8,",
            1,
        );
        with_loop_overrides(
            &text,
            &format!(
                "{{ \"{}\": {{ Idle: (pin_end: true, seam: Some((scale_lock: true, crossfade_frames: 3))) }} }}",
                four.slug
            ),
        )
    });
    data_error(over_budget, "more than a quarter of the 8 frames");
}

#[test]
fn loops_an_override_changes_only_its_identity_and_state() {
    let catalog = catalog();
    let (authored, other) = authored_and_unauthored(&catalog);
    let style = load_edited(|text| {
        with_loop_overrides(
            &text,
            &format!("{{ \"{authored}\": {{ Idle: (pin_end: false, seam: None) }} }}"),
        )
    })
    .expect("a valid override");

    assert!(!style.loops.pins_end(&authored, AnimState::Idle));
    assert!(style.loops.pins_end(&authored, AnimState::Constructing));
    assert!(style.loops.pins_end(&other, AnimState::Idle));
}

#[test]
fn loops_atlas_loops_is_what_the_bake_writes() {
    let dir = tempfile::tempdir().expect("tempdir");
    let clip = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/luma_ramp_4s.mp4");
    let clips: Vec<(AnimState, PathBuf)> = AnimState::ALL
        .into_iter()
        .map(|state| (state, clip.clone()))
        .collect();

    let meta = asset_baker::bake_multi_action_videos_with_states(
        "loop_probe",
        &clips,
        dir.path(),
        32,
        (15, common::shipped_budget()),
    )
    .expect("bake every state");

    for state in AnimState::ALL {
        let slice = meta.actions.get(&state).expect("baked state");
        assert_eq!(slice.looping, atlas_loops(state), "{state:?}");
    }
}

#[test]
fn loops_chained_states_share_a_valid_idle_pin_and_ignore_a_square_one() {
    let catalog = catalog();
    let style = style();
    let (authored, _) = authored_and_unauthored(&catalog);
    let root = tempfile::tempdir().expect("tempdir");
    let dirs = dirs(root.path());
    std::fs::create_dir_all(&dirs.keyframes).expect("keyframes");
    let pin = dirs.keyframes.join(format!("{authored}_idle.png"));
    let plan_others = || {
        plan_run(
            &catalog,
            &style,
            &request(),
            std::slice::from_ref(&authored),
            None,
            &dirs,
            &LedgerHistory::default(),
        )
        .expect("plan")
    };

    image::RgbImage::new(1280, 720).save(&pin).expect("pin");
    let plan = plan_others();
    for clip in &plan.clips {
        let expected = if clip.state == AnimState::Idle {
            KeyframeSource::File(pin.clone())
        } else {
            KeyframeSource::IdlePin(pin.clone())
        };
        assert_eq!(clip.keyframe, expected, "{:?}", clip.state);
        assert_eq!(clip.pin_end, style.loops.pins_end(&authored, clip.state));
    }
    assert!(
        plan.problems(&style).is_empty(),
        "{:?}",
        plan.problems(&style)
    );

    image::RgbImage::new(1024, 1024).save(&pin).expect("square");
    let plan = plan_others();
    for clip in plan.clips.iter().filter(|c| c.state != AnimState::Idle) {
        assert_eq!(
            clip.keyframe,
            KeyframeSource::ChainedFromIdle,
            "{:?}",
            clip.state
        );
    }
    let problems = plan.problems(&style);
    assert!(
        problems
            .iter()
            .any(|p| p.state == AnimState::Idle && matches!(p.issue, PromptIssue::PinShape { .. })),
        "{problems:?}"
    );
}

#[test]
fn a_chained_state_without_any_idle_clip_is_a_problem() {
    let catalog = catalog();
    let style = style();
    let (authored, _) = authored_and_unauthored(&catalog);
    let root = tempfile::tempdir().expect("tempdir");
    let states = published_states(&catalog, &authored, None).expect("states");
    let other = states[1];

    let plan = plan_run(
        &catalog,
        &style,
        &request(),
        std::slice::from_ref(&authored),
        Some(&[other]),
        &dirs(root.path()),
        &LedgerHistory::default(),
    )
    .expect("plan");

    let problems = plan.problems(&style);
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert_eq!(problems[0].issue, PromptIssue::NoIdleToChain);
}

// --- Actions per drawing kind ---------------------------------------------------------------
// Plan `2026-11-04-veo-structure-action-text.md`, WP1 (D-1 to D-3).

/// Whether `archetype` is drawn as a dome (a structure).
fn is_dome(archetype: &sim_core::UnitArchetype) -> bool {
    matches!(archetype.shape, ShapeKind::BuildingDome { .. })
}

/// The identity part of `archetype`'s composed `state` prompt: its authored text, or the
/// display name and lore the fallback uses.
fn identity_part(archetype: &sim_core::UnitArchetype, state: AnimState) -> String {
    archetype.veo_prompt(state).map_or_else(
        || format!("{}: {}", archetype.display_name, archetype.lore_description),
        ToString::to_string,
    )
}

/// Replaces the action policy's `overrides` map with `overrides`.
fn with_action_overrides(text: &str, overrides: &str) -> String {
    with_section_overrides(text, "    actions: (", overrides)
}

#[test]
fn actions_every_unit_prompt_matches_the_golden_list() {
    // Taken on the code before the action policy existed (WP1 step 1): units are unchanged.
    // Re-taken on 2026-11-30 for the rose-magenta backdrop of `style` (plan
    // 2026-11-30-unit-matte-v2-and-glass-landing, WP-M0), which changes every prompt.
    // Re-taken on 2026-12-03 for style generation g2 (plan 2026-12-03-swarm-media A1.3): every
    // line moves; composed on g1, the prompts still give the previous list exactly.
    // Extended on 2026-12-08 by the Overlord analogue's transport form and its cocoon (plan
    // 2026-12-07-transport-unload-cadence A1.7): four new lines, every other line unchanged. The
    // rows author no `veo_prompts` and no clip is planned or paid (Swarm media stays on hold, Q0174
    // (b)); these are the prompts the style would compose for them.
    // Extended on 2026-12-10 by the Nocturne Coven's 24 derived units (plan
    // 2026-12-09-nocturne-coven-faction T-C3): 58 new lines, every other line unchanged.
    // Re-taken on 2026-12-14 for style generation g3, the grey backdrop (plan
    // 2026-12-09-grey-backdrop-ml-matting WP-H1): every line moves; composed on g2, the prompts
    // still give the previous list exactly.
    // Extended on 2026-12-15 by the Hellbat, Archon and Battlecruiser analogues (plan
    // 2026-12-15-hellbat-archon-battlecruiser): 9 new lines, every other line unchanged. No
    // prompt is sent for them (D-11: interim placeholders).
    // Extended on 2026-12-21 by the Repair Shuttle's Attack clip (Q0238 (b), heal plan
    // Amendment 3): 1 new line, `repair_shuttle attack`, because a mobile healer now publishes its
    // Attack state; every other line unchanged.
    // Re-taken on 2026-12-27 for seven lines of cocoons and eggs, which now call each unit by its
    // shown name; every other line unchanged.
    let golden = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/unit_prompts_golden.txt"),
    )
    .expect("golden list");
    let catalog = catalog();
    let style = style();
    let mut slugs: Vec<&str> = catalog
        .archetypes()
        .filter(|a| !is_dome(a))
        .map(|a| a.slug.as_str())
        .collect();
    slugs.sort_unstable();
    let mut lines = String::new();
    for slug in slugs {
        for state in published_states(&catalog, slug, None).expect("states") {
            let prompt = build_action_prompt(&catalog, &style, slug, state).expect("prompt");
            writeln!(
                lines,
                "{slug} {} {}",
                asset_baker::veo_plan::state_slug(state),
                asset_baker::ledger::sha256_hex(prompt.text.as_bytes())
            )
            .expect("writing to a String cannot fail");
        }
    }
    assert_eq!(lines, golden);
}

/// Every structure's prompt holds its kind's text, or its own override for that state (the
/// Sylvan Swarm's living structures, plan `2026-12-03-swarm-media` D-6, so that the
/// Directorate's kind texts and their hashes stay unchanged). Either way it keeps the kind's
/// negative terms and asks for no breathing or scanning.
#[test]
fn actions_every_structure_uses_the_building_dome_texts_or_its_own_override() {
    let catalog = catalog();
    let style = style();
    let domes: Vec<&sim_core::UnitArchetype> =
        catalog.archetypes().filter(|a| is_dome(a)).collect();
    assert_ne!(domes.len(), 0, "the catalog has structures");
    let dome_text = |state| {
        style
            .actions
            .building_dome
            .texts
            .get(&state)
            .unwrap_or_else(|| panic!("a building_dome {state:?} text"))
            .clone()
    };
    let idle = dome_text(AnimState::Idle);
    let constructing = dome_text(AnimState::Constructing);
    assert_ne!(
        Some(&constructing),
        style
            .actions
            .unit_sphere
            .texts
            .get(&AnimState::Constructing),
        "structures have a Constructing text of their own"
    );
    for archetype in domes {
        for state in publishable_actions(&catalog, archetype).iter() {
            let prompt =
                build_action_prompt(&catalog, &style, &archetype.slug, state).expect("prompt");
            let own = style
                .actions
                .overrides
                .get(&archetype.slug)
                .and_then(|states| states.get(&state));
            let expected = match (own, state) {
                (Some(text), _) => text,
                (None, AnimState::Idle) => &idle,
                (None, AnimState::Constructing) => &constructing,
                (None, other) => panic!("{} publishes {other:?}", archetype.slug),
            };
            assert!(
                prompt.text.contains(expected.as_str()),
                "{} {state:?}: {}",
                archetype.slug,
                prompt.text
            );
            let action_and_style = prompt.text.replace(&identity_part(archetype, state), "");
            for word in ["breathing", "radar", "scanning"] {
                assert!(
                    !action_and_style.to_lowercase().contains(word),
                    "{} {state:?} asks for '{word}': {}",
                    archetype.slug,
                    prompt.text
                );
            }
        }
        let text = style
            .actions
            .text_for(&archetype.slug, &archetype.shape, AnimState::Idle)
            .expect("an Idle text");
        let own_idle = style
            .actions
            .overrides
            .get(&archetype.slug)
            .is_some_and(|states| states.contains_key(&AnimState::Idle));
        assert_eq!(
            text.source,
            if own_idle {
                ActionSource::Override
            } else {
                ActionSource::Kind(DrawingKind::BuildingDome)
            }
        );
        assert_eq!(
            text.negative_terms,
            style.actions.building_dome.negative_terms.as_deref()
        );
    }
}

#[test]
fn actions_an_override_changes_only_its_identity_and_state() {
    let catalog = catalog();
    let dome = catalog
        .archetypes()
        .find(|a| is_dome(a) && publishable_actions(&catalog, a).contains(AnimState::Constructing))
        .expect("a raised structure");
    let other = catalog
        .archetypes()
        .find(|a| is_dome(a) && a.slug != dome.slug)
        .expect("a second structure");
    let style = load_edited(|text| {
        with_action_overrides(
            &text,
            &format!(
                "{{ \"{}\": {{ Idle: \"Idle animation, a quiet override text.\" }} }}",
                dome.slug
            ),
        )
    })
    .expect("a valid override");
    let shipped = self::style();

    let overridden = style
        .actions
        .text_for(&dome.slug, &dome.shape, AnimState::Idle)
        .expect("text");
    assert_eq!(overridden.text, "Idle animation, a quiet override text.");
    assert_eq!(overridden.source, ActionSource::Override);
    assert_eq!(
        overridden.negative_terms,
        shipped.actions.building_dome.negative_terms.as_deref(),
        "an override keeps its kind's negative terms"
    );
    for (slug, shape, state) in [
        (&dome.slug, &dome.shape, AnimState::Constructing),
        (&other.slug, &other.shape, AnimState::Idle),
    ] {
        assert_eq!(
            style.actions.text_for(slug, shape, state),
            shipped.actions.text_for(slug, shape, state),
            "{slug} {state:?}"
        );
    }
}

#[test]
fn actions_invalid_policies_are_refused_at_load() {
    let missing = load_edited(|text| {
        let start = text.find("    actions: (").expect("actions");
        let dome = start
            + text[start..]
                .find("building_dome: (")
                .expect("building_dome");
        let idle = dome
            + text[dome..]
                .find("                Idle: ")
                .expect("dome Idle");
        let end = idle + text[idle..].find('\n').expect("end of line") + 1;
        format!("{}{}", &text[..idle], &text[end..])
    });
    assert!(
        matches!(
            missing,
            Err(BakerError::MissingActionText { ref kind, ref state, .. })
                if kind == "building_dome" && state == "Idle"
        ),
        "{missing:?}"
    );

    let unknown = load_edited(|text| {
        with_action_overrides(
            &text,
            "{ \"no_such_identity\": { Idle: \"Idle animation, still.\" } }",
        )
    });
    assert!(
        matches!(unknown, Err(BakerError::UnknownActionOverride { ref slug, .. }) if slug == "no_such_identity"),
        "{unknown:?}"
    );

    let catalog = catalog();
    let immobile = catalog
        .archetypes()
        .find(|a| !can_ever_move(a))
        .expect("an immobile identity");
    let unpublished = load_edited(|text| {
        with_action_overrides(
            &text,
            &format!(
                "{{ \"{}\": {{ Walk: \"Walk animation, in place.\" }} }}",
                immobile.slug
            ),
        )
    });
    match unpublished {
        Err(BakerError::DataFile { reason, .. }) => {
            assert!(reason.contains(&immobile.slug), "{reason}");
            assert!(reason.contains("Walk"), "{reason}");
        }
        other => panic!("expected a data file error, got {other:?}"),
    }

    let flat = load_edited(|text| {
        let start = text.find("    actions: (").expect("actions");
        let end = start + text[start..].find("\n    ),\n").expect("end of actions") + 8;
        format!(
            "{}    actions: (idle: \"Idle.\", walk: \"Walk.\", attack: \"Attack.\", cast: \"Cast.\", constructing: \"Constructing.\", die: \"Die.\"),\n{}",
            &text[..start],
            &text[end..]
        )
    });
    match flat {
        Err(BakerError::DataFile { reason, .. }) => {
            assert!(reason.contains("idle"), "{reason}");
        }
        other => panic!("the old flat shape must be refused, got {other:?}"),
    }
}

#[test]
fn actions_every_shipped_text_of_every_kind_passes_check_prompt() {
    let style = style();
    let texts: Vec<(String, String)> = style
        .actions
        .texts()
        .map(|(place, text)| (place, text.to_string()))
        .collect();
    assert!(texts.len() >= 8, "{texts:?}");
    for (place, text) in texts {
        let issues = check_prompt(
            &style,
            &ComposedPrompt {
                text,
                authored: true,
            },
        );
        assert_eq!(issues, Vec::new(), "{place}");
    }
    for generation in style.style.iter() {
        let sentence = ComposedPrompt {
            text: generation.text().to_string(),
            authored: true,
        };
        assert_eq!(
            check_prompt(&style, &sentence),
            Vec::new(),
            "{}",
            generation.id
        );
    }
}

#[test]
fn actions_every_published_clip_prompt_fits_the_length_limit() {
    let catalog = catalog();
    let style = style();
    for archetype in catalog.archetypes() {
        for state in publishable_actions(&catalog, archetype).iter() {
            let prompt =
                build_action_prompt(&catalog, &style, &archetype.slug, state).expect("prompt");
            let chars = prompt.text.chars().count();
            assert!(
                chars <= style.max_prompt_chars,
                "{} {state:?}: {chars} characters",
                archetype.slug
            );
        }
    }
}

#[test]
fn actions_a_planned_clip_sends_the_global_negative_text_plus_its_generations_and_kinds_terms() {
    let catalog = catalog();
    let style = style();
    let request = request();
    let global = request.negative_prompt.clone().expect("a global negative");
    let dome = catalog
        .archetypes()
        .find(|a| is_dome(a))
        .expect("a structure");
    let unit = catalog.archetypes().find(|a| !is_dome(a)).expect("a unit");
    let root = tempfile::tempdir().expect("tempdir");
    let plan = plan_run(
        &catalog,
        &style,
        &request,
        &[dome.slug.clone(), unit.slug.clone()],
        None,
        &dirs(root.path()),
        &LedgerHistory::default(),
    )
    .expect("plan");
    let terms = style
        .actions
        .building_dome
        .negative_terms
        .clone()
        .expect("dome negative terms");
    // The global text, then the current style generation's terms (plan 2026-12-03-swarm-media
    // A1.3), then the kind's.
    let house = match style.style.current().negative_terms() {
        Some(generation) => format!("{global}, {generation}"),
        None => global.clone(),
    };
    for clip in &plan.clips {
        assert_eq!(clip.style_version, style.style.current().id);
        let expected = if clip.slug == dome.slug {
            format!("{house}, {terms}")
        } else {
            house.clone()
        };
        assert_eq!(clip.negative_prompt.as_deref(), Some(expected.as_str()));
        assert_eq!(
            plan.parameters_for(clip).negative_prompt.as_deref(),
            Some(expected.as_str())
        );
    }
    assert!(
        global.contains("morphing") && global.contains("shape-shifting geometry"),
        "{global}"
    );
}

#[test]
fn actions_a_denied_or_unfinished_negative_text_is_a_problem() {
    let catalog = catalog();
    let mut style = style();
    let dome = catalog
        .archetypes()
        .find(|a| is_dome(a) && a.veo_prompt(AnimState::Idle).is_some())
        .expect("a structure with an authored Idle");
    style.actions.building_dome.negative_terms = Some("StarCraft look, TBD".to_string());
    let root = tempfile::tempdir().expect("tempdir");
    let plan = plan_run(
        &catalog,
        &style,
        &request(),
        std::slice::from_ref(&dome.slug),
        Some(&[AnimState::Idle]),
        &dirs(root.path()),
        &LedgerHistory::default(),
    )
    .expect("plan");
    let problems = plan.problems(&style);
    assert!(
        problems.iter().any(
            |p| matches!(&p.issue, PromptIssue::NegativeDenied { term } if term == "StarCraft")
        ),
        "{problems:?}"
    );
    assert!(
        problems.iter().any(
            |p| matches!(&p.issue, PromptIssue::NegativePlaceholder { marker } if marker == "TBD")
        ),
        "{problems:?}"
    );
}

// --- Per-identity negative terms ---------------------------------------------------------------
// Plan `2026-11-28-broodlings` WP6 (owner answers Q0131 (a), Q0133): `actions.negative_overrides`.

/// The shipped style text with its `negative_overrides` map replaced by `map` (RON).
fn with_negative_overrides(text: &str, map: &str) -> String {
    let start = text.find("    actions: (").expect("actions");
    let mut text = text.to_string();
    if let Some(offset) = text[start..].find("        negative_overrides: {") {
        let from = start + offset;
        let to = from
            + text[from..].find("\n        },\n").expect("map closes")
            + "\n        },\n".len();
        text.replace_range(from..to, "");
    }
    let at = start
        + text[start..]
            .find("        overrides: {")
            .expect("overrides");
    text.insert_str(at, &format!("        negative_overrides: {map},\n"));
    text
}

/// An identity's negative terms follow its kind's in every clip of it, and no other identity's
/// clips take them.
#[test]
fn negative_overrides_append_to_one_identitys_clips() {
    let catalog = catalog();
    let mut units: Vec<_> = catalog
        .archetypes()
        .filter(|a| !is_dome(a))
        .filter(|a| !style().actions.negative_overrides.contains_key(&a.slug))
        .collect();
    units.sort_by_key(|a| a.unit_type_id);
    let (unit, other) = (units[0], units[1]);
    let style = load_edited(|text| {
        with_negative_overrides(
            &text,
            &format!("{{ \"{}\": \"light shafts, tractor beam\" }}", unit.slug),
        )
    })
    .expect("a valid negative override");
    for state in [AnimState::Idle, AnimState::Walk] {
        let own = style
            .actions
            .text_for(&unit.slug, &unit.shape, state)
            .expect("text");
        assert_eq!(
            own.identity_negative_terms,
            Some("light shafts, tractor beam")
        );
        let kind = style.actions.unit_sphere.negative_terms.as_deref();
        let joined = own.clip_negative_terms().expect("terms");
        assert!(joined.ends_with("light shafts, tractor beam"), "{joined}");
        if let Some(kind) = kind {
            assert!(joined.starts_with(kind), "{joined}");
        }
        let theirs = style
            .actions
            .text_for(&other.slug, &other.shape, state)
            .expect("text");
        assert_eq!(theirs.identity_negative_terms, None);
        assert_eq!(theirs.clip_negative_terms().as_deref(), kind);
    }
}

/// A negative override of a slug outside the catalog, or a blank one, is refused at load.
#[test]
fn invalid_negative_overrides_are_refused_at_load() {
    let unknown = load_edited(|text| {
        with_negative_overrides(&text, "{ \"no_such_unit\": \"light shafts\" }")
    });
    assert!(
        matches!(unknown, Err(BakerError::UnknownActionOverride { ref slug, .. }) if slug == "no_such_unit"),
        "{unknown:?}"
    );
    let slug = catalog()
        .archetypes()
        .find(|a| !is_dome(a))
        .expect("a unit")
        .slug
        .clone();
    let blank =
        load_edited(|text| with_negative_overrides(&text, &format!("{{ \"{slug}\": \" \" }}")));
    assert!(
        matches!(blank, Err(BakerError::DataFile { .. })),
        "{blank:?}"
    );
}

// --- Style generations (plan 2026-12-03-swarm-media A1.3, A1.4) ------------------------------

#[test]
fn generations_a_prompt_on_any_generation_ends_with_its_sentence() {
    let catalog = catalog();
    let style = style();
    let (authored, _) = authored_and_unauthored(&catalog);
    let current =
        build_action_prompt(&catalog, &style, &authored, AnimState::Idle).expect("prompt");
    let on_current = asset_baker::prompts::build_action_prompt_on(
        &catalog,
        &style,
        &authored,
        AnimState::Idle,
        style.style.current(),
    )
    .expect("prompt");
    assert_eq!(
        current, on_current,
        "a prompt is composed on the current generation"
    );
    for generation in style.style.iter() {
        let prompt = asset_baker::prompts::build_action_prompt_on(
            &catalog,
            &style,
            &authored,
            AnimState::Idle,
            generation,
        )
        .expect("prompt");
        assert!(
            prompt.text.ends_with(generation.text()),
            "{}",
            generation.id
        );
        let identity = prompt.text.strip_suffix(generation.text()).expect("suffix");
        assert_eq!(
            identity,
            current
                .text
                .strip_suffix(style.style.current().text())
                .unwrap()
        );
    }
}

#[test]
fn generations_the_shipped_style_registers_an_older_one_and_the_newest_as_current() {
    let style = style();
    let newest = style.style.newest_first();
    assert!(
        newest.len() >= 2,
        "the generation of the request documents stays registered"
    );
    assert_eq!(
        newest[0].id,
        style.style.current().id,
        "the current one is the newest"
    );
    // A1.2 K-D2: no negative term names the key colour, which would fight the key.
    for generation in style.style.iter() {
        for word in ["pink", "magenta", "rose"] {
            assert!(
                !generation
                    .negative_terms()
                    .unwrap_or("")
                    .to_lowercase()
                    .contains(word),
                "{}: {word}",
                generation.id
            );
        }
    }
}

#[test]
fn generations_the_pin_prompt_is_the_idle_look_and_the_current_generations_pin_ending() {
    let catalog = catalog();
    let style = style();
    let (authored, unauthored) = authored_and_unauthored(&catalog);
    let look = catalog
        .get_by_slug(&authored)
        .and_then(|a| a.veo_prompt(AnimState::Idle))
        .expect("an Idle look");
    let prompt = asset_baker::prompts::build_pin_prompt(&catalog, &style, &authored).expect("pin");
    assert!(prompt.authored);
    let current = style.style.current();
    // A generation with a `pin_text_by_generation` text ends a still's prompt with it alone
    // (plan 2026-12-09-grey-backdrop-ml-matting D-6); any other ends it with `pin_text` and its
    // sentence.
    let ending = style.style.pin_text(current.id).map_or_else(
        || format!("{} {}", style.pin_text, current.text()),
        str::to_string,
    );
    assert_eq!(prompt.text, format!("{look} {ending}"));
    if style.style.pin_text(current.id).is_some() {
        assert!(
            !prompt.text.contains(current.text()),
            "a clip's sentence in a still"
        );
    }
    assert_eq!(check_prompt(&style, &prompt), Vec::new());
    let fallback =
        asset_baker::prompts::build_pin_prompt(&catalog, &style, &unauthored).expect("fallback");
    assert!(check_prompt(&style, &fallback).contains(&PromptIssue::NotAuthored));
}

#[test]
fn generations_an_unknown_current_or_an_unfit_text_is_refused_at_load() {
    let style = style();
    let current = style.style.current();
    let current_line = format!("current: \"{}\"", current.id);
    let unknown = load_edited(|text| text.replace(&current_line, "current: \"missing\""));
    assert!(
        matches!(&unknown, Err(BakerError::DataFile { reason, .. }) if reason.contains("not a registered generation")),
        "{unknown:?}"
    );
    // Every generation is checked, not only the current one.
    let oldest = style.style.newest_first().pop().expect("a generation");
    let term = style.deny_list.first().expect("a denied term");
    let denied =
        load_edited(|text| text.replace(oldest.text(), &format!("{} {term} look.", oldest.text())));
    assert!(
        matches!(&denied, Err(BakerError::DataFile { reason, .. }) if reason.contains(oldest.id) && reason.contains(term.as_str())),
        "{denied:?}"
    );
    let marker = style
        .placeholder_markers
        .iter()
        .find(|marker| marker.chars().all(char::is_alphabetic))
        .expect("a word marker");
    let marked = load_edited(|text| text.replace(&style.pin_text, &format!("{marker} pin text.")));
    assert!(
        matches!(&marked, Err(BakerError::DataFile { reason, .. }) if reason.contains("pin_text")),
        "{marked:?}"
    );
    // A generation's pin text is checked like the other house texts, and must name a
    // registered generation.
    let (pin_id, pin_text) = style
        .style
        .pin_texts()
        .next()
        .map(|(id, text)| (id.to_string(), text.to_string()))
        .expect("the shipped style has a pin_text_by_generation text");
    let denied_pin =
        load_edited(|text| text.replace(&pin_text, &format!("{pin_text} {term} look.")));
    assert!(
        matches!(&denied_pin, Err(BakerError::DataFile { reason, .. }) if reason.contains("pin_text_by_generation") && reason.contains(term.as_str())),
        "{denied_pin:?}"
    );
    let entry = format!("\"{pin_id}\": \"{pin_text}\"");
    let unregistered = load_edited(|text| {
        assert!(text.contains(&entry), "the entry is written on one line");
        text.replace(&entry, &format!("\"missing\": \"{pin_text}\""))
    });
    assert!(
        matches!(&unregistered, Err(BakerError::DataFile { reason, .. }) if reason.contains("pin_text_by_generation missing")),
        "{unregistered:?}"
    );
}
