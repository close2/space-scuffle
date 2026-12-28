//! The state machine of orders that need a place on the map before they can be issued.
//!
//! # Responsibility
//! Owns [`CommandMode`], what a left click means while one is armed, and the arithmetic that turns
//! a click into a building site. It issues nothing itself:
//! [`collect_pointer_intent`](super::collect_pointer_intent) reads the gesture and submits the
//! order [`CommandMode::order_at`] names.
//!
//! # How it fits
//! The command card enters a mode. This module's input side has no key of its own, so a mode is
//! left only by finishing it, by the right button or [`CANCEL_KEY`](crate::input_bindings::CANCEL_KEY),
//! or when [`CommandMode::reconcile`] finds nothing left to carry it out.
//!
//! The two cast modes (plan `2026-11-10-spellcaster-mechanics` D-10) aim a targeted effect-tree
//! ability. Their click is not an order for the whole selection, because each archetype may hold
//! the ability at its own index, so [`collect_pointer_intent`](super::collect_pointer_intent)
//! sends it through
//! [`BattleCommandQueue::submit_cast`](crate::battle_pipeline::commands::BattleCommandQueue::submit_cast)
//! rather than [`CommandMode::order_at`]. [`CommandMode::targeting_radius`] gives the radius the
//! targeting ring shows ([`aim_rings`](crate::battle_hud::zone_rings::aim_rings)).
//!
//! The warp-in mode (plan `2026-12-02-morphs-larva-warpin-power` WP8) aims a gate's warp-in at a
//! ground point; the HUD rings the viewer's power fields meanwhile
//! ([`power_rings`](crate::battle_hud::power_rings)), and the minimap does not carry it out
//! ([`CommandMode::allows_minimap`]).
//!
//! # Invariants
//! - `Normal` is the only mode that lets a left click select.
//! - A mode that Shift kept for another order ends with Shift ([`ShiftKept`]).
//! - A mode survives only while the match accepts orders and a selected unit can carry it out.
//! - A site is judged by [`SimWorld::preview_site`], so what a click reveals is what the player
//!   already knows. Only public facts, terrain and the position of nodes, steer the click.
//! - Nothing here allocates, so reconciling on every frame costs no heap.

use bevy::math::Vec3;
use bevy::prelude::{ButtonInput, EventReader, KeyCode, Res, ResMut, Resource};
use bevy::window::WindowEvent;
use sim_core::{SimWorld, UnitArchetype};
use sim_types::{
    AbilityEffectSpec, EntityId, PlayerId, RallyTarget, ResourceKind, ShapeKind, SimScalar,
    SimVec2, SiteRefusal, UnitOrder, UnitTypeId,
};

use super::context_order::sim_point;
use super::order_marker::OrderMarkerKind;
use crate::battle_pipeline::commands::{
    any_attacker, any_caster, any_recipient, any_zoner, CastKey, SubmissionError, ZoneKey,
};
use crate::input_bindings::{any_pressed, SHIFT_MODIFIERS};

/// How far from a click an extractor looks for a gas node to cover, in cells on either axis.
pub const EXTRACTOR_SNAP_CELLS: u32 = 3;

/// The mode that stays armed only because Shift was held when its last order was accepted, so that
/// several can be queued; letting go of Shift ends it. `None` when the armed mode, if any, waits
/// for its first order.
#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ShiftKept(pub(super) Option<CommandMode>);

impl ShiftKept {
    /// Ends `mode` if it is the one kept and Shift is no longer `held`.
    pub(super) fn release(&mut self, held: bool, mode: &mut CommandMode) {
        if *mode == CommandMode::Normal {
            self.0 = None;
        } else if !held && self.0.take() == Some(*mode) {
            *mode = CommandMode::Normal;
        }
    }
}

/// Disarms the mode that only Shift kept, before the interface reads a frame in which Shift is no
/// longer held. When a button was pressed in the frame before Shift went up, the press still meets
/// the mode, and [`collect_pointer_intent`](super::collect_pointer_intent) disarms it in its turn.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
pub fn release_shift_kept_mode(
    mut events: EventReader<'_, '_, WindowEvent>,
    keyboard: Res<'_, ButtonInput<KeyCode>>,
    mut kept: ResMut<'_, ShiftKept>,
    mut mode: ResMut<'_, CommandMode>,
) {
    // Read on every frame, so that no press of an earlier frame is left to count.
    let first = events.read().find_map(|event| match event {
        WindowEvent::MouseButtonInput(input) if input.state.is_pressed() => Some(true),
        WindowEvent::KeyboardInput(input) if SHIFT_MODIFIERS.contains(&input.key_code) => {
            (!input.state.is_pressed()).then_some(false)
        }
        _ => None,
    });
    events.clear();
    if kept.0.is_some() && first != Some(true) {
        kept.release(any_pressed(&keyboard, &SHIFT_MODIFIERS), &mut mode);
    }
}

/// What the next left click on the world means.
#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CommandMode {
    /// A left click selects.
    #[default]
    Normal,
    /// The A mode, armed by the card's Attack or Scan Move entry: the next left click on a unit
    /// under the pointer, one's own included, attacks it with the members that can attack it
    /// (`UnitOrder::AttackTarget`) and attack-moves the others to the ground under it, and a
    /// click anywhere else is an attack-move to the ground point, which only mobile members with
    /// an A command take (plans `2026-11-23-stance-checked-orders` D-6, D-7 and
    /// `2026-11-24-attack-orders` D-4, D-5).
    AttackMove,
    /// The next left click places this structure.
    Place(UnitTypeId),
    /// The next left click on the ground casts this point ability there.
    CastAtPoint(CastKey),
    /// The next left click on a unit the viewer sees casts this unit ability on it.
    CastOnUnit(CastKey),
    /// The next left click sets the selected structures' rally of this slot on what is under
    /// the pointer: the ground, a node, or a unit (plan `2026-11-25-rallies` D-8). Shift appends
    /// a waypoint and keeps the mode, as Shift keeps a targeting mode in 5.0.14.
    Rally {
        /// The rally slot, in the structures' `InfoArray` order.
        slot: u8,
    },
    /// The next left click on the ground warps this unit in there, at one of the selected gates
    /// with a warp ability (plan `2026-12-02-morphs-larva-warpin-power` D-13, WP8). The viewer's
    /// power fields on the gates' network show as rings meanwhile. Shift keeps the mode for the
    /// next unit, as Shift keeps a targeting mode in 5.0.14. The minimap takes no warp-in
    /// (5.0.14 `CAbilWarpTrain` buttons `AllowMinimap 0`, `core` AbilData:1231-1245).
    WarpIn(UnitTypeId),
    /// Unload All At, armed by the card's Unload entry (5.0.14's only unload button on the
    /// Medivac and Warp Prism cards is the targeted `UnloadAt`; plan
    /// `2026-12-07-transport-unload-cadence` D-8): the next left click on one of the selected
    /// carriers unloads in place (`UnitOrder::UnloadAll`), and a click anywhere else, a unit
    /// giving the ground under it, unloads at that point (`UnitOrder::UnloadAt`). Shift queues the
    /// order and keeps the mode; the minimap takes the ground point.
    UnloadAt,
    /// Load, armed by a carrier's card entry (5.0.14's Bunker `Load`, the transport's
    /// load on a unit target; plan `2026-12-09-bunker-garrison` D-7, D-12): the next left click
    /// on a unit orders the selected carriers to take it aboard (`UnitOrder::LoadUnit`), and the
    /// unit walks in. Whether it may board and fits is the simulation's typed answer. A click on
    /// the ground aims at nothing. Shift keeps the mode for the next unit.
    LoadUnit,
    /// The targeted merge, armed by the card's Merge entry when one selected unit may merge
    /// (plan `2026-12-15-hellbat-archon-battlecruiser` D-5, §10; 5.0.14's Archon Warp
    /// `WithTarget`): the next left click on a unit orders the selection to merge with it
    /// (`UnitOrder::Merge` with that partner); both walk together. Whether the pair may merge is
    /// the simulation's typed answer. A click on the ground aims at nothing.
    MergeWith,
    /// The next left click on the ground enters the selected units that hold this zoned mode
    /// into it there (5.0.14's Defender Mode, `LiberatorAGTarget`; plan
    /// `2026-12-08-liberator-defender-viking-landing` C-2): each walks until the point is in
    /// reach and holds the circle around it. A ring of the zone's radius follows the cursor.
    /// Shift queues the switch and keeps the mode.
    ZoneAtPoint(ZoneKey),
}

impl CommandMode {
    /// Returns to `Normal` unless `owner` can still finish this mode.
    ///
    /// A missing `world` or `owner`, a closed match, and a selection with no capable member all
    /// end it. That covers a new session too, since replacing a session empties the selection.
    pub fn reconcile(
        &mut self,
        world: Option<&SimWorld>,
        owner: Option<PlayerId>,
        selection: &[EntityId],
    ) {
        if let Self::ZoneAtPoint(key) = *self {
            let viable = world.zip(owner).is_some_and(|(world, owner)| {
                orders_open(world) && any_zoner(world, owner, selection, key)
            });
            if !viable {
                *self = Self::Normal;
            }
            return;
        }
        let viable = match (self.cast_key(), self.eligibility_order()) {
            (Some(key), _) => world.zip(owner).is_some_and(|(world, owner)| {
                orders_open(world) && any_caster(world, owner, selection, key)
            }),
            // The Attack mode lives while a member could take either of its two orders: an
            // attack on a unit, which anchored units take, or an attack-move on the ground
            // (plan `2026-11-23-stance-checked-orders` D-6).
            (None, Some(order)) => world.zip(owner).is_some_and(|(world, owner)| {
                orders_open(world)
                    && (any_recipient(world, owner, selection, &order)
                        || (matches!(self, Self::AttackMove)
                            && any_attacker(world, owner, selection)))
            }),
            (None, None) => return,
        };
        if !viable {
            *self = Self::Normal;
        }
    }

    /// The cast this mode aims, if it is a cast mode.
    #[must_use]
    pub const fn cast_key(self) -> Option<CastKey> {
        match self {
            Self::CastAtPoint(key) | Self::CastOnUnit(key) => Some(key),
            Self::Normal
            | Self::AttackMove
            | Self::Place(_)
            | Self::Rally { .. }
            | Self::WarpIn(_)
            | Self::UnloadAt
            | Self::LoadUnit
            | Self::MergeWith
            | Self::ZoneAtPoint(_) => None,
        }
    }

    /// The zoned mode this mode enters, if it is the zone mode.
    #[must_use]
    pub const fn zone_key(self) -> Option<ZoneKey> {
        match self {
            Self::ZoneAtPoint(key) => Some(key),
            _ => None,
        }
    }

    /// Whether a left press on the minimap carries this mode out. A warp-in does not (5.0.14
    /// `CAbilWarpTrain` buttons `AllowMinimap 0`): the player must aim it in the world.
    #[must_use]
    pub const fn allows_minimap(self) -> bool {
        !matches!(self, Self::WarpIn(_))
    }

    /// The radius, in world units, of the area the armed cast affects around its target: the
    /// `targeting_radius` the loaded effect catalog computed for the ability's root (plan D-19).
    ///
    /// `None` for a mode that casts nothing, an ability outside the catalog, and a tree with no
    /// area. A cast at a point shows it as a ring under the cursor
    /// ([`aim_rings`](crate::battle_hud::zone_rings::aim_rings)).
    #[must_use]
    pub fn targeting_radius(self, world: &SimWorld) -> Option<SimScalar> {
        let (ability, _) = self.cast_key()?.ability(world)?;
        let AbilityEffectSpec::Effect(root) = &ability.effect else {
            return None;
        };
        let spells = world.catalog.spells();
        spells.facts(spells.effect_id(root)?)?.targeting_radius
    }

    /// An order of this mode's kind, for asking who could carry it out. Its place is irrelevant.
    const fn eligibility_order(self) -> Option<UnitOrder> {
        match self {
            Self::Normal | Self::CastAtPoint(_) | Self::CastOnUnit(_) | Self::ZoneAtPoint(_) => {
                None
            }
            Self::AttackMove => Some(UnitOrder::AttackMove {
                target: SimVec2::new(SimScalar::ZERO, SimScalar::ZERO),
            }),
            Self::Place(structure_type) => Some(UnitOrder::Build {
                structure_type,
                cell_x: 0,
                cell_y: 0,
            }),
            Self::Rally { slot } => Some(UnitOrder::SetRally {
                target: RallyTarget::Point(SimVec2::new(SimScalar::ZERO, SimScalar::ZERO)),
                slot: Some(slot),
            }),
            Self::WarpIn(product) => Some(UnitOrder::WarpIn {
                product,
                point: SimVec2::new(SimScalar::ZERO, SimScalar::ZERO),
            }),
            Self::UnloadAt => Some(UnitOrder::UnloadAt {
                target: SimVec2::new(SimScalar::ZERO, SimScalar::ZERO),
            }),
            Self::LoadUnit => Some(UnitOrder::LoadUnit {
                passenger: EntityId(u32::MAX),
            }),
            Self::MergeWith => Some(UnitOrder::Merge {
                partner: Some(EntityId(u32::MAX)),
            }),
        }
    }

    /// The order a left click at `ground`, a Bevy world point, means for `owner` in this mode.
    /// For the Attack and Rally modes it is the ground case; a click on a unit (or, for a rally,
    /// a node) is aimed by
    /// [`collect_pointer_intent`](super::collect_pointer_intent), which can pick units.
    ///
    /// Returns the order, how to mark it, and the Bevy world point the marker belongs at.
    ///
    /// # Errors
    /// [`SubmissionError::SiteRefused`] for a site that `owner` knows cannot take the structure,
    /// [`SubmissionError::InvalidStructure`] for a structure the catalog does not hold, and
    /// [`SubmissionError::UnsupportedOrder`] in `Normal`, which targets nothing, and in a cast
    /// mode, whose click [`BattleCommandQueue::submit_cast`] carries out.
    ///
    /// [`BattleCommandQueue::submit_cast`]: crate::battle_pipeline::commands::BattleCommandQueue::submit_cast
    pub fn order_at(
        self,
        world: &SimWorld,
        owner: PlayerId,
        ground: Vec3,
    ) -> Result<(UnitOrder, OrderMarkerKind, Vec3), SubmissionError> {
        match self {
            Self::Normal | Self::CastAtPoint(_) | Self::CastOnUnit(_) | Self::ZoneAtPoint(_) => {
                Err(SubmissionError::UnsupportedOrder)
            }
            // A Load and a merge aim at a unit, which `targeting_press` picks; the ground is
            // neither a passenger nor a partner.
            Self::LoadUnit | Self::MergeWith => Err(SubmissionError::NoDestination),
            Self::AttackMove => {
                let target = sim_point(ground);
                Ok((
                    UnitOrder::AttackMove { target },
                    OrderMarkerKind::Attack,
                    ground,
                ))
            }
            Self::Rally { slot } => Ok((
                UnitOrder::SetRally {
                    target: RallyTarget::Point(sim_point(ground)),
                    slot: Some(slot),
                },
                OrderMarkerKind::Rally,
                ground,
            )),
            // The click has already refused a point the player knows to be unpowered or unseen
            // ([`super::warp_in`]); the rest is the simulation's typed answer
            // (`WarpInAdmissionError`), which the feed reports.
            Self::WarpIn(product) => Ok((
                UnitOrder::WarpIn {
                    product,
                    point: sim_point(ground),
                },
                OrderMarkerKind::Move,
                ground,
            )),
            // The ground case of Unload All At; a click on a selected carrier is aimed by
            // `targeting_press`, which can pick units. Whether a carrier holds passengers is the
            // simulation's typed answer (`NothingToUnload`).
            Self::UnloadAt => Ok((
                UnitOrder::UnloadAt {
                    target: sim_point(ground),
                },
                OrderMarkerKind::Move,
                ground,
            )),
            Self::Place(structure_type) => {
                let structure = world
                    .catalog
                    .get(structure_type)
                    .map_err(|_| SubmissionError::InvalidStructure(structure_type))?;
                let (cell_x, cell_y) = placement_cell(world, structure, ground.x, ground.z)
                    .ok_or(SubmissionError::SiteRefused(SiteRefusal::OutOfBounds))?;
                world
                    .preview_site(owner, structure_type, cell_x, cell_y)
                    .map_err(SubmissionError::SiteRefused)?;
                let order = UnitOrder::Build {
                    structure_type,
                    cell_x,
                    cell_y,
                };
                let center = site_center(world, structure, (cell_x, cell_y)).unwrap_or(ground);
                Ok((order, OrderMarkerKind::Move, center))
            }
        }
    }
}

/// Whether the match still takes orders. Looking around outlives it.
#[must_use]
pub fn orders_open(world: &SimWorld) -> bool {
    !world.match_state.result.is_over()
}

/// The sides of `structure`'s footprint in cells, or `None` for a non-structure.
#[must_use]
pub const fn footprint(structure: &UnitArchetype) -> Option<(u32, u32)> {
    match structure.shape {
        ShapeKind::BuildingDome {
            footprint_w,
            footprint_h,
            ..
        } => Some((footprint_w as u32, footprint_h as u32)),
        ShapeKind::UnitSphere => None,
    }
}

/// The minimum corner, on one axis, of a footprint of `side` cells around `cell`, kept on the map.
///
/// An even side cannot centre on a cell, so it sits half a cell towards the higher coordinate.
const fn corner_around(cell: u32, side: u32, map_side: u32) -> u32 {
    let corner = cell.saturating_sub(side.saturating_sub(1) / 2);
    let last = map_side.saturating_sub(side);
    if corner < last {
        corner
    } else {
        last
    }
}

/// The minimum corner a `Place` click at world point `(x, z)` means, if on the map.
///
/// `x` and `z` are Bevy world units, which are map cells. Centres the footprint on the point, kept
/// on the map. An extractor (`capabilities.is_gas_extractor`) snaps to cover the nearest gas node
/// within [`EXTRACTOR_SNAP_CELLS`] of the point. Returns `None` for a point off the map or an
/// archetype with no footprint.
#[must_use]
pub fn placement_cell(
    world: &SimWorld,
    structure: &UnitArchetype,
    x: f32,
    z: f32,
) -> Option<(u32, u32)> {
    let (width, height) = footprint(structure)?;
    let clicked = world
        .map
        .world_to_cell(sim_point(Vec3::new(x, 0.0, z)))
        .ok()?;
    let center = if structure.capabilities.is_gas_extractor {
        nearest_gas_cell(world, clicked).unwrap_or(clicked)
    } else {
        clicked
    };
    Some((
        corner_around(center.0, width, world.map.width()),
        corner_around(center.1, height, world.map.height()),
    ))
}

/// The cell of the gas node nearest `cell`, if one lies within [`EXTRACTOR_SNAP_CELLS`].
fn nearest_gas_cell(world: &SimWorld, cell: (u32, u32)) -> Option<(u32, u32)> {
    world
        .map
        .resources()
        .iter()
        .filter(|node| node.kind == ResourceKind::Gas)
        .map(|node| {
            let reach = node
                .cell
                .0
                .abs_diff(cell.0)
                .max(node.cell.1.abs_diff(cell.1));
            (reach, node.cell)
        })
        .filter(|(reach, _)| *reach <= EXTRACTOR_SNAP_CELLS)
        .min_by_key(|(reach, _)| *reach)
        .map(|(_, cell)| cell)
}

/// The Bevy world point on the ground at the middle of a site with minimum corner `cell`.
#[must_use]
pub fn site_center(world: &SimWorld, structure: &UnitArchetype, cell: (u32, u32)) -> Option<Vec3> {
    let (width, height) = footprint(structure)?;
    let center = SimVec2::new(
        SimScalar::from_num(cell.0) + SimScalar::from_num(width) * SimScalar::HALF,
        SimScalar::from_num(cell.1) + SimScalar::from_num(height) * SimScalar::HALF,
    );
    let ground = world.map.terrain_altitude_scalar(center);
    Some(Vec3::new(
        center.x.to_f32(),
        ground.to_f32(),
        center.y.to_f32(),
    ))
}

#[cfg(test)]
#[allow(
    clippy::cast_precision_loss,
    reason = "cell numbers in these tests are tiny"
)]
mod tests {
    use super::*;
    use sim_map::{CliffLevel, GameMap, MapCell, ResourceNode};
    use sim_types::{MatchResult, Tick};

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    const ME: PlayerId = PlayerId(0);
    const SIDE: u32 = 64;
    const GAS_CELL: (u32, u32) = (30, 30);
    const MINERAL_CELL: (u32, u32) = (50, 12);

    fn node(kind: ResourceKind, cell: (u32, u32)) -> ResourceNode {
        ResourceNode {
            pos: SimVec2::new(
                SimScalar::from_num(cell.0) + SimScalar::HALF,
                SimScalar::from_num(cell.1) + SimScalar::HALF,
            ),
            kind,
            remaining: 100,
            cell,
            placed: None,
        }
    }

    fn flat_world() -> Result<SimWorld, Box<dyn std::error::Error>> {
        let map = GameMap::from_cells(
            SIDE,
            SIDE,
            vec![MapCell::default_ground(CliffLevel(0)); (SIDE * SIDE) as usize],
            vec![
                node(ResourceKind::Gas, GAS_CELL),
                node(ResourceKind::Mineral, MINERAL_CELL),
            ],
            Vec::new(),
        )?;
        Ok(sim_fixtures::world(map, 13))
    }

    fn dome_where(
        world: &SimWorld,
        wanted: impl Fn(&UnitArchetype) -> bool,
    ) -> Result<UnitArchetype, Box<dyn std::error::Error>> {
        Ok(world
            .catalog
            .archetypes()
            .find(|a| matches!(a.shape, ShapeKind::BuildingDome { .. }) && wanted(a))
            .ok_or("the catalog has no such structure")?
            .clone())
    }

    fn extractor(world: &SimWorld) -> Result<UnitArchetype, Box<dyn std::error::Error>> {
        dome_where(world, |a| a.capabilities.is_gas_extractor)
    }

    fn plain_dome(world: &SimWorld) -> Result<UnitArchetype, Box<dyn std::error::Error>> {
        dome_where(world, |a| !a.capabilities.is_gas_extractor)
    }

    /// A copy of `structure` with the given footprint.
    fn sized(structure: &UnitArchetype, width: u8, height: u8) -> UnitArchetype {
        let mut sized = structure.clone();
        sized.shape = ShapeKind::BuildingDome {
            footprint_w: width,
            footprint_h: height,
            shape: sim_types::FootprintShape::full(width, height),
        };
        sized
    }

    /// A completed builder of `structure`, or any unit that can raise it.
    fn builder_for(
        world: &mut SimWorld,
        structure: &UnitArchetype,
    ) -> Result<EntityId, Box<dyn std::error::Error>> {
        let unit_type = world
            .catalog
            .archetypes()
            .find(|a| a.can_raise(structure) && a.default_locomotion.max_speed > SimScalar::ZERO)
            .ok_or("nothing raises this structure")?
            .unit_type_id;
        let at = SimVec2::new(SimScalar::from_i32(8), SimScalar::from_i32(8));
        Ok(world.spawn_unit(unit_type, ME, at)?)
    }

    #[test]
    fn an_odd_footprint_centres_on_the_clicked_cell() -> TestResult {
        let world = flat_world()?;
        let dome = sized(&plain_dome(&world)?, 3, 3);
        assert_eq!(
            placement_cell(&world, &dome, 20.5, 40.25),
            Some((19, 39)),
            "cell (20, 40) sits in the middle of a 3x3 at (19, 39)"
        );
        Ok(())
    }

    /// Plan `2026-11-18-contour-footprints` WP7: the one-cell footprint (the Sensor Tower
    /// analogue's, B-138) is the clicked cell itself.
    #[test]
    fn a_one_cell_footprint_centres_on_the_clicked_cell() -> TestResult {
        let world = flat_world()?;
        let dome = sized(&plain_dome(&world)?, 1, 1);
        assert_eq!(placement_cell(&world, &dome, 20.5, 40.25), Some((20, 40)));
        assert_eq!(placement_cell(&world, &dome, 0.25, 0.75), Some((0, 0)));
        Ok(())
    }

    #[test]
    fn an_even_footprint_contains_the_clicked_cell() -> TestResult {
        let world = flat_world()?;
        let dome = sized(&plain_dome(&world)?, 4, 2);
        assert_eq!(placement_cell(&world, &dome, 20.5, 40.5), Some((19, 40)));
        Ok(())
    }

    #[test]
    fn a_click_by_the_edge_keeps_the_footprint_on_the_map() -> TestResult {
        let world = flat_world()?;
        let dome = sized(&plain_dome(&world)?, 5, 5);
        assert_eq!(placement_cell(&world, &dome, 0.5, 0.5), Some((0, 0)));
        let far = SIDE as f32 - 0.5;
        assert_eq!(
            placement_cell(&world, &dome, far, far),
            Some((SIDE - 5, SIDE - 5))
        );
        Ok(())
    }

    #[test]
    fn a_point_off_the_map_has_no_cell() -> TestResult {
        let world = flat_world()?;
        let dome = plain_dome(&world)?;
        assert_eq!(placement_cell(&world, &dome, -0.5, 4.5), None);
        assert_eq!(placement_cell(&world, &dome, 4.5, SIDE as f32 + 1.0), None);
        Ok(())
    }

    #[test]
    fn something_with_no_footprint_cannot_be_placed() -> TestResult {
        let world = flat_world()?;
        let unit = world
            .catalog
            .archetypes()
            .find(|a| !matches!(a.shape, ShapeKind::BuildingDome { .. }))
            .ok_or("the catalog has no mobile unit")?;
        assert_eq!(placement_cell(&world, unit, 4.5, 4.5), None);
        Ok(())
    }

    #[test]
    fn an_extractor_snaps_to_cover_a_nearby_gas_node() -> TestResult {
        let world = flat_world()?;
        let extractor = sized(&extractor(&world)?, 3, 3);
        let reach = EXTRACTOR_SNAP_CELLS as f32;
        let (x, z) = (GAS_CELL.0 as f32 + 0.5 + reach, GAS_CELL.1 as f32 + 0.5);
        assert_eq!(
            placement_cell(&world, &extractor, x, z),
            Some((GAS_CELL.0 - 1, GAS_CELL.1 - 1)),
            "the node must end up under the middle of the footprint"
        );
        Ok(())
    }

    #[test]
    fn an_extractor_beyond_snap_range_stays_where_it_was_clicked() -> TestResult {
        let world = flat_world()?;
        let extractor = sized(&extractor(&world)?, 3, 3);
        let x = GAS_CELL.0 as f32 + 1.5 + EXTRACTOR_SNAP_CELLS as f32;
        let z = GAS_CELL.1 as f32 + 0.5;
        assert_eq!(
            placement_cell(&world, &extractor, x, z),
            Some((GAS_CELL.0 + EXTRACTOR_SNAP_CELLS, GAS_CELL.1 - 1))
        );
        Ok(())
    }

    #[test]
    fn only_an_extractor_snaps() -> TestResult {
        let world = flat_world()?;
        let dome = sized(&plain_dome(&world)?, 3, 3);
        let (x, z) = (GAS_CELL.0 as f32 + 2.5, GAS_CELL.1 as f32 + 0.5);
        assert_eq!(
            placement_cell(&world, &dome, x, z),
            Some((GAS_CELL.0 + 1, GAS_CELL.1 - 1))
        );
        Ok(())
    }

    #[test]
    fn a_mineral_node_does_not_attract_an_extractor() -> TestResult {
        let world = flat_world()?;
        let extractor = sized(&extractor(&world)?, 3, 3);
        let (x, z) = (MINERAL_CELL.0 as f32 + 0.5, MINERAL_CELL.1 as f32 + 1.5);
        assert_eq!(
            placement_cell(&world, &extractor, x, z),
            Some((MINERAL_CELL.0 - 1, MINERAL_CELL.1))
        );
        Ok(())
    }

    #[test]
    fn the_marker_of_a_placement_sits_on_the_middle_of_the_site() -> TestResult {
        let world = flat_world()?;
        let dome = plain_dome(&world)?;
        let (order, kind, at) = CommandMode::Place(dome.unit_type_id).order_at(
            &world,
            ME,
            Vec3::new(20.5, 0.0, 20.5),
        )?;
        assert_eq!(kind, OrderMarkerKind::Move);
        let UnitOrder::Build { cell_x, cell_y, .. } = order else {
            return Err("placing must build".into());
        };
        let (width, height) = footprint(&dome).ok_or("a dome has a footprint")?;
        assert_eq!(at.x, cell_x as f32 + width as f32 * 0.5);
        assert_eq!(at.z, cell_y as f32 + height as f32 * 0.5);
        Ok(())
    }

    #[test]
    fn a_site_on_a_node_is_refused_by_what_the_player_knows() -> TestResult {
        let world = flat_world()?;
        let dome = plain_dome(&world)?;
        let at = Vec3::new(
            MINERAL_CELL.0 as f32 + 0.5,
            0.0,
            MINERAL_CELL.1 as f32 + 0.5,
        );
        assert_eq!(
            CommandMode::Place(dome.unit_type_id).order_at(&world, ME, at),
            Err(SubmissionError::SiteRefused(SiteRefusal::CoversResource))
        );
        Ok(())
    }

    #[test]
    fn a_click_off_the_map_refuses_the_site_as_out_of_bounds() -> TestResult {
        let world = flat_world()?;
        let dome = plain_dome(&world)?;
        assert_eq!(
            CommandMode::Place(dome.unit_type_id).order_at(&world, ME, Vec3::new(-3.0, 0.0, 3.0)),
            Err(SubmissionError::SiteRefused(SiteRefusal::OutOfBounds))
        );
        Ok(())
    }

    #[test]
    fn an_unknown_structure_is_named_as_such() -> TestResult {
        let world = flat_world()?;
        let unknown = UnitTypeId(u16::MAX);
        assert_eq!(
            CommandMode::Place(unknown).order_at(&world, ME, Vec3::ZERO),
            Err(SubmissionError::InvalidStructure(unknown))
        );
        Ok(())
    }

    #[test]
    fn normal_targets_nothing() -> TestResult {
        let world = flat_world()?;
        assert_eq!(
            CommandMode::Normal.order_at(&world, ME, Vec3::ZERO),
            Err(SubmissionError::UnsupportedOrder)
        );
        Ok(())
    }

    #[test]
    fn a_mode_survives_while_a_selected_unit_can_carry_it_out() -> TestResult {
        let mut world = flat_world()?;
        let dome = plain_dome(&world)?;
        let builder = builder_for(&mut world, &dome)?;
        let mut mode = CommandMode::Place(dome.unit_type_id);

        mode.reconcile(Some(&world), Some(ME), &[builder]);
        assert_eq!(mode, CommandMode::Place(dome.unit_type_id));

        mode.reconcile(Some(&world), Some(ME), &[]);
        assert_eq!(mode, CommandMode::Normal);
        Ok(())
    }

    #[test]
    fn a_mode_ends_with_its_owner_its_world_or_its_match() -> TestResult {
        let mut world = flat_world()?;
        let dome = plain_dome(&world)?;
        let builder = builder_for(&mut world, &dome)?;
        let armed = CommandMode::Place(dome.unit_type_id);

        let mut mode = armed;
        mode.reconcile(Some(&world), None, &[builder]);
        assert_eq!(mode, CommandMode::Normal, "no controlled player");

        let mut mode = armed;
        mode.reconcile(None, Some(ME), &[builder]);
        assert_eq!(mode, CommandMode::Normal, "no world");

        let mut mode = armed;
        mode.reconcile(Some(&world), Some(PlayerId(1)), &[builder]);
        assert_eq!(mode, CommandMode::Normal, "a selection of someone else");

        world.match_state.result = MatchResult::Draw { tick: Tick(1) };
        let mut mode = armed;
        mode.reconcile(Some(&world), Some(ME), &[builder]);
        assert_eq!(mode, CommandMode::Normal, "a closed match");
        assert!(!orders_open(&world));
        Ok(())
    }

    /// Plan `2026-11-23-stance-checked-orders` D-6 (B-173): the Attack mode lives while a
    /// selected unit could take an attack on a unit or an attack-move, so a selection of
    /// anchored units keeps it (they attack units) and an unarmed one ends it.
    #[test]
    fn attack_stays_for_anchored_units_and_ends_for_unarmed_ones() -> TestResult {
        let mut world = flat_world()?;
        let tank_arch = world
            .catalog
            .archetypes()
            .find(|a| {
                a.modes
                    .iter()
                    .any(|mode| mode.is_immobile && mode.ground_weapon_override.is_some())
                    && a.stance_armed(None)
            })
            .ok_or("an armed archetype with an anchoring mode")?
            .clone();
        let tank = world.spawn_unit(
            tank_arch.unit_type_id,
            ME,
            SimVec2::new(SimScalar::from_num(10), SimScalar::from_num(10)),
        )?;
        let switch = tank_arch
            .abilities
            .iter()
            .position(|ability| matches!(ability.effect, AbilityEffectSpec::SwitchMode { .. }))
            .ok_or("its switch")?;
        assert!(world.switch_mode(
            tank,
            u8::try_from(switch)?,
            sim_types::ModeDirection::Enter,
            None
        ));
        while world.entities[&tank].channeling_remaining_ticks > 0 {
            let tick = world.current_tick;
            world.step(&sim_types::TickBundle {
                tick: Tick(tick),
                commands: Vec::new(),
                state_checksum: None,
            });
        }
        assert!(world.entities[&tank].is_immobile, "anchored");
        let structure = dome_where(&world, |a| a.stance_armed(None))?;
        let armed = world.spawn_structure(structure.unit_type_id, ME, 20, 20)?;
        let unarmed_dome = plain_dome(&world)?;
        assert!(!unarmed_dome.stance_armed(None));
        let unarmed = world.spawn_structure(unarmed_dome.unit_type_id, ME, 40, 40)?;

        for selection in [vec![tank], vec![armed], vec![tank, armed]] {
            let mut mode = CommandMode::AttackMove;
            mode.reconcile(Some(&world), Some(ME), &selection);
            assert_eq!(mode, CommandMode::AttackMove, "{selection:?}");
        }
        let mut mode = CommandMode::AttackMove;
        mode.reconcile(Some(&world), Some(ME), &[unarmed]);
        assert_eq!(mode, CommandMode::Normal, "an unarmed structure");
        Ok(())
    }

    #[test]
    fn normal_needs_nothing_to_stay() {
        let mut mode = CommandMode::Normal;
        mode.reconcile(None, None, &[]);
        assert_eq!(mode, CommandMode::Normal);
    }

    /// Plan `2026-12-07-transport-unload-cadence` C-2: an Unload All At click on the ground
    /// orders `UnloadAt` at the point, the minimap may carry it out, and the mode lives while a
    /// carrier is selected.
    #[test]
    fn unload_at_aims_at_the_ground_and_needs_a_carrier() -> TestResult {
        let mut world = flat_world()?;
        let carrier_type = world
            .catalog
            .archetypes()
            .find(|a| {
                a.capabilities.transport.is_some()
                    && a.default_locomotion.mover_type == sim_types::MoverType::Air
            })
            .ok_or("a carrier")?
            .unit_type_id;
        let carrier = world.spawn_unit(
            carrier_type,
            ME,
            SimVec2::new(SimScalar::from_num(10), SimScalar::from_num(10)),
        )?;
        let mode = CommandMode::UnloadAt;
        assert!(mode.allows_minimap());
        assert_eq!(mode.cast_key(), None);
        let (order, kind, at) = mode.order_at(&world, ME, Vec3::new(12.5, 0.0, 9.25))?;
        assert_eq!(
            order,
            UnitOrder::UnloadAt {
                target: SimVec2::new(SimScalar::from_num(12.5), SimScalar::from_num(9.25)),
            }
        );
        assert_eq!(kind, OrderMarkerKind::Move);
        assert_eq!(at, Vec3::new(12.5, 0.0, 9.25));
        let mut kept = mode;
        kept.reconcile(Some(&world), Some(ME), &[carrier]);
        assert_eq!(kept, mode, "a selected carrier keeps the mode");
        let dome = plain_dome(&world)?;
        let worker = builder_for(&mut world, &dome)?;
        let mut ended = mode;
        ended.reconcile(Some(&world), Some(ME), &[worker]);
        assert_eq!(ended, CommandMode::Normal, "no carrier in the selection");
        Ok(())
    }

    /// Plan `2026-12-02-morphs-larva-warpin-power` WP8: a warp-in click orders the product at
    /// the ground point; the mode lives while a selected gate warps the product in, and the
    /// minimap never carries it out (5.0.14 `AllowMinimap 0`).
    #[test]
    fn a_warp_in_aims_at_the_ground_and_needs_a_gate_that_warps_it() -> TestResult {
        let mut world = flat_world()?;
        let gate_arch = dome_where(&world, |a| a.capabilities.warp_train.is_some())?;
        let product = gate_arch
            .capabilities
            .warp_train
            .as_ref()
            .and_then(|spec| spec.products.first())
            .ok_or("a warp product")?
            .unit;
        let gate = world.spawn_structure(gate_arch.unit_type_id, ME, 20, 20)?;
        let mode = CommandMode::WarpIn(product);
        assert!(!mode.allows_minimap());
        assert!(CommandMode::AttackMove.allows_minimap());
        let (order, kind, at) = mode.order_at(&world, ME, Vec3::new(12.5, 0.0, 9.25))?;
        assert_eq!(
            order,
            UnitOrder::WarpIn {
                product,
                point: SimVec2::new(SimScalar::from_num(12.5), SimScalar::from_num(9.25)),
            }
        );
        assert_eq!(kind, OrderMarkerKind::Move);
        assert_eq!(at, Vec3::new(12.5, 0.0, 9.25));

        let mut kept = mode;
        kept.reconcile(Some(&world), Some(ME), &[gate]);
        assert_eq!(kept, mode, "a gate that warps the product keeps the mode");
        let dome = plain_dome(&world)?;
        let worker = builder_for(&mut world, &dome)?;
        let mut ended = mode;
        ended.reconcile(Some(&world), Some(ME), &[worker]);
        assert_eq!(ended, CommandMode::Normal, "no gate in the selection");
        let other = world
            .catalog
            .archetypes()
            .find(|a| {
                !matches!(a.shape, ShapeKind::BuildingDome { .. })
                    && gate_arch
                        .capabilities
                        .warp_train
                        .as_ref()
                        .is_some_and(|spec| spec.product(a.unit_type_id).is_none())
            })
            .ok_or("a unit the gate does not warp")?
            .unit_type_id;
        let mut foreign = CommandMode::WarpIn(other);
        foreign.reconcile(Some(&world), Some(ME), &[gate]);
        assert_eq!(foreign, CommandMode::Normal, "the gate does not warp it");
        Ok(())
    }
}
