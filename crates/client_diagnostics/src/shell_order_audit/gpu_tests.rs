//! Actual-renderer startup regression for queued but unpublished pipeline IDs.
//!
//! This tests cache lifecycle safety, not shader correctness or visual acceptance.
//! Native captures separately compile the actual scene pipelines and inspect images.
//!
//! Both tests build a real render device, so each runs as a GPU child of this test binary
//! through the client's GPU test harness, on the selected driver and under the shared GPU lock
//! (`docs/plans/2026-11-03-gpu-test-harness.md`, section 11). The `#[test]` entries only launch
//! their `#[ignore]`d child. Neither child has a winit backend, so neither creates a surface,
//! and both run with no display (`gpu_run::run_offscreen_test_child`).

use bevy::prelude::*;
use bevy::render::{
    render_resource::{PipelineCache, RenderPipelineDescriptor, VertexState},
    RenderApp,
};

#[allow(
    dead_code,
    reason = "the client's test harness, shared by several test binaries that each use a subset"
)]
#[path = "../../../client/tests/support/gpu_run.rs"]
mod gpu_run;

/// Runs the ignored child `name` of this module as a GPU child.
fn run_child(name: &str) {
    if gpu_run::gpu_tests_opted_out() {
        return;
    }
    let module = module_path!()
        .split_once("::")
        .map_or(module_path!(), |(_, inside)| inside);
    gpu_run::run_offscreen_test_child(&format!("{module}::{name}"), name);
}

#[test]
fn actual_renderer_new_queue_id_is_pending_without_indexing_unpublished_storage() {
    run_child("actual_renderer_new_queue_id_child");
}

#[test]
fn actual_loaded_scene_validates_temporary_and_synchronized_proxy_lifecycles() {
    run_child("actual_loaded_scene_child");
}

/// The child of [`actual_renderer_new_queue_id_is_pending_without_indexing_unpublished_storage`].
#[test]
#[ignore = "launched through gpu_run by the test above"]
fn actual_renderer_new_queue_id_child() -> Result<(), Box<dyn std::error::Error>> {
    let root = client::ResolvedAssetsRoot::from_directory(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets"),
    )?;
    let mut app = App::new();
    app.add_plugins(
        client::presentation::GamePresentationPlugins
            .set(AssetPlugin {
                file_path: root.bevy_file_path()?.into(),
                ..default()
            })
            .set(WindowPlugin {
                primary_window: None,
                ..default()
            })
            .disable::<bevy::winit::WinitPlugin>(),
    );
    app.finish();
    let shader = app
        .world()
        .resource::<AssetServer>()
        .load("shaders/bubble_dome.wgsl");
    let result: Result<(), Box<dyn std::error::Error>> = (|| {
        let render = app
            .get_sub_app_mut(RenderApp)
            .ok_or("real render app absent")?;
        let cache = render.world().resource::<PipelineCache>();
        let id = cache.queue_render_pipeline(RenderPipelineDescriptor {
            label: Some("queued-id lifecycle only; no draw submitted".into()),
            layout: vec![],
            push_constant_ranges: vec![],
            vertex: VertexState {
                shader,
                entry_point: "vertex".into(),
                shader_defs: vec![],
                buffers: vec![],
            },
            primitive: default(),
            depth_stencil: None,
            multisample: default(),
            fragment: None,
            zero_initialize_workgroup_memory: true,
        });
        if super::phase::published(cache, id).is_some() {
            return Err("new queued pipeline was unexpectedly published".into());
        }
        Ok(())
    })();
    // No frame processes this deliberately unsubmitted descriptor. Normal renderer
    // shutdown still joins any real startup work; no device or app is leaked.
    app.cleanup();
    let shutdown = client::render_compatibility::finish_rendering(&mut app);
    result?;
    shutdown?;
    Ok(())
}

/// Real client startup and scene extraction; every exit joins renderer workers. The child of
/// [`actual_loaded_scene_validates_temporary_and_synchronized_proxy_lifecycles`].
#[test]
#[ignore = "launched through gpu_run by actual_loaded_scene_validates_temporary_and_synchronized_proxy_lifecycles"]
fn actual_loaded_scene_child() -> Result<(), Box<dyn std::error::Error>> {
    let root = client::ResolvedAssetsRoot::from_directory(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets"),
    )?;
    let definition = client::runtime_battle::BattleDefinition::load(
        root.as_path(),
        client::runtime_battle::DEFAULT_BATTLE_SCENARIO.as_ref(),
    )?;
    let mut app = App::new();
    app.insert_resource(client::CatalogResource(definition.catalogs.units.clone()))
        .insert_resource(definition.palette.clone())
        .insert_resource(definition)
        .insert_resource(root.clone())
        .add_plugins(
            client::presentation::GamePresentationPlugins
                .set(AssetPlugin {
                    file_path: root.bevy_file_path()?.into(),
                    ..default()
                })
                .set(WindowPlugin {
                    primary_window: Some(Window {
                        visible: false,
                        ..default()
                    }),
                    ..default()
                })
                .disable::<bevy::winit::WinitPlugin>()
                .disable::<bevy::render::pipelined_rendering::PipelinedRenderingPlugin>(),
        )
        .add_plugins(bevy_egui::EguiPlugin)
        .add_plugins(client::ClientAppPlugin {
            mode: client::ClientMode::VisualLab,
            max_frames: None,
            screenshot_out: None,
        })
        .insert_resource(bevy::time::TimeUpdateStrategy::ManualDuration(
            std::time::Duration::ZERO,
        ));
    let config = super::AuditConfig {
        max_views: 4,
        max_items: 4096,
        max_epochs: 16,
        max_bytes: 64 * 1024 * 1024,
        max_source_bytes: 64 * 1024 * 1024,
        fixture: Some(super::FixtureSpec {
            participants: [1000, 1100],
            positions: [[15.75, 1.5, 10.0], [16.25, 1.5, 10.0]],
            order: super::FixtureOrder::Forward,
        }),
    };
    super::install(&mut app, config)?;
    app.finish();
    app.cleanup();
    let result = verify_loaded_proxy_frames(&mut app);
    let shutdown = client::render_compatibility::finish_rendering(&mut app);
    result?;
    shutdown?;
    Ok(())
}

#[expect(
    clippy::too_many_lines,
    reason = "a single ordered sequence that shares its local state"
)]
fn verify_loaded_proxy_frames(app: &mut App) -> Result<(), Box<dyn std::error::Error>> {
    use super::model::{AssociationKind, DrawAdapter};
    use bevy::render::{
        camera::RenderTarget,
        render_asset::RenderAssetUsages,
        render_resource::{Extent3d, TextureDimension, TextureFormat, TextureUsages},
        sync_world::{RenderEntity, SyncToRenderWorld},
    };
    {
        let mut lab = app.world_mut().resource_mut::<client::LabState>();
        lab.current_tab = client::LabTab::SwarmStressTest;
        lab.swarm_active = true;
    }
    app.update();
    let mut image = Image::new_fill(
        Extent3d {
            width: 1280,
            height: 720,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        &[0, 0, 0, 255],
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::default(),
    );
    image.texture_descriptor.usage |= TextureUsages::RENDER_ATTACHMENT;
    let target = app.world_mut().resource_mut::<Assets<Image>>().add(image);
    for (mut camera, mut pose) in app
        .world_mut()
        .query::<(&mut Camera, &mut client::RtsCamera)>()
        .iter_mut(app.world_mut())
    {
        camera.target = RenderTarget::Image(target.clone());
        pose.target = Vec2::new(16.0, 10.0);
        pose.distance = 10.0;
    }
    let synchronized = app
        .world_mut()
        .query::<(Entity, &client::BubbleInstance)>()
        .iter(app.world())
        .find(|(_, instance)| instance.0.entity_id.0 == 1100)
        .map(|(entity, _)| entity)
        .ok_or("actual Swarm actor absent")?;
    app.world_mut()
        .entity_mut(synchronized)
        .insert(SyncToRenderWorld);
    let bridge = app.world().resource::<super::AuditBridge>().clone();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    let mut first: Option<super::model::EpochEvidence> = None;
    while std::time::Instant::now() < deadline {
        app.update();
        bridge.failure()?;
        if app.should_exit().is_some() {
            return Err("actual client emitted AppExit".into());
        }
        let frame = bridge.lock()?.collector.latest_for_test().cloned();
        let Some(frame) = frame.filter(|frame| frame.ready) else {
            continue;
        };
        let entries: Vec<_> = frame
            .views
            .iter()
            .flat_map(|view| &view.sorted)
            .filter(|item| item.logical.is_some())
            .collect();
        if entries.len() != 2 {
            return Err("actual fixture did not queue both shells".into());
        }
        // Every other transparent draw must have a typed adapter too: an unadmitted one (as the
        // glass shadow decal was before A4.4) keeps its raw proxy ID in the comparison below,
        // and a temporary proxy's ID changes every frame.
        let drawn: Vec<_> = frame.views.iter().flat_map(|view| &view.sorted).collect();
        if let Some(unadmitted) = drawn.iter().find(|item| {
            !matches!(
                item.association.kind,
                AssociationKind::Temporary(_) | AssociationKind::Synchronized(_)
            )
        }) {
            return Err(format!(
                "actual transparent draw {} lacks a typed adapter: {:?}",
                unadmitted.main_entity, unadmitted.association.kind
            )
            .into());
        }
        if drawn
            .iter()
            .filter(|item| {
                matches!(
                    item.association.kind,
                    AssociationKind::Temporary(DrawAdapter::GlassShadow)
                )
            })
            .count()
            != 2
        {
            return Err("actual fixture did not queue one glass shadow decal per shell".into());
        }
        let temporary = entries
            .iter()
            .find(|item| item.logical.as_ref().is_some_and(|id| id.entity == 1000))
            .ok_or("temporary source missing")?;
        let persistent = entries
            .iter()
            .find(|item| item.logical.as_ref().is_some_and(|id| id.entity == 1100))
            .ok_or("synchronized source missing")?;
        if !matches!(temporary.association.kind, AssociationKind::Temporary(_))
            || !matches!(
                persistent.association.kind,
                AssociationKind::Synchronized(_)
            )
        {
            return Err(format!(
                "actual association mismatch: {:?} / {:?}",
                temporary.association, persistent.association
            )
            .into());
        }
        let mapping = app
            .world()
            .get::<RenderEntity>(synchronized)
            .ok_or("actual persistent main mapping absent")?;
        if mapping.id().to_bits() != persistent.render_entity {
            return Err("persistent mapping differs".into());
        }
        let render = app.get_sub_app(RenderApp).ok_or("render app")?;
        if render
            .world()
            .get_entity(Entity::from_bits(temporary.render_entity))
            .is_ok()
        {
            return Err("temporary proxy survived actual PostCleanup".into());
        }
        if render
            .world()
            .get_entity(Entity::from_bits(persistent.render_entity))
            .is_err()
        {
            return Err("persistent proxy unexpectedly removed".into());
        }
        if let Some(previous) = &first {
            if !previous.same_sources_and_order(&frame) {
                return Err(
                    "complete actual source/view/sorted payload changed between ready frames"
                        .into(),
                );
            }
            let old = previous
                .views
                .iter()
                .flat_map(|view| &view.sorted)
                .find(|item| item.main_entity == temporary.main_entity)
                .ok_or("previous source")?;
            if old.render_entity == temporary.render_entity {
                return Err("temporary full-generation identity did not advance".into());
            }
            if !old.same_draw(temporary) {
                return Err("actual temporary semantic payload changed".into());
            }
            let old_persistent = previous
                .views
                .iter()
                .flat_map(|view| &view.sorted)
                .find(|item| item.main_entity == persistent.main_entity)
                .ok_or("previous persistent")?;
            if !old_persistent.same_draw(persistent) {
                return Err("actual synchronized payload changed".into());
            }
            return Ok(());
        }
        first = Some(frame);
    }
    Err("actual loaded draw readiness exceeded 60-second deadline".into())
}
