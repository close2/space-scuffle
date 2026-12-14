//! A fixed draw order for transparent items at the same sort distance (B-373).
//!
//! # Responsibility
//! Bevy 0.15 draws a view's `Transparent3d` items back to front by a stable radix sort on
//! `distance` alone, so items whose distances are equal are drawn in the order they were
//! queued. That order is not fixed: `check_visibility` gathers each view's visible entities in a
//! parallel query into per-thread queues and drains them in whatever order the threads ran, and
//! the material queue walks that list. Two blended items at the same distance could therefore swap
//! from one frame to the next. Ties are common, not rare: every glass shadow decal carries
//! [`GLASS_SHADOW_SORT_BIAS`](crate::glass_shadow::GLASS_SHADOW_SORT_BIAS), and at that magnitude
//! an `f32` resolves only 1/32 world unit, so decals of neighbouring bubbles share one distance.
//! Premultiplied blending is not commutative, so the swap changed the pixels where two decals
//! overlap, and the shell order audit saw the sorted phase differ between two ready frames.
//!
//! [`order_transparent_ties`] puts every view's queued items in one canonical order before the
//! engine's sort; the stable sort then keeps that order among items of one distance.
//!
//! # How it fits
//! - It runs in [`RenderSet::PhaseSort`], in [`TransparentTieOrder`], after every
//!   [`RenderSet::Queue`] system and before `sort_phase_system::<Transparent3d>`.
//! - Systems that add items in `PhaseSort` and order their own ties by queue order (the effect
//!   cards of `effects::render`) run after [`TransparentTieOrder`], so their order is kept.
//! - An observer of the queue the engine sorts (such as a shell-order audit in a diagnostics
//!   layer above the client, which the client never names) runs after [`TransparentTieOrder`] too.
//!
//! # Invariants
//! - The canonical key is the item's main-world entity, then its render-world entity, then its
//!   pipeline. A main entity is the same on every frame it lives, even when its render proxy is
//!   temporary and new each frame, so the order of tied items is the same on every frame.
//! - Only the order of items of equal distance can differ from Bevy's own: the engine's sort
//!   still decides every other pair.

use bevy::core_pipeline::core_3d::Transparent3d;
use bevy::prelude::*;
use bevy::render::render_phase::{sort_phase_system, ViewSortedRenderPhases};
use bevy::render::{Render, RenderApp, RenderSet};

/// The set holding [`order_transparent_ties`]: after every queue system, before the engine sorts
/// `Transparent3d`. A system that adds items in `PhaseSort` in an order of its own, or that observes
/// the queue the engine sorts, runs after it.
#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TransparentTieOrder;

/// Installs [`order_transparent_ties`] into the render app, when there is one.
pub struct TransparentOrderPlugin;

impl Plugin for TransparentOrderPlugin {
    fn build(&self, app: &mut App) {
        let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
            return;
        };
        render_app
            .configure_sets(
                Render,
                TransparentTieOrder
                    .in_set(RenderSet::PhaseSort)
                    .before(sort_phase_system::<Transparent3d>),
            )
            .add_systems(Render, order_transparent_ties.in_set(TransparentTieOrder));
    }
}

/// Puts the queued `Transparent3d` items of every view in canonical order
/// ([`canonical_key`]), so the engine's stable distance sort orders ties the same way each frame.
pub fn order_transparent_ties(mut phases: ResMut<'_, ViewSortedRenderPhases<Transparent3d>>) {
    for phase in phases.values_mut() {
        // PERFORMANCE RATIONALE:
        // Why: This runs on every view's transparent phase every frame; a stable sort allocates a
        // scratch buffer of half the items on each call.
        // What: An unstable in-place sort, on a key that tells apart any two items a queue system
        // adds (one item per main entity, render proxy and pipeline).
        // Trade-off: Two items with the same key would keep no fixed order; no queue system adds
        // two such items, and they would draw the same mesh with the same pipeline.
        phase.items.sort_unstable_by_key(canonical_key);
    }
}

/// The canonical order of one queued item: its main-world entity, its render-world entity, then
/// the index of its pipeline in the pipeline cache.
#[must_use]
pub fn canonical_key(item: &Transparent3d) -> (Entity, Entity, usize) {
    (item.entity.1.id(), item.entity.0, item.pipeline.id())
}

#[cfg(test)]
mod tests {
    use super::{canonical_key, order_transparent_ties};
    use bevy::core_pipeline::core_3d::Transparent3d;
    use bevy::ecs::system::RunSystemOnce;
    use bevy::prelude::*;
    use bevy::render::render_phase::{
        Draw, DrawError, DrawFunctionId, DrawFunctions, PhaseItem, PhaseItemExtraIndex,
        SortedPhaseItem, TrackedRenderPass, ViewSortedRenderPhases,
    };
    use bevy::render::render_resource::CachedRenderPipelineId;
    use bevy::render::sync_world::MainEntity;
    use std::error::Error;

    /// A draw function that draws nothing; the tests need only its id.
    struct NoDraw;

    impl Draw<Transparent3d> for NoDraw {
        fn draw<'w>(
            &mut self,
            _world: &'w World,
            _pass: &mut TrackedRenderPass<'w>,
            _view: Entity,
            _item: &Transparent3d,
        ) -> Result<(), DrawError> {
            Ok(())
        }
    }

    fn draw_function() -> DrawFunctionId {
        let functions = DrawFunctions::<Transparent3d>::default();
        let id = functions.write().add(NoDraw);
        id
    }

    fn item(main: u32, render: u32, distance: f32, draw: DrawFunctionId) -> Transparent3d {
        Transparent3d {
            distance,
            pipeline: CachedRenderPipelineId::INVALID,
            entity: (
                Entity::from_raw(render),
                MainEntity::from(Entity::from_raw(main)),
            ),
            draw_function: draw,
            batch_range: 0..1,
            extra_index: PhaseItemExtraIndex::NONE,
        }
    }

    /// Orders `items` as one frame does: the canonical order, then the engine's sort.
    fn frame_order(items: Vec<Transparent3d>) -> Result<Vec<(u32, u32)>, Box<dyn Error>> {
        let mut world = World::new();
        let view = world.spawn_empty().id();
        let mut phases = ViewSortedRenderPhases::<Transparent3d>::default();
        phases.insert_or_clear(view);
        if let Some(phase) = phases.get_mut(&view) {
            phase.items = items;
        }
        world.insert_resource(phases);
        world.run_system_once(order_transparent_ties)?;
        let mut phases = world.resource_mut::<ViewSortedRenderPhases<Transparent3d>>();
        let phase = phases.get_mut(&view).ok_or("phase absent")?;
        Transparent3d::sort(&mut phase.items);
        Ok(phase
            .items
            .iter()
            .map(|item| (item.main_entity().index(), item.entity().index()))
            .collect())
    }

    #[test]
    fn tied_items_draw_in_one_order_whatever_order_they_were_queued_in(
    ) -> Result<(), Box<dyn Error>> {
        let draw = draw_function();
        // Two decals at one biased distance, as two neighbouring glass shadows are.
        let tie = -5.0e5_f32;
        let forward = vec![item(7, 70, tie, draw), item(9, 90, tie, draw)];
        let reversed = vec![item(9, 90, tie, draw), item(7, 70, tie, draw)];
        assert_eq!(frame_order(forward)?, vec![(7, 70), (9, 90)]);
        assert_eq!(frame_order(reversed)?, vec![(7, 70), (9, 90)]);
        Ok(())
    }

    #[test]
    fn a_new_temporary_proxy_keeps_its_main_entitys_place_among_ties() -> Result<(), Box<dyn Error>>
    {
        let draw = draw_function();
        // Frame one: proxies 70 and 90; frame two: temporary proxies spawned anew in the other
        // order, so the later main entity has the lower render entity.
        let first = vec![item(9, 90, 1.0, draw), item(7, 70, 1.0, draw)];
        let second = vec![item(7, 95, 1.0, draw), item(9, 91, 1.0, draw)];
        let mains = |order: Vec<(u32, u32)>| order.into_iter().map(|(main, _)| main).collect();
        let first: Vec<u32> = mains(frame_order(first)?);
        let second: Vec<u32> = mains(frame_order(second)?);
        assert_eq!(first, vec![7, 9]);
        assert_eq!(first, second);
        Ok(())
    }

    #[test]
    fn distances_still_decide_every_pair_that_is_not_tied() -> Result<(), Box<dyn Error>> {
        let draw = draw_function();
        // Back to front: the most negative distance draws first, whatever the entity order.
        let items = vec![
            item(1, 10, 3.0, draw),
            item(2, 20, -1.0, draw),
            item(3, 30, 2.0, draw),
        ];
        assert_eq!(frame_order(items)?, vec![(2, 20), (3, 30), (1, 10)]);
        Ok(())
    }

    #[test]
    fn the_key_reads_main_entity_then_render_entity_then_pipeline() {
        let draw = draw_function();
        let low_main = item(1, 99, 0.0, draw);
        let high_main = item(2, 1, 0.0, draw);
        assert!(canonical_key(&low_main) < canonical_key(&high_main));
        let low_render = item(5, 3, 0.0, draw);
        let high_render = item(5, 4, 0.0, draw);
        assert!(canonical_key(&low_render) < canonical_key(&high_render));
    }

    #[test]
    fn the_plugin_orders_ties_inside_the_render_schedule() -> Result<(), Box<dyn Error>> {
        let draw = draw_function();
        let mut app = App::new();
        app.insert_sub_app(bevy::render::RenderApp, SubApp::new());
        app.add_plugins(super::TransparentOrderPlugin);
        let render = app
            .get_sub_app_mut(bevy::render::RenderApp)
            .ok_or("render sub-app absent")?;
        let view = render.world_mut().spawn_empty().id();
        let mut phases = ViewSortedRenderPhases::<Transparent3d>::default();
        phases.insert_or_clear(view);
        if let Some(phase) = phases.get_mut(&view) {
            phase.items = vec![item(9, 90, 0.0, draw), item(7, 70, 0.0, draw)];
        }
        render.world_mut().insert_resource(phases);
        render.world_mut().run_schedule(bevy::render::Render);
        let phases = render
            .world()
            .resource::<ViewSortedRenderPhases<Transparent3d>>();
        let order: Vec<u32> = phases
            .get(&view)
            .ok_or("phase absent")?
            .items
            .iter()
            .map(|item| item.main_entity().index())
            .collect();
        assert_eq!(order, vec![7, 9]);
        Ok(())
    }
}
