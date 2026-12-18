//! Actual startup registry and production scene admission without replacement media.
//!
//! These CPU/ECS tests load real own-file PNGs and deliberately damaged copies of
//! metadata in temporary bundles. They verify typed failure propagation, not shader
//! compilation or artistic quality; native capture separately covers those boundaries.

use asset_baker::{media::MediaLoadError, media_audit::MediaAuditStatus, FlipbookAtlasMeta};
use bevy::prelude::*;
use client::{
    media::{ClientMediaError, ClientMediaStatus, MediaFailurePolicy},
    runtime_battle::{BattleDefinition, DEFAULT_BATTLE_SCENARIO},
    BubbleDomeMaterial, FlipbookRegistry, LabState, LabTab,
};
use sim_core::UnitCatalog;
use sim_types::{AnimState, ShapeKind, UnitTypeId};
use std::path::{Path, PathBuf};

type TestResult = Result<(), Box<dyn std::error::Error>>;
fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets")
}

fn bundle() -> Result<BattleDefinition, Box<dyn std::error::Error>> {
    Ok(BattleDefinition::load(
        &root(),
        DEFAULT_BATTLE_SCENARIO.as_ref(),
    )?)
}

fn temporary_root() -> Result<tempfile::TempDir, Box<dyn std::error::Error>> {
    let directory = tempfile::tempdir()?;
    std::fs::create_dir(directory.path().join("shaders"))?;
    std::fs::create_dir(directory.path().join("textures"))?;
    std::fs::copy(
        root().join("shaders/bubble_dome.wgsl"),
        directory.path().join("shaders/bubble_dome.wgsl"),
    )?;
    Ok(directory)
}

/// B-388: every shipped atlas (unit, named and mode) is one render-world-only texture array whose
/// recorded source names the PNG the loader reads from the baked files (B-399: in this
/// renderer-less app, an array without pixel bytes), byte-identical atlases
/// share one array, and the client holds no other image for them (no whole-strip portrait): the
/// only other image is the Lab portrait, one frame of the largest atlas.
#[test]
fn b388_atlases_are_render_world_only_and_no_portrait_duplicates_a_strip() -> TestResult {
    use bevy::render::render_asset::RenderAssetUsages;

    let (app, catalog) = shipped_media()?;
    let registry = app.world().resource::<FlipbookRegistry>();
    let images = app.world().resource::<Assets<Image>>();
    let textures_dir = root().join("textures");
    let mut atlases = std::collections::BTreeSet::new();
    let mut named = registry
        .textures
        .iter()
        .map(|(slug, handle)| (slug.clone(), handle.clone()))
        .collect::<Vec<_>>();
    named.extend(
        shipped_mode_atlases(&catalog)
            .into_iter()
            .map(|(_, unit_type, mode, atlas_name)| {
                registry
                    .get_mode(unit_type, mode)
                    .map(|atlas| (atlas_name.clone(), atlas.texture.clone()))
                    .ok_or_else(|| format!("missing mode atlas {atlas_name}"))
            })
            .collect::<Result<Vec<_>, _>>()?,
    );
    for (slug, handle) in &named {
        let image = images
            .get(handle)
            .ok_or_else(|| format!("{slug}: missing Image asset"))?;
        assert_eq!(
            image.asset_usage,
            RenderAssetUsages::RENDER_WORLD,
            "{slug}: an atlas lives only in the render world"
        );
        let source = registry
            .atlas_source(handle)
            .ok_or_else(|| format!("{slug}: no recorded source"))?;
        let files = asset_baker::media::read_unit_media(&textures_dir, slug, None)?;
        assert_eq!(
            source.png_digest, files.png_digest,
            "{slug}: the array is not made from its baked PNG"
        );
        assert_eq!(source.size, image.texture_descriptor.size, "{slug}");
        // B-399: this app has no renderer, so the array keeps its descriptor and no pixels.
        assert!(
            image.data.is_empty(),
            "{slug}: a renderer-less app holds no atlas pixels"
        );
        atlases.insert(handle.id());
    }
    for (id, handle) in &registry.textures_by_id {
        assert!(
            atlases.contains(&handle.id()),
            "{id:?}: its atlas is also registered by slug"
        );
    }
    assert_eq!(
        registry.atlas_sources.len(),
        atlases.len(),
        "every recorded source is a registered atlas"
    );
    let portrait = app.world().resource::<client::lab_portrait::LabPortrait>();
    let largest = registry.largest_frame();
    assert_eq!(portrait.size(), largest);
    let portrait_image = images
        .get(portrait.image())
        .ok_or("the Lab portrait image")?;
    assert_eq!(
        portrait_image.data.len(),
        4 * largest.x as usize * largest.y as usize,
        "the Lab portrait is one frame"
    );
    assert_eq!(
        images.len(),
        atlases.len() + 1,
        "the client holds the atlases and the Lab portrait only; no portrait strips"
    );
    Ok(())
}

fn copy_media(directory: &Path, slug: &str, image: bool) -> TestResult {
    for suffix in if image {
        vec![".png", ".flipbook.ron"]
    } else {
        vec![".flipbook.ron"]
    } {
        std::fs::copy(
            root().join("textures").join(format!("{slug}{suffix}")),
            directory.join("textures").join(format!("{slug}{suffix}")),
        )?;
    }
    Ok(())
}

fn app(
    directory: &Path,
    catalog: UnitCatalog,
    lab: LabState,
    policy: MediaFailurePolicy,
) -> Result<App, Box<dyn std::error::Error>> {
    let mut app = App::new();
    app.add_plugins(MinimalPlugins)
        .add_event::<AppExit>()
        .add_event::<client::vfx::CombatVisualEvent>()
        .init_resource::<Assets<Mesh>>()
        .init_resource::<Assets<Image>>()
        .init_resource::<Assets<StandardMaterial>>()
        .init_resource::<Assets<BubbleDomeMaterial>>()
        .init_resource::<Assets<client::SelectionRingMaterial>>()
        .init_resource::<client::RenderEntityMap>()
        .init_resource::<client::selection::SelectionState>()
        .init_resource::<client::battle_selection::BattleSelection>()
        .insert_resource(client::ResolvedAssetsRoot::from_directory(directory)?)
        .insert_resource(client::CatalogResource(catalog))
        .insert_resource(policy)
        .insert_resource(lab)
        .add_systems(
            Startup,
            (
                client::setup_bubble_assets_system,
                client::setup_indicator_assets_system,
            ),
        );
    Ok(app)
}

fn has_error_exit(app: &App) -> bool {
    app.world()
        .resource::<Events<AppExit>>()
        .iter_current_update_events()
        .any(|event| matches!(event, AppExit::Error(_)))
}

#[test]
fn exact_registry_preserves_unavailable_ids_and_rejects_changed_bindings() -> TestResult {
    let definition = bundle()?;
    let archetype = definition
        .catalogs
        .units
        .archetypes()
        .find(|arch| arch.showcase_hero)
        .ok_or("showcase media")?;
    let (id, slug) = (archetype.unit_type_id, archetype.slug.clone());
    let directory = temporary_root()?;
    copy_media(directory.path(), &slug, true)?;
    let mut app = app(
        directory.path(),
        definition.catalogs.units.clone(),
        LabState::default(),
        MediaFailurePolicy::default(),
    )?;
    app.update();
    let status = app.world().resource::<ClientMediaStatus>();
    let registry = app.world().resource::<FlipbookRegistry>();
    status.require(registry, id, AnimState::Idle)?;
    assert_eq!(registry.get_meta(id).ok_or("exact metadata")?.name, slug);
    assert_eq!(registry.textures_by_id.len(), 1);
    let absent = definition
        .catalogs
        .units
        .archetypes()
        .find(|arch| arch.unit_type_id != id)
        .ok_or("other catalog entry")?
        .unit_type_id;
    assert!(registry.get_texture(absent).is_none());
    assert!(registry.get_meta(absent).is_none());
    assert_eq!(
        status.audit(absent).ok_or("missing status")?.status,
        MediaAuditStatus::MissingAsset
    );
    assert!(
        status.failure().is_none(),
        "unrequested missing files are inspectable, not silently rendered"
    );
    app.world_mut()
        .resource_mut::<FlipbookRegistry>()
        .textures_by_id
        .insert(id, Handle::default());
    assert!(matches!(
        app.world().resource::<ClientMediaStatus>().require(
            app.world().resource::<FlipbookRegistry>(),
            id,
            AnimState::Idle
        ),
        Err(ClientMediaError::BindingChanged { .. })
    ));
    Ok(())
}

/// The shipped registry, as the running client builds it, with its catalog.
fn shipped_media() -> Result<(App, UnitCatalog), Box<dyn std::error::Error>> {
    let catalog = bundle()?.catalogs.units;
    let mut app = app(
        &root(),
        catalog.clone(),
        LabState::default(),
        MediaFailurePolicy::default(),
    )?;
    app.update();
    Ok((app, catalog))
}

fn presentable(app: &App, unit_type: UnitTypeId) -> Result<(), ClientMediaError> {
    app.world()
        .resource::<ClientMediaStatus>()
        .presentable(app.world().resource::<FlipbookRegistry>(), unit_type)
}

#[test]
fn presentable_accepts_a_shipped_identity() -> TestResult {
    let (app, catalog) = shipped_media()?;
    let shipped = catalog
        .archetypes()
        .find(|arch| {
            root()
                .join("textures")
                .join(format!("{}.flipbook.ron", arch.slug))
                .exists()
        })
        .ok_or("the catalog must have an identity with shipped media")?;
    presentable(&app, shipped.unit_type_id)?;
    Ok(())
}

#[test]
fn presentable_refuses_an_identity_without_media() -> TestResult {
    // Since Amendment 2 of plan 2026-12-15-swarm-playable every shipped identity may have media,
    // so the identity is withheld from a temporary bundle that ships one other identity's files.
    let catalog = bundle()?.catalogs.units;
    let ships = |slug: &str| {
        root()
            .join("textures")
            .join(format!("{slug}.png"))
            .is_file()
    };
    // The kept identity has no mode, so its own two files admit it.
    let kept = catalog
        .archetypes()
        .find(|arch| arch.modes.is_empty() && ships(&arch.slug))
        .ok_or("the catalog ships media of an identity without modes")?;
    let missing = catalog
        .archetypes()
        .find(|arch| arch.unit_type_id != kept.unit_type_id && ships(&arch.slug))
        .ok_or("the catalog ships two identities")?;
    let directory = temporary_root()?;
    copy_media(directory.path(), &kept.slug, true)?;
    let mut app = app(
        directory.path(),
        catalog.clone(),
        LabState::default(),
        MediaFailurePolicy::default(),
    )?;
    app.update();
    presentable(&app, kept.unit_type_id)?;
    let Err(error) = presentable(&app, missing.unit_type_id) else {
        return Err("no media was shipped for it".into());
    };
    assert!(
        matches!(error, ClientMediaError::Unavailable { ref slug, .. } if *slug == missing.slug)
    );
    assert!(matches!(
        presentable(&app, UnitTypeId(u16::MAX)),
        Err(ClientMediaError::UnknownIdentity { .. })
    ));
    Ok(())
}

/// The identities `start` brings into a match and everything they can make from it, closed
/// over training, raising, morphing (eggs and cocoons included), larva and warp-ins, and the units
/// an identity creates by itself. Read from the catalog's capabilities; no identity is named.
fn tech_closure(catalog: &UnitCatalog, start: &[&str]) -> std::collections::BTreeSet<UnitTypeId> {
    let mut seen = std::collections::BTreeSet::new();
    let mut open: Vec<UnitTypeId> = start
        .iter()
        .filter_map(|slug| catalog.get_by_slug(slug))
        .map(|arch| arch.unit_type_id)
        .collect();
    while let Some(id) = open.pop() {
        if !seen.insert(id) {
            continue;
        }
        let Ok(arch) = catalog.get(id) else {
            continue;
        };
        let by_slug = arch
            .trains_units
            .iter()
            .chain(arch.capabilities.morphs.iter().map(|spec| &spec.into))
            .filter_map(|slug| catalog.get_by_slug(slug))
            .map(|product| product.unit_type_id);
        let raised = catalog
            .archetypes()
            .filter(|structure| arch.can_raise(structure))
            .map(|structure| structure.unit_type_id);
        let larva = arch.capabilities.larva.as_ref().map(|spec| spec.larva);
        let warps = arch
            .capabilities
            .warp_train
            .iter()
            .flat_map(|spec| spec.products.iter().map(|product| product.unit));
        open.extend(
            by_slug
                .chain(raised)
                .chain(larva)
                .chain(warps)
                .chain(arch.created_units()),
        );
    }
    seen
}

/// P-7 (plan `2026-12-15-swarm-playable` D-7 and Amendment 2), in the running client's registry,
/// for every shipped loadout:
/// - every identity it fields is presentable;
/// - for a loadout of a faction the placeholder list grants (read from the list: since
///   2026-12-18 the factions of the retained mode atlases), every identity it can make from its
///   start is presentable too;
/// - for any other loadout, every identity it can make that ships an atlas is presentable. Any
///   identity that ships none is locked `NoMedia` on the card; since 2026-12-18 every catalog
///   identity ships one, as `DESIGN.md`'s media-coverage row records.
///
/// Each granted faction's start is also fielded by a shipped scenario. Loadouts, scenarios and
/// factions are read from the data.
#[test]
fn every_identity_a_shipped_loadout_fields_is_presentable() -> TestResult {
    let (app, catalog) = shipped_media()?;
    let loadouts =
        sim_core::scenario::StartLoadoutCatalog::load(root().join("catalog/start_loadouts.ron"))?;
    let mut fielded = std::collections::BTreeSet::new();
    for entry in std::fs::read_dir(root().join("scenarios"))? {
        let path = entry?.path();
        let manifest =
            sim_core::scenario::ScenarioManifest::from_ron_str(&std::fs::read_to_string(&path)?)?;
        for player in &manifest.players {
            fielded.insert(player.loadout_slug.clone());
        }
    }
    let list: asset_baker::placeholders::PlaceholderList = ron::from_str(
        &std::fs::read_to_string(root().join(asset_baker::placeholders::PLACEHOLDER_LIST_FILE))?,
    )?;
    let granted = list
        .grants
        .iter()
        .map(|grant| {
            catalog
                .factions()
                .faction_by_slug(&grant.faction)
                .map(|faction| faction.faction_id)
                .ok_or_else(|| format!("the grant's faction {}", grant.faction))
        })
        .collect::<Result<std::collections::BTreeSet<_>, _>>()?;
    assert!(!granted.is_empty(), "the list grants a faction");
    let ships_atlas = |slug: &str| {
        root()
            .join("textures")
            .join(format!("{slug}.png"))
            .is_file()
    };
    let mut fielded_starts = std::collections::BTreeSet::new();
    for loadout in &loadouts.loadouts {
        let start: Vec<&str> = std::iter::once(loadout.town_hall.as_str())
            .chain(loadout.units.iter().map(|unit| unit.slug.as_str()))
            .collect();
        let hall = catalog
            .get_by_slug(&loadout.town_hall)
            .ok_or("a town hall")?;
        let whole = granted.contains(&hall.faction);
        if whole && fielded.contains(&loadout.slug) {
            fielded_starts.insert(hall.faction);
        }
        for unit_type in tech_closure(&catalog, &start) {
            let arch = catalog.get(unit_type)?;
            let required = whole || start.contains(&arch.slug.as_str()) || ships_atlas(&arch.slug);
            if required {
                presentable(&app, unit_type).map_err(|error| {
                    format!("{} from loadout {}: {error}", arch.slug, loadout.slug)
                })?;
            }
        }
    }
    assert_eq!(
        fielded_starts, granted,
        "a shipped scenario fields each granted faction's start"
    );
    Ok(())
}

/// Every identity of the shipped required set (`assets/media/required_set.ron`, read from the
/// file, so no slug is named here) is admitted by the running client's registry, with every
/// action the simulation can publish for it. The audit proves the media's provenance; this
/// proves the client shows it (plan `2026-12-03-swarm-media` §11).
#[test]
fn every_required_identity_is_presentable() -> TestResult {
    let (app, catalog) = shipped_media()?;
    let required = asset_baker::provenance::RequiredSet::load(
        &root().join(asset_baker::provenance::REQUIRED_SET_FILE),
        &catalog,
    )?;
    assert!(
        !required.identities.is_empty(),
        "the required set names identities"
    );
    let status = app.world().resource::<ClientMediaStatus>();
    let registry = app.world().resource::<FlipbookRegistry>();
    for identity in &required.identities {
        let archetype = catalog
            .get_by_slug(&identity.slug)
            .ok_or_else(|| format!("{} is a catalog identity", identity.slug))?;
        status
            .presentable(registry, archetype.unit_type_id)
            .map_err(|error| format!("{} is not presentable: {error}", identity.slug))?;
        for action in catalog.publishable_actions(archetype).iter() {
            status
                .require(registry, archetype.unit_type_id, action)
                .map_err(|error| {
                    format!("{} lacks its published {action:?}: {error}", identity.slug)
                })?;
        }
    }
    Ok(())
}

/// Boots the media registry on a temporary root holding `slug`'s real files, with `strip`
/// removed from its metadata. The directory must outlive the app.
fn media_without(
    catalog: &UnitCatalog,
    slug: &str,
    strip: AnimState,
) -> Result<(tempfile::TempDir, App), Box<dyn std::error::Error>> {
    let directory = temporary_root()?;
    copy_media(directory.path(), slug, true)?;
    let metadata_path = directory
        .path()
        .join("textures")
        .join(format!("{slug}.flipbook.ron"));
    let mut metadata: FlipbookAtlasMeta = ron::from_str(&std::fs::read_to_string(&metadata_path)?)?;
    assert!(
        metadata.actions.remove(&strip).is_some(),
        "{slug}'s shipped media authors {strip:?}"
    );
    std::fs::write(&metadata_path, ron::to_string(&metadata)?)?;
    let mut app = app(
        directory.path(),
        catalog.clone(),
        LabState::default(),
        MediaFailurePolicy::default(),
    )?;
    app.update();
    Ok((directory, app))
}

/// Whether `slug` ships its media metadata.
fn ships_media(slug: &str) -> bool {
    root()
        .join("textures")
        .join(format!("{slug}.flipbook.ron"))
        .exists()
}

#[test]
fn presentable_refuses_an_identity_missing_a_single_action() -> TestResult {
    let definition = bundle()?;
    let catalog = &definition.catalogs.units;
    // The rule names an action this identity can publish, so its absence must refuse it.
    let (archetype, strip) = catalog
        .archetypes()
        .filter(|arch| ships_media(&arch.slug))
        .find_map(|arch| {
            catalog
                .publishable_actions(arch)
                .iter()
                .find(|&action| action != AnimState::Idle)
                .map(|action| (arch, action))
        })
        .ok_or("an identity with shipped media that publishes more than Idle")?;
    let id = archetype.unit_type_id;
    let (_directory, app) = media_without(catalog, &archetype.slug, strip)?;

    let status = app.world().resource::<ClientMediaStatus>();
    let registry = app.world().resource::<FlipbookRegistry>();
    status.require(registry, id, AnimState::Idle)?;
    let Err(error) = status.presentable(registry, id) else {
        return Err("a snapshot may publish the missing action".into());
    };
    assert!(
        matches!(error, ClientMediaError::Unavailable { ref source, .. }
            if matches!(source.as_ref(), MediaLoadError::MissingAction { action, .. } if *action == strip))
    );
    Ok(())
}

/// D-9: media lacking an action the simulation never publishes for that identity, such as a
/// walk for a structure, must not keep the identity off the card. Since Veo batch 2 every
/// shipped structure atlas holds exactly its published actions (Idle and Constructing), so
/// the structure's real files are booted unchanged; the test checks that they lack Walk.
#[test]
fn presentable_ignores_an_action_the_simulation_never_publishes() -> TestResult {
    let definition = bundle()?;
    let catalog = &definition.catalogs.units;
    let structure = catalog
        .archetypes()
        .find(|arch| {
            matches!(arch.shape, ShapeKind::BuildingDome { .. }) && ships_media(&arch.slug)
        })
        .ok_or("a structure with shipped media")?;
    assert!(
        !catalog
            .publishable_actions(structure)
            .contains(AnimState::Walk),
        "the simulation never walks {}",
        structure.slug
    );
    let directory = temporary_root()?;
    copy_media(directory.path(), &structure.slug, true)?;
    let metadata: FlipbookAtlasMeta = ron::from_str(&std::fs::read_to_string(
        directory
            .path()
            .join("textures")
            .join(format!("{}.flipbook.ron", structure.slug)),
    )?)?;
    assert!(
        !metadata.actions.contains_key(&AnimState::Walk),
        "{}'s shipped media authors no Walk",
        structure.slug
    );
    let mut app = app(
        directory.path(),
        catalog.clone(),
        LabState::default(),
        MediaFailurePolicy::default(),
    )?;
    app.update();

    let status = app.world().resource::<ClientMediaStatus>();
    let registry = app.world().resource::<FlipbookRegistry>();
    assert!(status
        .require(registry, structure.unit_type_id, AnimState::Walk)
        .is_err());
    status.presentable(registry, structure.unit_type_id)?;
    Ok(())
}

#[test]
fn normal_live_game_retains_missing_png_error_and_later_close_fails() -> TestResult {
    let definition = bundle()?;
    let mut simulation = definition.instantiate()?;
    let entity = simulation
        .entities
        .values()
        .next()
        .ok_or("real scenario entity")?;
    let id = entity.unit_type_id;
    let slug = definition.catalogs.units.get(id)?.slug.clone();
    let directory = temporary_root()?;
    copy_media(directory.path(), &slug, false)?;
    let policy = MediaFailurePolicy::default();
    let mut session = client::battle_pipeline::session::BattleSession::prepare(
        client::battle_pipeline::commands::SessionGeneration::FIRST,
        &mut simulation,
        client::battle_pipeline::session::CommittedBattleMetadata::from_definition(&definition)?,
    )?;
    session
        .clock
        .observe(std::time::Duration::from_millis(80), 1)?;
    let mut app = app(
        directory.path(),
        definition.catalogs.units.clone(),
        LabState {
            current_tab: LabTab::LiveBattle,
            battle_paused: false,
            ..default()
        },
        policy.clone(),
    )?;
    app.insert_resource(session.with_world(simulation))
        .add_systems(
            Update,
            client::battle_pipeline::driver::advance_battle_ticks,
        );
    app.update();
    assert!(
        !has_error_exit(&app),
        "ordinary client keeps the diagnostic window open"
    );
    let status = app.world().resource::<ClientMediaStatus>();
    assert!(
        matches!(status.failure(), Some(ClientMediaError::Unavailable { source, .. }) if matches!(source.as_ref(), MediaLoadError::Io { path, .. } if path.ends_with(format!("{slug}.png"))))
    );
    assert!(app
        .world()
        .resource::<FlipbookRegistry>()
        .get_texture(id)
        .is_none());
    let lab = app.world().resource::<LabState>();
    assert!(lab.battle_paused);
    assert!(lab.battle_failure.is_some());
    assert_eq!(
        app.world()
            .resource::<client::battle_pipeline::session::BattleSession>()
            .world()
            .ok_or("retained world")?
            .current_tick,
        0
    );
    app.world_mut().resource_mut::<LabState>().battle_failure = None;
    app.world_mut().resource_mut::<LabState>().battle_paused = false;
    app.update();
    assert!(app.world().resource::<LabState>().battle_failure.is_some());
    assert!(app.world().resource::<LabState>().battle_paused);
    assert_eq!(
        app.world()
            .resource::<client::battle_pipeline::session::BattleSession>()
            .world()
            .ok_or("retained world")?
            .current_tick,
        0
    );
    assert!(matches!(
        policy.final_exit(AppExit::Success),
        AppExit::Error(_)
    ));
    assert!(matches!(
        policy.final_exit(AppExit::error()),
        AppExit::Error(_)
    ));
    assert_eq!(
        app.world_mut()
            .query::<&client::LiveBattleBubble>()
            .iter(app.world())
            .count(),
        0
    );
    Ok(())
}

#[test]
fn lab_and_swarm_reject_unavailable_requested_actions_before_material_creation() -> TestResult {
    let definition = bundle()?;
    let first_hero = definition
        .catalogs
        .units
        .archetypes()
        .filter(|arch| arch.showcase_hero)
        .min_by_key(|arch| arch.showcase_order.unwrap_or(u8::MAX))
        .ok_or("showcase")?
        .unit_type_id;
    let first_mobile = definition
        .catalogs
        .units
        .archetypes()
        .find(|arch| !matches!(arch.shape, ShapeKind::BuildingDome { .. }))
        .ok_or("mobile")?
        .unit_type_id;
    for (tab, id, action) in [
        (LabTab::VisualLab, first_hero, AnimState::Idle),
        (LabTab::SwarmStressTest, first_mobile, AnimState::Walk),
    ] {
        reject_action(&definition, tab, id, action)?;
    }
    Ok(())
}

fn reject_action(
    definition: &BattleDefinition,
    tab: LabTab,
    id: UnitTypeId,
    action: AnimState,
) -> TestResult {
    let slug = &definition.catalogs.units.get(id)?.slug;
    let directory = temporary_root()?;
    copy_media(directory.path(), slug, true)?;
    let path = directory
        .path()
        .join("textures")
        .join(format!("{slug}.flipbook.ron"));
    let mut metadata = FlipbookAtlasMeta::load_from_ron(&path)?;
    assert!(metadata.actions.remove(&action).is_some());
    metadata.save_to_ron(&path)?;
    let mut app = app(
        directory.path(),
        definition.catalogs.units.clone(),
        LabState {
            current_tab: tab,
            swarm_active: true,
            ..default()
        },
        MediaFailurePolicy::new(true),
    )?;
    app.insert_resource(definition.palette.clone());
    app.init_resource::<client::player_presentation::PresentationStatus>();
    match tab {
        LabTab::VisualLab => {
            app.add_systems(Update, client::sync_lab_preview_system);
        }
        LabTab::SwarmStressTest => {
            app.add_systems(Update, client::sync_swarm_stress_system);
        }
        LabTab::LiveBattle => return Err("not an action fixture".into()),
    }
    app.update();
    assert!(
        has_error_exit(&app),
        "bounded verifier must fail immediately"
    );
    assert!(
        matches!(app.world().resource::<ClientMediaStatus>().failure(), Some(ClientMediaError::Unavailable { source, .. }) if matches!(source.as_ref(), MediaLoadError::MissingAction { action: missing, .. } if *missing == action))
    );
    assert_eq!(
        app.world().resource::<Assets<BubbleDomeMaterial>>().len(),
        0
    );
    Ok(())
}

// --- Mode atlases (plan `2026-11-09-effect-visualization.md` WP13) -------------------------------

/// Every catalog mode whose atlas `<slug>-<mode>` ships: (archetype slug, unit type, mode index,
/// atlas name).
fn shipped_mode_atlases(catalog: &UnitCatalog) -> Vec<(String, UnitTypeId, u8, String)> {
    catalog
        .archetypes()
        .flat_map(|arch| {
            arch.modes.iter().enumerate().filter_map(|(index, mode)| {
                let name = asset_baker::mode_media::ModeAtlasId {
                    slug: &arch.slug,
                    stance: &mode.mode_name,
                }
                .atlas_name();
                let index = u8::try_from(index).ok()?;
                ships_media(&name).then(|| (arch.slug.clone(), arch.unit_type_id, index, name))
            })
        })
        .collect()
}

#[test]
fn shipped_mode_atlases_are_admitted_with_their_identity() -> TestResult {
    let (app, catalog) = shipped_media()?;
    let atlases = shipped_mode_atlases(&catalog);
    assert!(!atlases.is_empty(), "WP13 ships mode atlases");
    let registry = app.world().resource::<FlipbookRegistry>();
    for (slug, unit_type, mode, name) in &atlases {
        presentable(&app, *unit_type)?;
        let atlas = registry
            .get_mode(*unit_type, *mode)
            .ok_or_else(|| format!("{name} is not registered"))?;
        assert_eq!(&atlas.meta.name, name);
        assert!(atlas.meta.actions.contains_key(&AnimState::Idle), "{name}");
        assert_eq!(atlas.meta.morphs.len(), 2, "{name} holds both morphs");
        assert_ne!(
            Some(&atlas.texture),
            registry.get_texture(*unit_type).as_ref(),
            "{slug}: the mode atlas has its own texture"
        );
    }
    // A mode that ships no atlas keeps the default one: no entry, and its unit stays presentable.
    assert_eq!(registry.modes_by_id.len(), atlases.len());
    Ok(())
}

/// Plan `2026-12-08-zerg-burrow` C-6 (D-8, B-345, the interim of Q0182): every shipped burrowed
/// stance without an atlas of its own is drawn from its unit's own clips. No mode atlas, texture
/// or provenance record names the stance (no media was made for it; the bundle holds no clips
/// since the owner removed `assets/videos/` on 2026-12-16, so a record is what would name a
/// stance's clips), no mode atlas is admitted for it, and its
/// unit is presentable exactly when the unit's own media ship. At least one such stance is
/// playable (the burrowed Roach analogue), and every stance with an atlas of its own is the
/// existing mode media (the Lurker analogue's).
#[test]
fn burrowed_stances_without_an_atlas_are_drawn_from_their_units_clips() -> TestResult {
    let (app, catalog) = shipped_media()?;
    let registry = app.world().resource::<FlipbookRegistry>();
    let with_atlas = shipped_mode_atlases(&catalog);
    let mut playable = 0_usize;
    for arch in catalog.archetypes() {
        for (index, mode) in arch.modes.iter().enumerate() {
            let index = u8::try_from(index)?;
            if !mode.burrowed
                || with_atlas
                    .iter()
                    .any(|(_, id, at, _)| (*id, *at) == (arch.unit_type_id, index))
            {
                continue;
            }
            let name = asset_baker::mode_media::ModeAtlasId {
                slug: &arch.slug,
                stance: &mode.mode_name,
            }
            .atlas_name();
            assert!(!ships_media(&name), "{name}: no atlas metadata");
            assert!(
                !root().join("textures").join(format!("{name}.png")).exists(),
                "{name}: no atlas texture"
            );
            assert!(
                !root()
                    .join("textures")
                    .join(format!("{name}.provenance.ron"))
                    .exists(),
                "{name}: no provenance record names its clips"
            );
            assert!(
                registry.get_mode(arch.unit_type_id, index).is_none(),
                "{name}"
            );
            if ships_media(&arch.slug) {
                presentable(&app, arch.unit_type_id)?;
                playable += 1;
            } else {
                assert!(
                    presentable(&app, arch.unit_type_id).is_err(),
                    "{}",
                    arch.slug
                );
            }
        }
    }
    assert!(
        playable >= 1,
        "a burrowed stance is drawn from its unit's clips"
    );
    Ok(())
}

/// Boots the media registry on a temporary root holding `slug`'s default and mode files, after
/// `damage` edits the mode atlas's metadata. The directory must outlive the app.
fn mode_media_with(
    catalog: &UnitCatalog,
    slug: &str,
    mode_atlas: &str,
    damage: impl Fn(&mut FlipbookAtlasMeta),
) -> Result<(tempfile::TempDir, App), Box<dyn std::error::Error>> {
    let directory = temporary_root()?;
    copy_media(directory.path(), slug, true)?;
    copy_media(directory.path(), mode_atlas, true)?;
    let metadata_path = directory
        .path()
        .join("textures")
        .join(format!("{mode_atlas}.flipbook.ron"));
    let mut metadata: FlipbookAtlasMeta = ron::from_str(&std::fs::read_to_string(&metadata_path)?)?;
    damage(&mut metadata);
    std::fs::write(&metadata_path, ron::to_string(&metadata)?)?;
    let mut app = app(
        directory.path(),
        catalog.clone(),
        LabState::default(),
        MediaFailurePolicy::default(),
    )?;
    app.update();
    Ok((directory, app))
}

#[test]
fn a_mode_atlas_missing_a_morph_or_an_action_refuses_its_identity() -> TestResult {
    let catalog = bundle()?.catalogs.units;
    let (slug, unit_type, _, name) = shipped_mode_atlases(&catalog)
        .into_iter()
        .next()
        .ok_or("a shipped mode atlas")?;

    let (_directory, app) = mode_media_with(&catalog, &slug, &name, |meta| {
        meta.morphs.remove(&asset_baker::Morph::Leave);
    })?;
    let Err(error) = presentable(&app, unit_type) else {
        return Err("a mode atlas without its leave morph was admitted".into());
    };
    assert!(
        matches!(error, ClientMediaError::Unavailable { ref source, .. }
            if matches!(source.as_ref(), MediaLoadError::MissingMorph { morph: asset_baker::Morph::Leave, .. })),
        "{error}"
    );

    let (_directory, app) = mode_media_with(&catalog, &slug, &name, |meta| {
        meta.actions.remove(&AnimState::Idle);
    })?;
    let Err(error) = presentable(&app, unit_type) else {
        return Err("a mode atlas without its Idle was admitted".into());
    };
    assert!(
        matches!(error, ClientMediaError::Unavailable { ref source, .. }
            if matches!(source.as_ref(), MediaLoadError::MissingAction { action: AnimState::Idle, .. })),
        "{error}"
    );
    Ok(())
}

#[test]
fn a_mode_atlas_named_for_another_identity_is_refused() -> TestResult {
    let catalog = bundle()?.catalogs.units;
    let (slug, unit_type, _, name) = shipped_mode_atlases(&catalog)
        .into_iter()
        .next()
        .ok_or("a shipped mode atlas")?;
    let (_directory, app) = mode_media_with(&catalog, &slug, &name, |meta| {
        meta.name = slug.clone();
    })?;
    assert!(matches!(
        presentable(&app, unit_type),
        Err(ClientMediaError::Unavailable { ref source, .. })
            if matches!(source.as_ref(), MediaLoadError::Representation { .. })
    ));
    Ok(())
}

#[test]
fn a_unit_whose_modes_ship_no_atlas_keeps_its_default_atlas() -> TestResult {
    let catalog = bundle()?.catalogs.units;
    let (slug, unit_type, _, _) = shipped_mode_atlases(&catalog)
        .into_iter()
        .next()
        .ok_or("a shipped mode atlas")?;
    let directory = temporary_root()?;
    copy_media(directory.path(), &slug, true)?;
    let mut app = app(
        directory.path(),
        catalog.clone(),
        LabState::default(),
        MediaFailurePolicy::default(),
    )?;
    app.update();
    presentable(&app, unit_type)?;
    assert!(app
        .world()
        .resource::<FlipbookRegistry>()
        .modes_by_id
        .is_empty());
    Ok(())
}

/// B-17 (plan `2026-11-28-broodlings` D-12 item 1): a unit whose missile creates units brings
/// them into the battle, so it is presentable only when the created unit's media are admitted
/// too. Two shipped mobile identities with real media, by id, stand in for the spawner and the
/// spawned unit on an edited catalog (the spawner's weapons gain an impact spawn); their real
/// files are copied to a temporary root, the spawned unit's only in the second boot.
#[test]
fn a_spawning_unit_is_presentable_only_with_its_spawns_media() -> TestResult {
    let mut catalog = bundle()?.catalogs.units;
    let mut shipped: Vec<(UnitTypeId, String)> = catalog
        .archetypes()
        .filter(|arch| !matches!(arch.shape, ShapeKind::BuildingDome { .. }))
        .filter(|arch| arch.weapon.is_some())
        .filter(|arch| ships_media(&arch.slug))
        .map(|arch| (arch.unit_type_id, arch.slug.clone()))
        .collect();
    shipped.sort();
    let [(host, host_slug), (spawned, spawned_slug), ..] = shipped.as_slice() else {
        return Err("two shipped armed mobile identities with media".into());
    };
    let spawn = sim_types::ImpactSpawn {
        unit: *spawned,
        per_strike: 1,
        search_range: sim_types::SimScalar::from_i32(5),
        timed_life: None,
        order: sim_types::SpawnOrder::AttackTargetOrPoint,
    };
    let arch = catalog.get_mut(*host)?;
    for weapon in [
        &mut arch.weapon,
        &mut arch.ground_weapon,
        &mut arch.air_weapon,
    ]
    .into_iter()
    .flatten()
    {
        weapon.impact_spawn = Some(spawn);
    }
    for with_spawn in [false, true] {
        let directory = temporary_root()?;
        copy_media(directory.path(), host_slug, true)?;
        if with_spawn {
            copy_media(directory.path(), spawned_slug, true)?;
        }
        let mut app = app(
            directory.path(),
            catalog.clone(),
            LabState::default(),
            MediaFailurePolicy::default(),
        )?;
        app.update();
        let result = presentable(&app, *host);
        if with_spawn {
            result?;
        } else {
            assert!(
                matches!(result, Err(ClientMediaError::Unavailable { ref slug, .. }) if slug == spawned_slug),
                "{result:?}"
            );
        }
    }
    Ok(())
}

/// DS-16 (plan `2026-12-01-death-spawns-and-hangar-commands` D-8 item 1): a structure that
/// leaves units when it dies brings them into the battle, so it is presentable only when the
/// created unit's media are admitted too. A shipped structure and a shipped mobile identity with
/// real media, by id, stand in for the host and the created unit on an edited catalog (the
/// structure gains a death spawn); their real files are copied to a temporary root, the created
/// unit's only in the second boot. Nothing is written under `assets/`.
#[test]
fn a_structure_is_presentable_only_with_its_death_spawns_media() -> TestResult {
    let mut catalog = bundle()?.catalogs.units;
    let first_with_media = |structure: bool| {
        let mut shipped: Vec<(UnitTypeId, String)> = catalog
            .archetypes()
            .filter(|arch| matches!(arch.shape, ShapeKind::BuildingDome { .. }) == structure)
            .filter(|arch| ships_media(&arch.slug))
            .filter(|arch| arch.created_units().is_empty())
            .map(|arch| (arch.unit_type_id, arch.slug.clone()))
            .collect();
        shipped.sort();
        shipped.into_iter().next()
    };
    let (host, host_slug) = first_with_media(true).ok_or("a shipped structure with media")?;
    let (spawned, spawned_slug) =
        first_with_media(false).ok_or("a shipped mobile identity with media")?;
    catalog.get_mut(host)?.capabilities.death_spawn = Some(sim_types::DeathSpawnSpec {
        unit: spawned,
        count: 9,
        delay_ticks: 9,
        search_range: sim_types::SimScalar::ZERO,
        timed_life: None,
        disabled_while_constructing: true,
    });
    for with_spawn in [false, true] {
        let directory = temporary_root()?;
        copy_media(directory.path(), &host_slug, true)?;
        if with_spawn {
            copy_media(directory.path(), &spawned_slug, true)?;
        }
        let mut app = app(
            directory.path(),
            catalog.clone(),
            LabState::default(),
            MediaFailurePolicy::default(),
        )?;
        app.update();
        let result = presentable(&app, host);
        if with_spawn {
            result?;
        } else {
            assert!(
                matches!(result, Err(ClientMediaError::Unavailable { ref slug, .. }) if *slug == spawned_slug),
                "{result:?}"
            );
        }
    }
    Ok(())
}

/// H-16 (plan `2026-11-28-carrier-interceptors` D-11 item 1): a hangar unit launches its
/// member into the battle, so it is presentable only when the member's media are admitted too.
/// Two shipped mobile identities with real media, by id, stand in for the hangar unit and its
/// member on an edited catalog; their real files are copied to a temporary root, the member's
/// only in the second boot.
#[test]
fn a_hangar_unit_is_presentable_only_with_its_members_media() -> TestResult {
    let mut catalog = bundle()?.catalogs.units;
    let mut shipped: Vec<(UnitTypeId, String)> = catalog
        .archetypes()
        .filter(|arch| !matches!(arch.shape, ShapeKind::BuildingDome { .. }))
        .filter(|arch| ships_media(&arch.slug))
        .map(|arch| (arch.unit_type_id, arch.slug.clone()))
        .collect();
    shipped.sort();
    let [(host, host_slug), (member, member_slug), ..] = shipped.as_slice() else {
        return Err("two shipped mobile identities with media".into());
    };
    catalog.get_mut(*host)?.capabilities.hangar = Some(sim_types::HangarSpec {
        member: *member,
        max_count: 8,
        start_count: 4,
        build_ticks: 214,
        queue_size: 5,
        auto_build: true,
        auto_build_toggle: false,
        leash: sim_types::SimScalar::from_i32(12),
        on_death: sim_types::HangarDeath::KillMembers,
    });
    for with_member in [false, true] {
        let directory = temporary_root()?;
        copy_media(directory.path(), host_slug, true)?;
        if with_member {
            copy_media(directory.path(), member_slug, true)?;
        }
        let mut app = app(
            directory.path(),
            catalog.clone(),
            LabState::default(),
            MediaFailurePolicy::default(),
        )?;
        app.update();
        let result = presentable(&app, *host);
        if with_member {
            result?;
        } else {
            assert!(
                matches!(result, Err(ClientMediaError::Unavailable { ref slug, .. }) if slug == member_slug),
                "{result:?}"
            );
        }
    }
    Ok(())
}

/// C-4 (plan `2026-11-28-natural-soap-film-glass.md` §6.2, taken by plan
/// `2026-11-30-unit-matte-v2-and-glass-landing.md` §7 step (b)): every admitted unit atlas and
/// mode atlas loads as `TextureFormat::Rgba8UnormSrgb` with the alpha bytes
/// of its PNG on disk, never stripped or forced opaque, so a keyed atlas reaches the shader
/// with its matte. The branch's count of matted atlases waits for the re-bake (WP-M4): today
/// every shipped atlas is opaque.
#[test]
fn c4_admitted_atlases_preserve_rgba8_srgb_and_alpha_bytes() -> TestResult {
    use bevy::render::render_resource::TextureFormat;

    let (app, catalog) = shipped_media()?;
    let registry = app.world().resource::<FlipbookRegistry>();
    // This app has no renderer, so its atlas arrays carry no pixel bytes (B-399). The bytes a
    // rendering client uploads are the array `texture_array` builds from the loader's decode of
    // the baked files, which the registry's recorded source (the PNG's digest and the shape)
    // names; each such array is built here, one at a time, and compared with the PNG.
    let images = app.world().resource::<Assets<Image>>();
    let textures_dir = root().join("textures");

    // Returns whether the uploaded bytes hold a transparent pixel.
    let verify_image =
        |name: &str, handle: &Handle<Image>| -> Result<bool, Box<dyn std::error::Error>> {
            let registered = images
                .get(handle)
                .ok_or_else(|| format!("{name}: missing Image asset"))?;
            let source = registry
                .atlas_source(handle)
                .ok_or_else(|| format!("{name}: no recorded source"))?;
            let files = asset_baker::media::read_unit_media(&textures_dir, name, None)?;
            assert_eq!(
                source.png_digest, files.png_digest,
                "{name}: the registered array is not made from its baked PNG"
            );
            let media = files.decode()?;
            let image = client::media::texture_array(&media.metadata, media.rgba);
            assert_eq!(
                image.texture_descriptor, registered.texture_descriptor,
                "{name}: the registered array's descriptor differs from its upload's"
            );
            assert_eq!(source.size, image.texture_descriptor.size, "{name}");
            assert_eq!(
                image.texture_descriptor.format,
                TextureFormat::Rgba8UnormSrgb,
                "{name}: texture format must be Rgba8UnormSrgb"
            );
            let data = &image.data;
            let png = image::open(textures_dir.join(format!("{name}.png")))?.to_rgba8();
            let expected = png.as_raw();
            assert_eq!(
                data.len(),
                expected.len(),
                "{name}: GPU image byte length differs from PNG"
            );
            for (px_idx, (gpu_px, png_px)) in data
                .as_chunks::<4>()
                .0
                .iter()
                .zip(expected.as_chunks::<4>().0.iter())
                .enumerate()
            {
                assert_eq!(
                    gpu_px[3], png_px[3],
                    "{name}: alpha mismatch at pixel {px_idx} (gpu={}, png={})",
                    gpu_px[3], png_px[3]
                );
            }
            Ok(data.as_chunks::<4>().0.iter().any(|px| px[3] == 0))
        };

    let mut checked_units = 0_usize;
    let mut matted_with_transparency = 0_usize;
    for arch in catalog.archetypes() {
        let Some(handle) = registry.get_texture(arch.unit_type_id) else {
            continue;
        };
        if verify_image(&arch.slug, &handle)? {
            matted_with_transparency += 1;
        }
        checked_units += 1;
    }

    let mut checked_modes = 0_usize;
    for (slug, unit_type, mode_idx, atlas_name) in shipped_mode_atlases(&catalog) {
        let mode_atlas = registry
            .get_mode(unit_type, mode_idx)
            .ok_or_else(|| format!("{slug}: missing mode atlas {atlas_name}"))?;
        verify_image(&atlas_name, &mode_atlas.texture)?;
        checked_modes += 1;
    }

    verify_image(
        "concept_video",
        &registry
            .get_texture_by_name("concept_video")
            .ok_or("concept_video texture")?,
    )?;

    assert!(
        checked_units >= 34,
        "expected all shipped unit atlases checked"
    );
    assert!(checked_modes >= 2, "expected shipped mode atlases checked");
    println!("{matted_with_transparency} admitted unit atlases hold transparent pixels");
    Ok(())
}
