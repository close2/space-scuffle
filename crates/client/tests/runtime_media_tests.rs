//! Actual startup registry and production scene admission without replacement media.
//!
//! These CPU/ECS tests load the real shipped atlases (from their GPU files when they ship,
//! else their PNG masters; `support/shipped_atlas.rs`) and deliberately damaged copies of
//! metadata in temporary bundles. They verify typed failure propagation, not shader
//! compilation or artistic quality; native capture separately covers those boundaries.

use asset_baker::publishable_actions;
use asset_baker::{media::MediaLoadError, media_audit::MediaAuditStatus, FlipbookAtlasMeta};
use bevy::prelude::*;
use client::{
    media::{ClientMediaError, ClientMediaStatus, MediaFailurePolicy},
    runtime_battle::{BattleDefinition, DEFAULT_BATTLE_SCENARIO},
    BubbleDomeMaterial, FlipbookRegistry, LabState, LabTab,
};
use sim_core::UnitCatalog;
use sim_types::{AnimState, ResourceKind, ShapeKind, UnitTypeId};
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
    std::fs::create_dir(directory.path().join("catalog"))?;
    std::fs::copy(
        root().join("shaders/bubble_dome.wgsl"),
        directory.path().join("shaders/bubble_dome.wgsl"),
    )?;
    // The budget a bundle with GPU files is made resident under (WP3 part 2).
    std::fs::copy(
        root().join("catalog/media_budget.ron"),
        directory.path().join("catalog/media_budget.ron"),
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
    for (unit_type, kind, atlas_name) in shipped_load_atlases(&catalog) {
        let atlas = registry
            .get_load(unit_type, kind)
            .ok_or_else(|| format!("missing loaded atlas {atlas_name}"))?;
        named.push((atlas_name, atlas.texture.clone()));
    }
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
        assert_eq!(
            source.origin,
            shipped_atlas::origin(&textures_dir, slug)?,
            "{slug}: the array is not made from its shipped GPU file or PNG master"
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
    // One portrait image per atlas format in use (WP2), each exactly one frame of its format.
    for (format, handle) in portrait.images() {
        let portrait_image = images.get(handle).ok_or("the Lab portrait image")?;
        let (block_width, block_height) = format.block_dimensions();
        let block_bytes = format
            .block_copy_size(None)
            .ok_or("a portrait format has a block size")?;
        assert_eq!(
            portrait_image.data.len(),
            (largest.x / block_width) as usize
                * (largest.y / block_height) as usize
                * block_bytes as usize,
            "the Lab portrait is one {format:?} frame"
        );
    }
    assert_eq!(
        images.len(),
        atlases.len() + portrait.images().len(),
        "the client holds the atlases and the Lab portrait only; no portrait strips"
    );
    Ok(())
}

/// Copies `slug`'s shipped files admission reads into the bundle at `directory`: with `image`,
/// its manifest and its atlas (its GPU file and provenance record when one ships, else its PNG
/// master, `support/shipped_atlas.rs`); without, its manifest only.
fn copy_media(directory: &Path, slug: &str, image: bool) -> TestResult {
    let textures = root().join("textures");
    let files = if image {
        shipped_atlas::files(&textures, slug)?
    } else {
        vec![format!("{slug}.flipbook.ron")]
    };
    for file in files {
        std::fs::copy(textures.join(&file), directory.join("textures").join(&file))?;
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
    update_resident(&mut app)?;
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
    if ships_gpu_files()? {
        make_catalog_resident(&mut app)?;
    }
    Ok((app, catalog))
}

/// The shipped budget with its first tier forced (full size, from mip 0).
fn first_tier_budget() -> Result<client::media_budget::MediaBudget, Box<dyn std::error::Error>> {
    let default = client::media_budget::MediaBudget::load(
        &root(),
        &client::media_budget::BudgetSelection::default(),
    )?;
    Ok(client::media_budget::MediaBudget::load(
        &root(),
        &client::media_budget::BudgetSelection {
            tier: Some(default.tiers.first().ok_or("a budget tier")?.name.clone()),
            ..client::media_budget::BudgetSelection::default()
        },
    )?)
}

/// Makes every atlas `app`'s catalog admits resident at the first tier, as a session showing
/// all of them would: startup uploads no GPU file (WP3 part 2, D-4), and since work package 1b
/// every shipped identity has one.
fn make_catalog_resident(app: &mut App) -> TestResult {
    let factions: Vec<_> = app
        .world()
        .resource::<client::CatalogResource>()
        .0
        .archetypes()
        .map(|arch| arch.faction)
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect();
    apply_set(app, &factions, &first_tier_budget()?)?;
    Ok(())
}

/// Runs `app`'s startup, then [`make_catalog_resident`].
fn update_resident(app: &mut App) -> TestResult {
    app.update();
    make_catalog_resident(app)
}

/// Whether the shipped bundle has any GPU file (`*.ktx2`); none does before work package 1b.
fn ships_gpu_files() -> Result<bool, Box<dyn std::error::Error>> {
    for entry in std::fs::read_dir(root().join("textures"))? {
        if entry?.path().extension().is_some_and(|ext| ext == "ktx2") {
            return Ok(true);
        }
    }
    Ok(false)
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
    let ships = |slug: &str| ships_media(slug);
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
    update_resident(&mut app)?;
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
/// - for a loadout of a faction the placeholder list grants (read from the list; it grants none
///   since mode hand-in v2 WP4 retired the retained mode atlases), every identity it can make
///   from its start is presentable too;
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
    let ships_atlas = |slug: &str| ships_media(slug);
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
        for action in publishable_actions(&catalog, archetype).iter() {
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
    update_resident(&mut app)?;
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
            publishable_actions(catalog, arch)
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
        !publishable_actions(catalog, structure).contains(AnimState::Walk),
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
    update_resident(&mut app)?;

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

/// Every shipped loaded atlas: its unit, what it shows its unit carrying, and its name.
fn shipped_load_atlases(catalog: &UnitCatalog) -> Vec<(UnitTypeId, ResourceKind, String)> {
    catalog
        .archetypes()
        .flat_map(|arch| {
            asset_baker::mode_media::load_stances(arch).filter_map(|(kind, stance)| {
                let name = asset_baker::mode_media::ModeAtlasId {
                    slug: &arch.slug,
                    stance,
                }
                .atlas_name();
                ships_media(&name).then_some((arch.unit_type_id, kind, name))
            })
        })
        .collect()
}

#[test]
fn shipped_loaded_atlases_are_admitted_with_their_identity() -> TestResult {
    let (app, catalog) = shipped_media()?;
    let atlases = shipped_load_atlases(&catalog);
    assert!(!atlases.is_empty(), "workers ship loaded atlases");
    let registry = app.world().resource::<FlipbookRegistry>();
    for (unit_type, kind, name) in &atlases {
        presentable(&app, *unit_type)?;
        let atlas = registry
            .get_load(*unit_type, *kind)
            .ok_or_else(|| format!("{name} is not registered"))?;
        assert_eq!(&atlas.meta.name, name);
        assert!(atlas.meta.actions.contains_key(&AnimState::Walk), "{name}");
    }
    assert_eq!(registry.loads_by_id.len(), atlases.len());
    Ok(())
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
/// unit is presentable exactly when the unit's own media ship. Mode hand-in v2 WP5 batch 2 gave
/// the last such stances (the Coven's) their own atlases, so every shipped burrowed stance has one
/// and the rules above bind only a future stance that ships without media; the test then holds
/// that the catalog still has burrowed stances and that each one with an atlas is the existing
/// mode media (the Lurker analogue's and the 21 of WP5).
#[test]
fn burrowed_stances_without_an_atlas_are_drawn_from_their_units_clips() -> TestResult {
    let (app, catalog) = shipped_media()?;
    let registry = app.world().resource::<FlipbookRegistry>();
    let with_atlas = shipped_mode_atlases(&catalog);
    let mut burrowed_with_atlas = 0_usize;
    for arch in catalog.archetypes() {
        for (index, mode) in arch.modes.iter().enumerate() {
            let index = u8::try_from(index)?;
            if !mode.burrowed {
                continue;
            }
            if with_atlas
                .iter()
                .any(|(_, id, at, _)| (*id, *at) == (arch.unit_type_id, index))
            {
                burrowed_with_atlas += 1;
                continue;
            }
            let name = asset_baker::mode_media::ModeAtlasId {
                slug: &arch.slug,
                stance: &mode.mode_name,
            }
            .atlas_name();
            assert!(!ships_media(&name), "{name}: no atlas metadata");
            for suffix in ["png", "ktx2"] {
                assert!(
                    !root()
                        .join("textures")
                        .join(format!("{name}.{suffix}"))
                        .exists(),
                    "{name}: no atlas texture ({suffix})"
                );
            }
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
        burrowed_with_atlas >= 1,
        "the catalog has burrowed stances, each with its own mode atlas"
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
    update_resident(&mut app)?;
    presentable(&app, unit_type)?;
    assert!(app
        .world()
        .resource::<FlipbookRegistry>()
        .modes_by_id
        .is_empty());
    Ok(())
}

/// Boots a temporary bundle with `slug`'s shipped files and, for each of `loaded`, a synthetic
/// loaded atlas `<slug>-<word>` holding the one looping slice `state`: four flat 2 × 2 frames,
/// made here as test data (no loaded media ship yet).
fn media_with_loads(
    catalog: &UnitCatalog,
    slug: &str,
    loaded: &[(&str, AnimState)],
) -> Result<App, Box<dyn std::error::Error>> {
    let directory = temporary_root()?;
    copy_media(directory.path(), slug, true)?;
    let textures = directory.path().join("textures");
    for (word, state) in loaded {
        let name = format!("{slug}-{word}");
        let slice = asset_baker::ActionSlice {
            start_frame: 0,
            frame_count: 4,
            looping: true,
            hold_last_frame: false,
            duration_ms: Some(4_000),
        };
        let metadata = FlipbookAtlasMeta {
            name: name.clone(),
            frame_width: 2,
            frame_height: 2,
            fps: 12,
            total_frames: 4,
            layout: asset_baker::FlipbookLayout::VerticalStrip,
            actions: std::collections::BTreeMap::from([(*state, slice)]),
            damaged: std::collections::BTreeMap::new(),
            morphs: std::collections::BTreeMap::new(),
            alpha: asset_baker::manifest::AtlasAlpha::Opaque,
        };
        std::fs::write(
            textures.join(format!("{name}.flipbook.ron")),
            ron::to_string(&metadata)?,
        )?;
        image::RgbaImage::from_pixel(2, 8, image::Rgba([90, 90, 90, 255]))
            .save(textures.join(format!("{name}.png")))?;
    }
    let mut app = app(
        directory.path(),
        catalog.clone(),
        LabState::default(),
        MediaFailurePolicy::default(),
    )?;
    update_resident(&mut app)?;
    Ok(app)
}

/// A harvester's loaded atlases are optional, each on its own: without one it is presentable and
/// nothing is bound for that load; with one, the atlas is bound for that kind of resource. One
/// without its Walk refuses the identity, as an incomplete mode atlas does.
#[test]
fn a_harvesters_loaded_atlases_are_optional_and_checked() -> TestResult {
    let catalog = bundle()?.catalogs.units;
    let (slug, unit_type) = catalog
        .archetypes()
        .find(|arch| arch.capabilities.harvester.is_some() && ships_media(&arch.slug))
        .map(|arch| (arch.slug.clone(), arch.unit_type_id))
        .ok_or("a shipped harvester")?;

    let app = media_with_loads(&catalog, &slug, &[])?;
    presentable(&app, unit_type)?;
    assert!(app
        .world()
        .resource::<FlipbookRegistry>()
        .loads_by_id
        .is_empty());

    let app = media_with_loads(&catalog, &slug, &[("gas", AnimState::Walk)])?;
    presentable(&app, unit_type)?;
    let registry = app.world().resource::<FlipbookRegistry>();
    let atlas = registry
        .get_load(unit_type, ResourceKind::Gas)
        .ok_or("the gas atlas is bound")?;
    assert_eq!(atlas.meta.name, format!("{slug}-gas"));
    assert!(registry.atlas_source(&atlas.texture).is_some());
    assert!(registry
        .get_load(unit_type, ResourceKind::Mineral)
        .is_none());

    let app = media_with_loads(&catalog, &slug, &[("minerals", AnimState::Idle)])?;
    let Err(error) = presentable(&app, unit_type) else {
        return Err("a loaded atlas without its Walk was admitted".into());
    };
    assert!(
        matches!(error, ClientMediaError::Unavailable { ref source, .. }
            if matches!(source.as_ref(), MediaLoadError::MissingAction { action: AnimState::Walk, .. })),
        "{error}"
    );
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
        update_resident(&mut app)?;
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
        update_resident(&mut app)?;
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
        update_resident(&mut app)?;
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
/// mode atlas loads with the alpha of its shipped file, never stripped or forced opaque, so a
/// keyed atlas reaches the shader with its matte. An atlas decoded from its PNG master is
/// `TextureFormat::Rgba8UnormSrgb` with the PNG's alpha bytes; one uploaded from its GPU file
/// (plan `2026-12-16-flipbook-media-memory.md`, WP-M2) is the production uploader's array of
/// the file's levels (BC7 blocks carry their alpha; this renderer-less app keeps its descriptor
/// only, B-399), and its alpha is counted on the CPU decode of the file. The branch's count of matted atlases waits for the re-bake (WP-M4): today
/// every shipped atlas is opaque.
#[test]
#[allow(clippy::too_many_lines)] // test code (charter §2.4 exempts tests)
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

    // Returns whether the shipped atlas holds a fully transparent texel at full size.
    let verify_image = |name: &str,
                        handle: &Handle<Image>|
     -> Result<bool, Box<dyn std::error::Error>> {
        let registered = images
            .get(handle)
            .ok_or_else(|| format!("{name}: missing Image asset"))?;
        let shipped = shipped_atlas::ShippedAtlas::load(&textures_dir, name)?;
        if let shipped_atlas::ShippedAtlas::Gpu { .. } = shipped {
            let expected = shipped.image();
            // The array a rendering client uploads is `expected`, the production uploader's
            // array of the file's levels; this renderer-less app keeps only its descriptor
            // (B-399), which must be that array's.
            assert_eq!(
                registered.texture_descriptor, expected.texture_descriptor,
                "{name}: the registered array's descriptor is not the GPU file's upload's"
            );
            assert!(
                registered.data.is_empty(),
                "{name}: a renderer-less app holds no atlas pixels"
            );
            for layer in 0..shipped.metadata().total_frames {
                if shipped.frame(layer)?.pixels().any(|px| px[3] == 0) {
                    return Ok(true);
                }
            }
            return Ok(false);
        }
        // A PNG-decoded array in this renderer-less app carries no bytes (B-399): the
        // upload a rendering client makes is rebuilt from the loader's decode and checked
        // against the registered descriptor and recorded source.
        let source = registry
            .atlas_source(handle)
            .ok_or_else(|| format!("{name}: no recorded source"))?;
        let files = asset_baker::media::read_unit_media(&textures_dir, name, None)?;
        assert!(
            matches!(&source.origin, client::AtlasOrigin::Png { blake3 } if *blake3 == files.png_digest),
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

#[allow(
    dead_code,
    reason = "shared by several test binaries that each use a subset"
)]
#[path = "support/gpu_file_fixture.rs"]
mod gpu_file_fixture;

#[allow(
    dead_code,
    reason = "shared by several test binaries that each use a subset"
)]
#[path = "support/shipped_atlas.rs"]
mod shipped_atlas;

/// [`gpu_file_bundle`]'s bundle: its root, catalog, the hero's id and slug, and the master's
/// SHA-256.
type GpuFileBundle = (tempfile::TempDir, UnitCatalog, UnitTypeId, String, String);

/// A temporary bundle in which the showcase hero ships only a GPU file (plan
/// `2026-12-16-flipbook-media-memory.md` WP2): its shipped manifest shrunk to 16-texel frames, its
/// shipped provenance record, and a KTX2 of `fixture`-built frames naming that record's master.
/// No PNG is copied. Returns the root, the hero's id and slug, and the master's SHA-256.
fn gpu_file_bundle(
    format: asset_baker::gpu_texture::ktx2_file::TextureFormat,
    edit: impl FnOnce(&mut asset_baker::gpu_texture::ktx2_file::TextureArray),
) -> Result<GpuFileBundle, Box<dyn std::error::Error>> {
    let catalog = bundle()?.catalogs.units;
    let archetype = catalog
        .archetypes()
        .find(|arch| arch.showcase_hero)
        .ok_or("showcase media")?;
    let (id, slug) = (archetype.unit_type_id, archetype.slug.clone());
    let directory = temporary_root()?;
    let textures = directory.path().join("textures");
    let mut meta = FlipbookAtlasMeta::load_from_ron(
        &root().join("textures").join(format!("{slug}.flipbook.ron")),
    )?;
    meta.frame_width = 16;
    meta.frame_height = 16;
    meta.save_to_ron(&textures.join(format!("{slug}.flipbook.ron")))?;
    let record = format!("{slug}.provenance.ron");
    std::fs::copy(
        root().join("textures").join(&record),
        textures.join(&record),
    )?;
    let master =
        asset_baker::provenance::MediaProvenance::load(&textures.join(&record))?.atlas_sha256;
    let mut texture = gpu_file_fixture::encode(
        &gpu_file_fixture::frames(16, meta.total_frames),
        format,
        &master,
    )?;
    edit(&mut texture);
    gpu_file_fixture::write(&textures.join(format!("{slug}.ktx2")), &texture)?;
    Ok((directory, catalog, id, slug, master))
}

/// WP2: an identity with a GPU file is admitted from it alone (no PNG exists here), uploaded as
/// one BC7 sRGB texture array with its whole mip chain, render-world only, and its evidence
/// names the master; the summary counts it as a GPU file. WP3 part 2 (D-4): startup uploads
/// nothing; the upload happens when a working set with the identity's faction is applied.
#[test]
fn a_gpu_file_is_admitted_without_its_png_as_a_bc7_array_with_its_mip_chain() -> TestResult {
    use asset_baker::gpu_texture::ktx2_file::TextureFormat as FileFormat;
    use bevy::render::{render_asset::RenderAssetUsages, render_resource::TextureFormat};

    let (directory, catalog, id, slug, master) = gpu_file_bundle(FileFormat::Bc7Srgb, |_| {})?;
    assert!(!directory
        .path()
        .join(format!("textures/{slug}.png"))
        .exists());
    let mut app = app(
        directory.path(),
        catalog,
        LabState::default(),
        MediaFailurePolicy::default(),
    )?;
    app.update();
    {
        let status = app.world().resource::<ClientMediaStatus>();
        let registry = app.world().resource::<FlipbookRegistry>();
        assert!(
            registry.atlas_sources.is_empty(),
            "startup uploads no atlas"
        );
        assert!(matches!(
            status.require(registry, id, AnimState::Idle),
            Err(ClientMediaError::NotResident { slug: ref not_resident }) if *not_resident == slug
        ));
        // Residency is not a property of the identity: outside every applied working set it is
        // presentable, as the tick draws it once its faction is requested (B-431).
        status.presentable(registry, id)?;
    }
    let faction = catalog_faction(&app, id)?;
    apply_factions(&mut app, &[faction])?;
    let status = app.world().resource::<ClientMediaStatus>();
    let registry = app.world().resource::<FlipbookRegistry>();
    status.require(registry, id, AnimState::Idle)?;
    status.presentable(registry, id)?;
    assert!(status.failure().is_none());
    assert!(
        status.summary_text().contains("Media tier full "),
        "{}",
        status.summary_text()
    );
    let audit = status.audit(id).ok_or("an audit record")?;
    assert_eq!(audit.master_sha256.as_deref(), Some(master.as_str()));
    assert_eq!(audit.png_digest, None, "the PNG is neither read nor hashed");
    assert!(
        status
            .summary_text()
            .contains("Atlases: 1 from GPU files, 0 decoded"),
        "{}",
        status.summary_text()
    );
    let handle = registry.get_texture(id).ok_or("a texture")?;
    let source = registry.atlas_source(&handle).ok_or("a source")?;
    assert_eq!(
        source.origin,
        client::AtlasOrigin::Ktx2 {
            master_sha256: master
        }
    );
    assert_eq!(source.format, TextureFormat::Bc7RgbaUnormSrgb);
    let image = app
        .world()
        .resource::<Assets<Image>>()
        .get(&handle)
        .ok_or("the array is added")?;
    assert_eq!(image.asset_usage, RenderAssetUsages::RENDER_WORLD);
    assert_eq!(
        image.texture_descriptor.format,
        TextureFormat::Bc7RgbaUnormSrgb
    );
    assert_eq!(
        image.texture_descriptor.mip_level_count, 3,
        "16, 8 and 4 texels"
    );
    let meta = registry.get_meta(id).ok_or("metadata")?;
    assert_eq!(
        image.texture_descriptor.size.depth_or_array_layers,
        meta.total_frames
    );
    // BC7 blocks of 16 bytes: (16 + 4 + 1) blocks a layer; this renderer-less app keeps the
    // descriptor and none of the bytes (B-399).
    assert_eq!(array_bytes(image), 21 * 16 * u64::from(meta.total_frames));
    assert!(
        image.data.is_empty(),
        "a renderer-less app holds no atlas pixels"
    );
    let portrait = app.world().resource::<client::lab_portrait::LabPortrait>();
    assert!(
        portrait.image_of(TextureFormat::Bc7RgbaUnormSrgb).is_some(),
        "the Lab portrait can copy a BC7 frame"
    );
    Ok(())
}

/// WP2 (D-2, Amendment 2 §A2.4): a GPU file that names another master, has another layer count
/// or another format than its manifest and record allow is the identity's typed failure; the
/// PNG next to it is never decoded instead.
#[test]
fn a_gpu_file_that_differs_is_a_typed_failure_and_the_png_is_never_used_instead() -> TestResult {
    use asset_baker::gpu_media::GpuMediaError;
    use asset_baker::gpu_texture::{ktx2_file::TextureFormat as FileFormat, KEY_SOURCE_PNG};

    type Edit = Box<dyn FnOnce(&mut asset_baker::gpu_texture::ktx2_file::TextureArray)>;
    type Case = (&'static str, FileFormat, Edit, fn(&GpuMediaError) -> bool);
    let cases: Vec<Case> = vec![
        (
            "stale master",
            FileFormat::Bc7Srgb,
            Box::new(|texture| {
                texture
                    .key_values
                    .insert(KEY_SOURCE_PNG.into(), "0".repeat(64));
            }),
            |cause| matches!(cause, GpuMediaError::StaleMaster { .. }),
        ),
        (
            "one layer short",
            FileFormat::Bc7Srgb,
            Box::new(|texture| {
                let layers = texture.layers as usize;
                for level in &mut texture.levels {
                    level.truncate(level.len() / layers * (layers - 1));
                }
                texture.layers -= 1;
            }),
            |cause| matches!(cause, GpuMediaError::LayerCount { .. }),
        ),
        (
            "RGBA8 without the owner's fallback",
            FileFormat::Rgba8Srgb,
            Box::new(|texture| {
                texture
                    .key_values
                    .remove(asset_baker::gpu_texture::KEY_FALLBACK);
            }),
            |cause| matches!(cause, GpuMediaError::FallbackRule { .. }),
        ),
    ];
    for (name, format, edit, expected) in cases {
        let (directory, catalog, id, slug, _) = gpu_file_bundle(format, edit)?;
        // A decodable PNG of the manifest's strip is present, and still not used (WP-M2: the
        // shipped master is not read; after work package M3 it is not in this repository).
        let meta = FlipbookAtlasMeta::load_from_ron(
            &directory
                .path()
                .join(format!("textures/{slug}.flipbook.ron")),
        )?;
        image::RgbaImage::from_pixel(
            meta.frame_width,
            meta.frame_height * meta.total_frames,
            image::Rgba([90, 120, 150, 255]),
        )
        .save(directory.path().join(format!("textures/{slug}.png")))?;
        let mut app = app(
            directory.path(),
            catalog,
            LabState::default(),
            MediaFailurePolicy::default(),
        )?;
        app.update();
        let status = app.world().resource::<ClientMediaStatus>();
        let registry = app.world().resource::<FlipbookRegistry>();
        assert!(
            registry.get_texture(id).is_none(),
            "{name}: nothing uploaded"
        );
        assert_eq!(
            status.audit(id).ok_or("an audit record")?.status,
            MediaAuditStatus::MalformedAsset,
            "{name}"
        );
        let refusal = status.require(registry, id, AnimState::Idle);
        let cause = match &refusal {
            Err(ClientMediaError::Unavailable { source, .. }) => match &**source {
                MediaLoadError::GpuTexture { cause, .. } => Some(cause),
                _ => None,
            },
            _ => None,
        };
        assert!(
            cause.is_some_and(|cause| expected(cause)),
            "{name}: {refusal:?}"
        );
    }
    Ok(())
}

/// D-2: on an adapter without BC texture compression a BC7 GPU file is refused, nothing is
/// uploaded or decoded in its place, and presentation stops with `NoBlockCompression`; the
/// same bundle is admitted on an adapter with BC.
#[test]
fn a_bc7_file_without_block_compression_stops_presentation_and_uploads_nothing() -> TestResult {
    let assets = root();
    let catalog = bundle()?.catalogs.units;
    let slug = catalog
        .archetypes()
        .find(|archetype| archetype.showcase_hero)
        .ok_or("a showcase hero")?
        .slug
        .clone();
    let directory = tempfile::tempdir()?;
    let textures = directory.path().join("textures");
    std::fs::create_dir(&textures)?;
    let mut meta =
        FlipbookAtlasMeta::load_from_ron(&assets.join(format!("textures/{slug}.flipbook.ron")))?;
    meta.frame_width = 8;
    meta.frame_height = 8;
    meta.save_to_ron(&textures.join(format!("{slug}.flipbook.ron")))?;
    let record = format!("{slug}.provenance.ron");
    std::fs::copy(
        assets.join("textures").join(&record),
        textures.join(&record),
    )?;
    let master =
        asset_baker::provenance::MediaProvenance::load(&textures.join(&record))?.atlas_sha256;
    let texture = gpu_file_fixture::encode(
        &gpu_file_fixture::frames(8, meta.total_frames),
        asset_baker::gpu_texture::ktx2_file::TextureFormat::Bc7Srgb,
        &master,
    )?;
    gpu_file_fixture::write(&textures.join(format!("{slug}.ktx2")), &texture)?;

    let without_bc = client::media::MediaDevice {
        limits: None,
        block_compression: false,
        layout: client::media::TextureLayout::Exact,
    };
    let mut images = Assets::<Image>::default();
    let (registry, status) = client::media::load_registry(
        &textures,
        &catalog,
        &mut images,
        without_bc,
        client::media::AtlasPixels::Upload,
        MediaFailurePolicy::default(),
    );
    assert!(matches!(
        status.failure(),
        Some(ClientMediaError::NoBlockCompression { atlas }) if *atlas == slug
    ));
    assert_eq!(images.len(), 0, "nothing uploaded, nothing decoded instead");
    assert!(registry.atlas_sources.is_empty());

    let (registry, status) = client::media::load_registry(
        &textures,
        &catalog,
        &mut images,
        client::media::MediaDevice::CPU_ONLY,
        client::media::AtlasPixels::Upload,
        MediaFailurePolicy::default(),
    );
    assert!(status.failure().is_none());
    assert!(status.has_gpu_atlases());
    assert!(
        registry.atlas_sources.is_empty(),
        "admission uploads nothing"
    );
    assert_eq!(images.len(), 0);
    Ok(())
}

/// WP3 (D-5, Amendment 2 §A2.5): the tier of a session's working set is chosen from the GPU
/// files' headers alone. The fixture identity's 16-texel BC7 file holds levels of 16, 8 and 4
/// texels; its faction's working set counts it once, the tiers' first mips drop its finer
/// levels, and a budget below the finest tier's bytes steps down the ladder.
#[test]
fn a_working_set_tier_is_chosen_from_the_gpu_file_headers() -> TestResult {
    use client::media_budget::{BudgetSelection, MediaBudget};
    use client::media_working_set::WorkingSet;

    let (directory, catalog, id, _slug, _) = gpu_file_bundle(
        asset_baker::gpu_texture::ktx2_file::TextureFormat::Bc7Srgb,
        |_| {},
    )?;
    let mut images = Assets::<Image>::default();
    let (_registry, status) = client::media::load_registry(
        &directory.path().join("textures"),
        &catalog,
        &mut images,
        client::media::MediaDevice::CPU_ONLY,
        client::media::AtlasPixels::Upload,
        MediaFailurePolicy::default(),
    );
    let faction = catalog.get(id)?.faction;
    let set = WorkingSet::of_factions(&catalog, &std::collections::BTreeSet::from([faction]));
    let uploads = status.working_set_uploads(&set);
    let gpu: Vec<_> = uploads
        .iter()
        .filter(|upload| upload.atlas.has_chain)
        .collect();
    assert_eq!(gpu.len(), 1, "only the fixture identity ships a GPU file");
    let layers = u64::from(gpu[0].atlas.layers);
    let budget = MediaBudget::load(&root(), &BudgetSelection::default())?;
    let only_gpu = [gpu[0].clone()];
    let full = budget.choose(&only_gpu, client::media::TextureLayout::Exact)?;
    assert_eq!((full.index, full.bytes), (0, 21 * 16 * layers));
    let mut tight = budget.clone();
    tight.budget_bytes = tight.beside_bytes + 21 * 16 * layers - 1;
    let half = tight.choose(&only_gpu, client::media::TextureLayout::Exact)?;
    assert_eq!(
        (tight.tiers[half.index].first_mip, half.bytes),
        (1, 5 * 16 * layers),
        "8 and 4 texels: 4 + 1 blocks a layer"
    );
    let forced = MediaBudget::load(
        &root(),
        &BudgetSelection {
            tier: Some("quarter_without_damaged".into()),
            ..BudgetSelection::default()
        },
    )?;
    assert_eq!(
        forced
            .choose(&only_gpu, client::media::TextureLayout::Exact)?
            .bytes,
        16 * layers
    );
    assert_eq!(
        status.working_set_tier(&set, &budget)?,
        status.working_set_tier(&set, &budget)?,
        "same inputs, same tier"
    );
    Ok(())
}

/// Adds Bevy's asset tracking for images to `app`, so that an image whose last strong handle
/// is dropped leaves `Assets<Image>` on the next update, as in the client.
/// The bytes the levels of texture array `image` occupy on the GPU, from its descriptor (a
/// renderer-less app keeps no pixel bytes, B-399): whole blocks of its format per level and
/// layer.
fn array_bytes(image: &Image) -> u64 {
    let descriptor = &image.texture_descriptor;
    let (block_width, block_height) = descriptor.format.block_dimensions();
    let block_bytes = u64::from(descriptor.format.block_copy_size(None).unwrap_or(0));
    (0..descriptor.mip_level_count)
        .map(|level| {
            let width = (descriptor.size.width >> level).max(1);
            let height = (descriptor.size.height >> level).max(1);
            u64::from(width.div_ceil(block_width)) * u64::from(height.div_ceil(block_height))
        })
        .sum::<u64>()
        * block_bytes
        * u64::from(descriptor.size.depth_or_array_layers)
}

fn track_images(app: &mut App) {
    app.add_plugins(AssetPlugin::default())
        .init_asset::<Image>();
}

/// The faction of `id` in `app`'s catalog.
fn catalog_faction(
    app: &App,
    id: UnitTypeId,
) -> Result<sim_types::FactionId, Box<dyn std::error::Error>> {
    Ok(app
        .world()
        .resource::<client::CatalogResource>()
        .0
        .get(id)?
        .faction)
}

/// Applies the working set of `factions` to `app`'s media under the shipped default budget, as
/// a session of those factions does.
fn apply_factions(
    app: &mut App,
    factions: &[sim_types::FactionId],
) -> Result<client::media_budget::TierChoice, Box<dyn std::error::Error>> {
    let budget = client::media_budget::MediaBudget::load(
        &root(),
        &client::media_budget::BudgetSelection::default(),
    )?;
    apply_set(app, factions, &budget)
}

/// Applies the working set of `factions` to `app`'s media under `budget`.
fn apply_set(
    app: &mut App,
    factions: &[sim_types::FactionId],
    budget: &client::media_budget::MediaBudget,
) -> Result<client::media_budget::TierChoice, Box<dyn std::error::Error>> {
    let world = app.world_mut();
    let set = client::media_working_set::WorkingSet::of_factions(
        &world.resource::<client::CatalogResource>().0,
        &factions.iter().copied().collect(),
    );
    let mut status = world
        .remove_resource::<ClientMediaStatus>()
        .ok_or("media status")?;
    let mut registry = world
        .remove_resource::<FlipbookRegistry>()
        .ok_or("registry")?;
    let applied = status.apply_working_set(
        &set,
        budget,
        &mut registry,
        &mut world.resource_mut::<Assets<Image>>(),
    );
    world.insert_resource(status);
    world.insert_resource(registry);
    Ok(applied?)
}

/// A temporary bundle in which every catalog identity ships only a GPU file of 16-texel frames
/// (no PNG, no mode atlas, no concept control), each naming its shipped provenance record's
/// master, so identities whose shipped atlases are copies of one master share one upload.
fn catalog_gpu_bundle() -> Result<(tempfile::TempDir, UnitCatalog), Box<dyn std::error::Error>> {
    use asset_baker::gpu_texture::{ktx2_file::TextureFormat, KEY_SOURCE_PNG};

    let catalog = bundle()?.catalogs.units;
    let directory = temporary_root()?;
    let textures = directory.path().join("textures");
    // PERFORMANCE RATIONALE:
    // Why: BC7 encoding dominates the fixture; ~150 identities share a few frame counts.
    // What: encode one array per frame count and only change the master key per identity.
    // Trade-off: every identity of one frame count has the same pixels, which no test compares.
    let mut encoded: std::collections::BTreeMap<
        u32,
        asset_baker::gpu_texture::ktx2_file::TextureArray,
    > = std::collections::BTreeMap::new();
    for archetype in catalog.archetypes() {
        let slug = &archetype.slug;
        let mut meta = FlipbookAtlasMeta::load_from_ron(
            &root().join("textures").join(format!("{slug}.flipbook.ron")),
        )?;
        meta.frame_width = 16;
        meta.frame_height = 16;
        meta.save_to_ron(&textures.join(format!("{slug}.flipbook.ron")))?;
        let record = format!("{slug}.provenance.ron");
        std::fs::copy(
            root().join("textures").join(&record),
            textures.join(&record),
        )?;
        let master =
            asset_baker::provenance::MediaProvenance::load(&textures.join(&record))?.atlas_sha256;
        let mut texture = match encoded.entry(meta.total_frames) {
            std::collections::btree_map::Entry::Occupied(entry) => entry.get().clone(),
            std::collections::btree_map::Entry::Vacant(entry) => entry
                .insert(gpu_file_fixture::encode(
                    &gpu_file_fixture::frames(16, meta.total_frames),
                    TextureFormat::Bc7Srgb,
                    &master,
                )?)
                .clone(),
        };
        texture.key_values.insert(KEY_SOURCE_PNG.into(), master);
        gpu_file_fixture::write(&textures.join(format!("{slug}.ktx2")), &texture)?;
    }
    Ok((directory, catalog))
}

/// WP3 part 2 (D-4, §A2.2, plan §7): startup uploads no atlas, and cycling the whole catalog
/// faction by faction holds one working set at a time: each faction's identities (with the
/// units they create) are presentable, exactly the set's distinct uploads are resident, their
/// bytes are the tier's count and within the budget, and the previous faction's uploads it does
/// not share are dropped from `Assets<Image>` once Bevy processes the dropped handles.
#[test]
fn cycling_the_catalog_faction_by_faction_keeps_one_working_set_resident() -> TestResult {
    let (directory, catalog) = catalog_gpu_bundle()?;
    let mut app = app(
        directory.path(),
        catalog.clone(),
        LabState::default(),
        MediaFailurePolicy::default(),
    )?;
    track_images(&mut app);
    app.update();
    {
        let status = app.world().resource::<ClientMediaStatus>();
        assert!(status.failure().is_none(), "{:?}", status.failure());
        assert!(status.has_gpu_atlases());
        assert_eq!(
            status.resident_gpu_textures().count(),
            0,
            "startup uploads none"
        );
        assert!(app
            .world()
            .resource::<FlipbookRegistry>()
            .atlas_sources
            .is_empty());
    }
    let budget = client::media_budget::MediaBudget::load(
        &root(),
        &client::media_budget::BudgetSelection::default(),
    )?;
    let walk = client::media_working_set::WorkingSet::catalog_by_faction(&catalog);
    assert!(walk.len() > 1, "the walk crosses factions");
    let mut previous: Vec<AssetId<Image>> = Vec::new();
    for (faction, set) in &walk {
        let choice = apply_set(&mut app, &[*faction], &budget)?;
        app.update();
        let status = app.world().resource::<ClientMediaStatus>();
        let registry = app.world().resource::<FlipbookRegistry>();
        let images = app.world().resource::<Assets<Image>>();
        for id in set.identities() {
            status.presentable(registry, id)?;
        }
        let resident: Vec<AssetId<Image>> =
            status.resident_gpu_textures().map(Handle::id).collect();
        assert_eq!(
            resident.len(),
            status.working_set_uploads(set).len(),
            "{faction:?}: one upload per distinct atlas of the set"
        );
        let bytes: u64 = resident
            .iter()
            .map(|id| images.get(*id).map_or(0, array_bytes))
            .sum();
        assert_eq!(
            bytes, choice.bytes,
            "{faction:?}: the tier's count is what is uploaded"
        );
        assert!(
            bytes + budget.beside_bytes <= budget.budget_bytes,
            "{faction:?}: within the budget"
        );
        for id in previous.iter().filter(|id| !resident.contains(id)) {
            assert!(
                images.get(*id).is_none(),
                "{faction:?}: a released atlas is freed"
            );
        }
        for archetype in catalog
            .archetypes()
            .filter(|arch| !set.contains(arch.unit_type_id))
        {
            let shares = registry
                .get_texture(archetype.unit_type_id)
                .is_some_and(|handle| resident.contains(&handle.id()));
            if !shares {
                assert!(
                    matches!(
                        status.require(registry, archetype.unit_type_id, AnimState::Idle),
                        Err(ClientMediaError::NotResident { .. })
                    ),
                    "{faction:?}: {} lies outside the working set",
                    archetype.slug
                );
            }
        }
        previous = resident;
    }
    Ok(())
}

/// A working set read in the background: what is to come first is resident first, an identity still
/// to come is awaited by a live battle and never a failure, the end is what applying the set at
/// once gives, and applying another set meanwhile abandons the reading.
#[test]
fn a_working_set_read_in_the_background_ends_as_one_applied_at_once() -> TestResult {
    use client::media_working_set::WorkingSet;
    let (directory, catalog) = catalog_gpu_bundle()?;
    let mut app = app(
        directory.path(),
        catalog.clone(),
        LabState::default(),
        MediaFailurePolicy::default(),
    )?;
    track_images(&mut app);
    app.update();
    let budget = client::media_budget::MediaBudget::load(
        &root(),
        &client::media_budget::BudgetSelection::default(),
    )?;
    let walk = WorkingSet::catalog_by_faction(&catalog);
    let (_, set) = walk.first().ok_or("a faction")?;
    let (other, other_set) = walk.get(1).ok_or("another faction")?;
    let last = set.identities().last().ok_or("an identity")?;
    let mut first = WorkingSet::default();
    first.extend(&catalog, [last]);

    let world = app.world_mut();
    let mut status = world
        .remove_resource::<ClientMediaStatus>()
        .ok_or("media status")?;
    let mut registry = world
        .remove_resource::<FlipbookRegistry>()
        .ok_or("registry")?;
    let mut images = world.resource_mut::<Assets<Image>>();
    status.begin_working_set(set, &first, &budget, &mut registry)?;
    assert!(status.is_reading() && status.first_reads_pending().is_some());
    let begun = std::time::Instant::now();
    let mut waited_for_others = false;
    while status.is_reading() {
        assert!(begun.elapsed().as_secs() < 60, "the reads must end");
        // About one of these small atlases a call.
        status.receive_reads(16 * 1024, &mut registry, &mut images)?;
        for id in set.identities() {
            status.require_live(&registry, id, AnimState::Idle)?;
            status.presentable(&registry, id)?;
        }
        if status.first_reads_pending().is_none() {
            status.require(&registry, last, AnimState::Idle)?;
            waited_for_others |= status.is_reading();
        }
        std::thread::yield_now();
    }
    assert!(waited_for_others, "the first ones do not wait for the rest");
    for id in set.identities() {
        status.require(&registry, id, AnimState::Idle)?;
    }
    let resident = status.resident_gpu_textures().count();
    assert_eq!(resident, status.working_set_uploads(set).len());

    status.begin_working_set(other_set, &first, &budget, &mut registry)?;
    status.apply_working_set(set, &budget, &mut registry, &mut images)?;
    assert!(!status.is_reading(), "abandoned");
    let resident = status.resident_gpu_textures().count();
    assert_eq!(resident, status.working_set_uploads(set).len());
    app.world_mut().insert_resource(status);
    app.world_mut().insert_resource(registry);
    apply_set(&mut app, &[*other], &budget)?;
    Ok(())
}

/// WP3 part 2 (D-5, §A2.5): a tier from mip 1 uploads the file without its finest level (half
/// the side, one level fewer); a tier change re-uploads, and the same set and tier again upload
/// nothing new.
#[test]
fn a_tier_from_mip_one_uploads_from_the_second_level_and_a_tier_change_re_uploads() -> TestResult {
    let (directory, catalog, id, _slug, _) = gpu_file_bundle(
        asset_baker::gpu_texture::ktx2_file::TextureFormat::Bc7Srgb,
        |_| {},
    )?;
    let mut app = app(
        directory.path(),
        catalog,
        LabState::default(),
        MediaFailurePolicy::default(),
    )?;
    track_images(&mut app);
    app.update();
    let faction = catalog_faction(&app, id)?;
    let mut budget = client::media_budget::MediaBudget::load(
        &root(),
        &client::media_budget::BudgetSelection {
            tier: Some("half".into()),
            ..Default::default()
        },
    )?;
    let choice = apply_set(&mut app, &[faction], &budget)?;
    assert!(choice.forced);
    let texture_of = |app: &App| -> Result<(AssetId<Image>, u32, u32), Box<dyn std::error::Error>> {
        let handle = app
            .world()
            .resource::<FlipbookRegistry>()
            .get_texture(id)
            .ok_or("resident")?;
        let image = app
            .world()
            .resource::<Assets<Image>>()
            .get(&handle)
            .ok_or("uploaded")?;
        Ok((
            handle.id(),
            image.texture_descriptor.size.width,
            image.texture_descriptor.mip_level_count,
        ))
    };
    let (half, width, mips) = texture_of(&app)?;
    assert_eq!((width, mips), (8, 2), "8 and 4 texels");
    let summary = app
        .world()
        .resource::<ClientMediaStatus>()
        .summary_text()
        .to_owned();
    assert!(summary.contains("Media tier half (from mip 1"), "{summary}");
    assert!(summary.contains("(forced by --media-tier)"), "{summary}");
    apply_set(&mut app, &[faction], &budget)?;
    assert_eq!(
        texture_of(&app)?.0,
        half,
        "the same set and tier upload nothing"
    );
    budget.forced = Some(0);
    apply_set(&mut app, &[faction], &budget)?;
    let (full, width, mips) = texture_of(&app)?;
    assert_ne!(full, half, "a tier change re-uploads");
    assert_eq!((width, mips), (16, 3));
    app.update();
    assert!(app.world().resource::<Assets<Image>>().get(half).is_none());
    Ok(())
}

/// Writes a damaged companion `<slug>.damaged` beside the GPU-file identity of `bundle` (a
/// temporary test fixture, never shipped): its manifest (the identity's with `frames` frames of
/// damaged Idle and no action), its record (the identity's, renamed, naming `master`) and a
/// KTX2 of `side`-texel fixture frames naming `master`.
fn write_companion(bundle: &GpuFileBundle, frames: u32, side: u32, master: &str) -> TestResult {
    use asset_baker::manifest::{damaged_companion_name, ActionSlice};
    let (directory, _, _, slug, _) = bundle;
    let textures = directory.path().join("textures");
    let name = damaged_companion_name(slug);
    let mut meta =
        FlipbookAtlasMeta::load_from_ron(&textures.join(format!("{slug}.flipbook.ron")))?;
    meta.name.clone_from(&name);
    meta.frame_width = side;
    meta.frame_height = side;
    meta.total_frames = frames;
    meta.actions.clear();
    meta.morphs.clear();
    meta.damaged.insert(
        AnimState::Idle,
        ActionSlice {
            start_frame: 0,
            frame_count: frames,
            looping: true,
            hold_last_frame: false,
            duration_ms: None,
        },
    );
    meta.save_to_ron(&textures.join(format!("{name}.flipbook.ron")))?;
    let mut record = asset_baker::provenance::MediaProvenance::load(
        &textures.join(format!("{slug}.provenance.ron")),
    )?;
    record.name.clone_from(&name);
    master.clone_into(&mut record.atlas_sha256);
    record.save(&textures.join(format!("{name}.provenance.ron")))?;
    let texture = gpu_file_fixture::encode(
        &gpu_file_fixture::frames(side, frames),
        asset_baker::gpu_texture::ktx2_file::TextureFormat::Bc7Srgb,
        master,
    )?;
    gpu_file_fixture::write(&textures.join(format!("{name}.ktx2")), &texture)?;
    Ok(())
}

/// Memory plan D-4 (companion composition): an identity's damaged companion is admitted with it
/// (its footprint joins the identity's own upload); under a tier with damaged clips the resident
/// array is the identity's layers followed by the companion's and the registry's manifest has the
/// companion's slice shifted into `damaged`; under a tier without them the plain array and
/// manifest are resident and the composed array is freed. A companion of another frame size
/// makes its identity unavailable with a typed reason.
#[test]
#[allow(clippy::too_many_lines)]
fn a_damaged_companion_is_composed_into_its_identitys_array_only_under_a_damaged_tier() -> TestResult
{
    use asset_baker::gpu_texture::ktx2_file::TextureFormat;
    let bundle = gpu_file_bundle(TextureFormat::Bc7Srgb, |_| {})?;
    write_companion(&bundle, 2, 16, &"c".repeat(64))?;
    let (directory, catalog, id, _, _) = bundle;
    let mut game = app(
        directory.path(),
        catalog,
        LabState::default(),
        MediaFailurePolicy::default(),
    )?;
    track_images(&mut game);
    game.update();
    let faction = catalog_faction(&game, id)?;
    let set = client::media_working_set::WorkingSet::of_factions(
        &game.world().resource::<client::CatalogResource>().0,
        &[faction].into_iter().collect(),
    );
    let uploads = game
        .world()
        .resource::<ClientMediaStatus>()
        .working_set_uploads(&set);
    let companion = uploads
        .iter()
        .find_map(|upload| upload.companion.as_ref())
        .ok_or("the identity's upload carries its companion")?;
    assert_eq!((companion.layers, companion.width), (2, 16));
    let plain_frames = game
        .world()
        .resource::<FlipbookRegistry>()
        .manifests_by_id
        .get(&id)
        .ok_or("admitted")?
        .total_frames;
    let tier = |name: &str| {
        client::media_budget::MediaBudget::load(
            &root(),
            &client::media_budget::BudgetSelection {
                tier: Some(name.into()),
                ..Default::default()
            },
        )
    };
    let resident = |game: &App| -> Result<
        (AssetId<Image>, u32, FlipbookAtlasMeta),
        Box<dyn std::error::Error>,
    > {
        let registry = game.world().resource::<FlipbookRegistry>();
        let handle = registry.get_texture(id).ok_or("resident")?;
        let image = game
            .world()
            .resource::<Assets<Image>>()
            .get(&handle)
            .ok_or("uploaded")?;
        let manifest = registry.manifests_by_id.get(&id).ok_or("manifest")?.clone();
        Ok((
            handle.id(),
            image.texture_descriptor.size.depth_or_array_layers,
            manifest,
        ))
    };
    apply_set(&mut game, &[faction], &tier("full")?)?;
    let (composed, layers, manifest) = resident(&game)?;
    assert_eq!(layers, plain_frames + 2);
    assert_eq!(manifest.total_frames, plain_frames + 2);
    let damaged = manifest
        .damaged
        .get(&AnimState::Idle)
        .ok_or("damaged Idle")?;
    assert_eq!(
        (damaged.start_frame, damaged.frame_count),
        (plain_frames, 2)
    );
    presentable(&game, id)?;

    apply_set(&mut game, &[faction], &tier("full_without_damaged")?)?;
    let (plain, layers, manifest) = resident(&game)?;
    assert_ne!(plain, composed);
    assert_eq!(layers, plain_frames);
    assert_eq!(manifest.total_frames, plain_frames);
    assert!(
        manifest.damaged.is_empty(),
        "D-3's fallback: no damaged map"
    );
    game.update();
    assert!(
        game.world()
            .resource::<Assets<Image>>()
            .get(composed)
            .is_none(),
        "the composed array is freed"
    );

    let bundle = gpu_file_bundle(TextureFormat::Bc7Srgb, |_| {})?;
    write_companion(&bundle, 2, 8, &"c".repeat(64))?;
    let (directory, catalog, id, _, _) = bundle;
    let mut app = app(
        directory.path(),
        catalog,
        LabState::default(),
        MediaFailurePolicy::default(),
    )?;
    app.update();
    let Err(refused) = presentable(&app, id) else {
        return Err("a companion of another frame size is refused".into());
    };
    assert!(format!("{refused:?}").contains("Companion"), "{refused:?}");
    Ok(())
}

/// WP5 (D-3): a trimmed GPU file (level 0 is its content rectangle) is admitted; while it is
/// resident the registry holds its content window, which the bubble uniform carries in its three
/// content lanes; releasing the upload drops the window; and a tier whose first level would not
/// be whole BC7 blocks is a typed failure, never an upload the device refuses.
#[test]
fn a_trimmed_gpu_file_is_resident_with_its_content_window() -> TestResult {
    use asset_baker::gpu_texture::{
        ktx2_file::TextureFormat, mips::ContentRect, KEY_CONTENT_RECT, KEY_SOURCE_PNG,
    };
    let rect = ContentRect {
        x: 4,
        y: 8,
        width: 12,
        height: 8,
    };
    let (directory, catalog, id, _slug, _) = gpu_file_bundle(TextureFormat::Bc7Srgb, |texture| {
        let master = texture.key_values[KEY_SOURCE_PNG].clone();
        let frames: Vec<_> = gpu_file_fixture::frames(16, texture.layers)
            .iter()
            .map(|frame| rect.crop(frame))
            .collect();
        // A refused encode leaves the untrimmed file, which the size check below rejects.
        if let Ok(mut trimmed) = gpu_file_fixture::encode(&frames, TextureFormat::Bc7Srgb, &master)
        {
            trimmed
                .key_values
                .insert(KEY_CONTENT_RECT.into(), rect.to_string());
            *texture = trimmed;
        }
    })?;
    let mut app = app(
        directory.path(),
        catalog,
        LabState::default(),
        MediaFailurePolicy::default(),
    )?;
    track_images(&mut app);
    app.update();
    {
        let status = app.world().resource::<ClientMediaStatus>();
        assert!(status.failure().is_none(), "{:?}", status.failure());
    }
    let faction = catalog_faction(&app, id)?;
    apply_factions(&mut app, &[faction])?;
    let registry = app.world().resource::<FlipbookRegistry>();
    let texture = registry.get_texture(id).ok_or("resident")?;
    let window = registry
        .content_window(Some(&texture))
        .ok_or("a trimmed upload has a content window")?;
    assert_eq!(
        window,
        client::ContentWindow::new(rect, [16, 16])?.ok_or("trimmed")?
    );
    let image = app
        .world()
        .resource::<Assets<Image>>()
        .get(&texture)
        .ok_or("uploaded")?;
    assert_eq!(
        (
            image.texture_descriptor.size.width,
            image.texture_descriptor.size.height
        ),
        (12, 8),
        "the upload holds the rectangle"
    );
    let uniform = client::BubbleUniformGpu::default().with_content_window(Some(window));
    assert_eq!(
        [
            uniform.content_origin,
            uniform.content_size,
            uniform.content_frame
        ],
        [0x0008_0004, 0x0008_000c, 0x0010_0010],
        "x | y << 16, width | height << 16, frame"
    );
    let texture_id = texture.id();
    drop(texture);

    // Leaving the faction releases the upload and its window.
    apply_factions(&mut app, &[])?;
    assert!(!app
        .world()
        .resource::<FlipbookRegistry>()
        .content_windows
        .contains_key(&texture_id));

    // From mip 1 the rectangle's level is 6x4: not whole blocks, a typed failure.
    let budget = client::media_budget::MediaBudget::load(
        &root(),
        &client::media_budget::BudgetSelection {
            tier: Some("half".into()),
            ..Default::default()
        },
    )?;
    let refused = apply_set(&mut app, &[faction], &budget);
    let message = refused
        .err()
        .map_or_else(String::new, |error| error.to_string());
    assert!(message.contains("not whole 4x4 blocks"), "{message}");
    Ok(())
}

/// WP3 part 2 (D-4): the production residency system makes the Visual Lab's lineup factions
/// resident while the Lab tab is open, uploads nothing more on later frames, and releases them
/// when no tab shows them.
#[test]
fn the_residency_system_follows_the_lab_tab_and_is_idle_in_steady_state() -> TestResult {
    let (directory, catalog, id, _slug, _) = gpu_file_bundle(
        asset_baker::gpu_texture::ktx2_file::TextureFormat::Bc7Srgb,
        |_| {},
    )?;
    let mut app = app(
        directory.path(),
        catalog,
        LabState {
            current_tab: LabTab::VisualLab,
            ..LabState::default()
        },
        MediaFailurePolicy::default(),
    )?;
    track_images(&mut app);
    app.add_systems(Update, client::media::apply_media_residency_system);
    app.update();
    let resident = |app: &App| {
        app.world()
            .resource::<FlipbookRegistry>()
            .get_texture(id)
            .map(|handle| handle.id())
    };
    let first = resident(&app).ok_or("the Lab's hero is resident")?;
    {
        let status = app.world().resource::<ClientMediaStatus>();
        assert!(status.failure().is_none(), "{:?}", status.failure());
        status.require(
            app.world().resource::<FlipbookRegistry>(),
            id,
            AnimState::Idle,
        )?;
    }
    app.update();
    app.update();
    assert_eq!(
        resident(&app),
        Some(first),
        "no re-upload while nothing changes"
    );
    app.world_mut().resource_mut::<LabState>().current_tab = LabTab::LiveBattle;
    app.update();
    app.update();
    assert_eq!(resident(&app), None, "no tab shows the hero's faction");
    assert!(app.world().resource::<Assets<Image>>().get(first).is_none());
    Ok(())
}

/// A temporary bundle in which `slug`'s shipped manifest is changed by `edit`, booted.
fn media_edited(
    catalog: &UnitCatalog,
    slug: &str,
    edit: impl Fn(&mut FlipbookAtlasMeta),
) -> Result<(tempfile::TempDir, App), Box<dyn std::error::Error>> {
    let directory = temporary_root()?;
    copy_media(directory.path(), slug, true)?;
    let metadata_path = directory
        .path()
        .join("textures")
        .join(format!("{slug}.flipbook.ron"));
    let mut metadata: FlipbookAtlasMeta = ron::from_str(&std::fs::read_to_string(&metadata_path)?)?;
    edit(&mut metadata);
    std::fs::write(&metadata_path, ron::to_string(&metadata)?)?;
    let mut app = app(
        directory.path(),
        catalog.clone(),
        LabState::default(),
        MediaFailurePolicy::default(),
    )?;
    update_resident(&mut app)?;
    Ok((directory, app))
}

/// Damaged media WP3 (plan `2026-12-16-damaged-media-state.md` §6): a temporary bundle whose
/// identity packs a damaged Idle slice (D-2 (a), still accepted) is admitted with the slice in
/// its registered manifest, and the shipped bundle, which holds no damaged slice yet, loads
/// unchanged.
#[test]
fn an_atlas_with_a_damaged_slice_is_admitted_and_the_shipped_bundle_has_none() -> TestResult {
    let (app, catalog) = shipped_media()?;
    let registry = app.world().resource::<FlipbookRegistry>();
    for archetype in catalog.archetypes().filter(|arch| ships_media(&arch.slug)) {
        presentable(&app, archetype.unit_type_id)?;
        let meta = registry
            .get_meta(archetype.unit_type_id)
            .ok_or_else(|| format!("{} has no registered manifest", archetype.slug))?;
        assert!(
            meta.damaged.is_empty(),
            "{} ships a damaged slice",
            archetype.slug
        );
    }

    let archetype = catalog
        .archetypes()
        .find(|arch| ships_media(&arch.slug))
        .ok_or("an identity with shipped media")?;
    let (_directory, app) = media_edited(&catalog, &archetype.slug, |meta| {
        let idle = meta.actions[&AnimState::Idle];
        meta.damaged.insert(AnimState::Idle, idle);
    })?;
    presentable(&app, archetype.unit_type_id)?;
    let registry = app.world().resource::<FlipbookRegistry>();
    let meta = registry
        .get_meta(archetype.unit_type_id)
        .ok_or("the edited identity has no registered manifest")?;
    assert_eq!(
        meta.damaged.get(&AnimState::Idle),
        meta.actions.get(&AnimState::Idle),
        "the damaged Idle slice is registered"
    );
    Ok(())
}

/// Damaged media WP3 (plan `2026-12-16-damaged-media-state.md` O-2): a mode atlas holding a
/// damaged slice refuses its identity with a typed error at admission; no mode atlas shows a
/// damaged clip. Every mode atlas holds its morphs, and the manifest's validation refuses a
/// damaged slice beside them.
#[test]
fn a_mode_atlas_with_a_damaged_slice_refuses_its_identity() -> TestResult {
    let catalog = bundle()?.catalogs.units;
    let (slug, unit_type, _, name) = shipped_mode_atlases(&catalog)
        .into_iter()
        .next()
        .ok_or("a shipped mode atlas")?;
    let (_directory, app) = mode_media_with(&catalog, &slug, &name, |meta| {
        let idle = meta.actions[&AnimState::Idle];
        meta.damaged.insert(AnimState::Idle, idle);
    })?;
    let Err(error) = presentable(&app, unit_type) else {
        return Err("a mode atlas with a damaged slice was admitted".into());
    };
    assert!(
        matches!(error, ClientMediaError::Unavailable { ref source, .. }
            if matches!(source.as_ref(), MediaLoadError::Metadata { source, .. }
                if source.to_string().contains("damaged"))),
        "{error}"
    );
    Ok(())
}
