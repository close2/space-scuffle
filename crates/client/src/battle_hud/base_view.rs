//! The key that leads the view back to the own bases, one after the other.
//!
//! # Responsibility
//! Owns [`show_next_base`], which acts on [`BASE_KEY`], and [`BaseView`], which points the camera
//! at an own hall and its resource field. The idle worker key shows a worker at its base through
//! the same.
//!
//! # How it fits
//! What a base has to show and where the camera must look for it is
//! [`OpeningSights`]' alone, so a base looks as it did when the match opened.
//!
//! # Invariants
//! - A hall is a finished structure that takes cargo, by its catalog capability.
//! - Only what the viewer knows is framed: a node they saw run dry is no part of a field, by the
//!   same memory that draws the nodes ([`BattleFog::node_present`]).
//! - Everything here runs on a press only, and neither selects nor zooms.

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use sim_core::entity::Entity as Unit;
use sim_core::SimWorld;
use sim_types::{EntityId, PlayerId, ResourceNodeId};

use super::model::HudModel;
use crate::battle_input::controls_open;
use crate::battle_pipeline::fog::BattleFog;
use crate::battle_pipeline::session::BattleSession;
use crate::camera::RtsCamera;
use crate::camera_drag::CameraDragState;
use crate::input_bindings::BASE_KEY;
use crate::input_policy::InputOwnership;
use crate::lab_ui::LabState;
use crate::opening_view::{is_in_view, OpeningSights};
use crate::runtime_battle::{ground_at, BattleDefinition};
use crate::world_pointer::WorldPointer;

/// The hall that [`BASE_KEY`] showed last, and the target the camera got for it. The key goes on
/// from there while the camera still has that target: the view may hold two halls, or, zoomed in,
/// none.
type LastShown = Option<(EntityId, Vec2)>;

/// The camera, and what it takes to point it at a base.
#[derive(SystemParam)]
pub struct BaseView<'w, 's> {
    /// The battle on the screen.
    pub session: Res<'w, BattleSession>,
    fog: Res<'w, BattleFog>,
    definition: Option<Res<'w, BattleDefinition>>,
    cameras: Query<'w, 's, (&'static mut RtsCamera, &'static Camera)>,
    drag: ResMut<'w, CameraDragState>,
}

impl BaseView<'_, '_> {
    /// Points the camera at `target`, in world units.
    pub(super) fn centre(&mut self, target: Vec2) {
        for (mut camera, _) in &mut self.cameras {
            camera.target = target;
        }
        self.drag.interrupt();
    }

    /// Shows `viewer`'s worker `id` together with the own hall at whose field it stands. Returns
    /// `false` and leaves the camera alone when it stands at none or not all of it fits.
    pub(super) fn show_at_base(&mut self, viewer: PlayerId, id: EntityId) -> bool {
        let (Some(world), Some(definition)) = (self.session.world(), &self.definition) else {
            return false;
        };
        let Some(worker) = world.entities.get(&id) else {
            return false;
        };
        let away = |hall: &Unit| hall.position.distance(worker.position);
        let Some(hall) = halls(world, viewer).min_by_key(|hall| (away(hall), hall.id)) else {
            return false;
        };
        let stands = |node| is_present(&self.fog, node);
        let field = OpeningSights::of_field(&world.map, &definition.visuals, hall.position, stands);
        let Some((mut sights, _)) = field.filter(|(_, reach)| away(hall) <= *reach) else {
            return false;
        };
        add_unit(&mut sights, world, hall);
        add_unit(&mut sights, world, worker);
        let place = (&world.map, ground(world, hall).xz());
        let mut shown = false;
        for (mut camera, lens) in &mut self.cameras {
            shown |= camera.show(&sights, lens, place, false);
        }
        if shown {
            self.drag.interrupt();
        }
        shown
    }

    /// Shows the hall of `viewer` whose turn it is after `last`, with its field, or with what of
    /// both the view is large enough for.
    fn show_next(&mut self, viewer: PlayerId, last: &mut LastShown) {
        let (Some(world), Some(definition)) = (self.session.world(), &self.definition) else {
            return;
        };
        let Ok((mut camera, lens)) = self.cameras.get_single_mut() else {
            return;
        };
        let mut halls: Vec<&Unit> = halls(world, viewer).collect();
        halls.sort_unstable_by_key(|hall| hall.id);
        let nearest = |in_view: bool| {
            let places = halls.iter().map(|hall| (hall.id, ground(world, hall)));
            places
                .filter(|(_, place)| !in_view || is_in_view(&camera, lens, *place))
                .map(|(id, place)| (id, place.xz().distance_squared(camera.target)))
                .min_by(|(_, a), (_, b)| a.total_cmp(b))
                .map(|(id, _)| id)
        };
        let shown = last.filter(|(_, target)| *target == camera.target);
        let next = if let Some(shown) = shown.map(|(id, _)| id).or_else(|| nearest(true)) {
            let after = halls.partition_point(|hall| hall.id <= shown);
            halls.get(after).or(halls.first())
        } else {
            let id = nearest(false);
            halls.iter().find(|hall| Some(hall.id) == id)
        };
        let Some(hall) = next else {
            return;
        };
        let stands = |node| is_present(&self.fog, node);
        let field = OpeningSights::of_field(&world.map, &definition.visuals, hall.position, stands);
        let mut sights = field.map_or_else(OpeningSights::default, |(sights, _)| sights);
        add_unit(&mut sights, world, hall);
        let place = (&world.map, ground(world, hall).xz());
        camera.show(&sights, lens, place, true);
        *last = Some((hall.id, camera.target));
        self.drag.interrupt();
    }
}

/// The finished halls of `viewer` in `world`.
fn halls(world: &SimWorld, viewer: PlayerId) -> impl Iterator<Item = &Unit> {
    world.entities.values().filter(move |unit| {
        let archetype = world.catalog.get(unit.unit_type_id);
        unit.owner == viewer
            && unit.is_completed
            && unit.is_alive()
            && archetype.is_ok_and(|archetype| archetype.capabilities.is_resource_dropoff)
    })
}

/// Whether the viewer of `fog` still believes that `node` holds anything.
fn is_present(fog: &BattleFog, node: ResourceNodeId) -> bool {
    let index = usize::try_from(node.0).ok();
    index.and_then(|index| fog.node_present().get(index)) == Some(&true)
}

/// The ground under `unit`, in Bevy world space.
fn ground(world: &SimWorld, unit: &Unit) -> Vec3 {
    ground_at(&world.map, unit.position)
}

fn add_unit(sights: &mut OpeningSights, world: &SimWorld, unit: &Unit) {
    let archetype = world.catalog.get(unit.unit_type_id);
    let radius = archetype.map_or(0.0, |archetype| archetype.drawn_radius().to_f32());
    sights.add(ground(world, unit), radius);
}

/// Shows the next own base on a press of [`BASE_KEY`]: the hall after the one in view, by ID and
/// round again, or the nearest one if none is in view.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes each system parameter by value"
)]
pub fn show_next_base(
    pointer: Res<'_, WorldPointer>,
    ownership: Res<'_, InputOwnership>,
    lab: Res<'_, LabState>,
    model: Res<'_, HudModel>,
    mut view: BaseView<'_, '_>,
    mut last: Local<'_, LastShown>,
) {
    let pressed = pointer
        .key()
        .is_some_and(|(key, held)| key == BASE_KEY && !held.control() && !held.alt());
    if !pressed || !ownership.keyboard || !controls_open(&lab, &view.session) {
        return;
    }
    if let Some(viewer) = model.viewer {
        view.show_next(viewer, &mut last);
    }
}
