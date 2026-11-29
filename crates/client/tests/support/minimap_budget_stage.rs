//! Stages the minimap's budget world on the shipped skirmish (plan `2026-12-01-minimap` M-B1,
//! M-B2 and Amendment 1, A1.11).
//!
//! # Responsibility
//! Two steps on a live `SimWorld`, shared by the release bench `minimap_prepare` and the GPU
//! child `minimap_budget_child`, so both measure the same world:
//! - [`scout_enemy_structures`] places one mobile unit of the viewer on open ground beside every
//!   structure of another player; once the scouts have seen them, [`recall_scouts`] removes the
//!   scouts (health to zero, reaped on the next tick), so every enemy structure is remembered
//!   (`PlayerView::remembered_structures`, B-252) and listed as a remembered square;
//! - [`add_armies`] adds [`UNITS_PER_PLAYER`] units of each player's first mobile type on open
//!   cells, the first player's from one map corner and the second's from the opposite corner.
//!
//! # How it fits
//! The bench includes this file with `#[path = "../tests/support/minimap_budget_stage.rs"]`, the
//! GPU test with `#[path = "support/minimap_budget_stage.rs"]`. It is setup only: it issues no
//! order and asserts nothing.
//!
//! # Invariants
//! - Spots are found by reading the map (open ground, no structure), never written as coordinates,
//!   and unit types are each player's own first mobile unit, so no catalog identity is named.
//! - Every function is deterministic for a given world: entities are visited in id order.

use sim_core::SimWorld;
use sim_map::CellFlags;
use sim_types::{EntityId, PlayerId, SimScalar, SimVec2};

/// Units added per player.
pub const UNITS_PER_PLAYER: usize = 200;

/// The two players of the skirmish.
const PLAYERS: [PlayerId; 2] = [PlayerId(0), PlayerId(1)];

/// Distance from a structure's centre at which a scout is placed, world units.
const SCOUT_DISTANCE: f32 = 5.0;

/// Directions tried round a structure for its scout.
const SCOUT_DIRECTIONS: u16 = 16;

/// Why the staging failed.
#[derive(Debug)]
pub enum StageError {
    /// A player of the skirmish has no mobile unit to copy.
    NoMobileUnit(PlayerId),
    /// No open ground was found beside the structure.
    NoGroundBeside(EntityId),
}

impl std::fmt::Display for StageError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoMobileUnit(player) => {
                write!(formatter, "player {} has no mobile unit", player.0)
            }
            Self::NoGroundBeside(id) => {
                write!(formatter, "no open ground beside structure {}", id.0)
            }
        }
    }
}

impl std::error::Error for StageError {}

/// The first mobile unit type of `owner`, in entity order.
fn mobile_type(world: &SimWorld, owner: PlayerId) -> Result<sim_types::UnitTypeId, StageError> {
    world
        .entities
        .values()
        .find(|unit| unit.owner == owner && !unit.is_immobile)
        .map(|unit| unit.unit_type_id)
        .ok_or(StageError::NoMobileUnit(owner))
}

/// The simulation point of a map point.
fn sim(x: f32, y: f32) -> SimVec2 {
    SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(y))
}

/// Whether the cell under `point` is walkable ground with no structure on it, by the map's
/// flags and by the movement's own test (`SimWorld::is_position_pathable`).
fn open_cell(world: &SimWorld, point: SimVec2) -> bool {
    SimWorld::is_position_pathable(&world.map, point, point)
        && world
            .map
            .world_to_cell(point)
            .ok()
            .and_then(|(x, y)| world.map.cell(x, y).ok())
            .is_some_and(|cell| {
                cell.flags.contains(CellFlags::GROUND_PATHABLE)
                    && !cell.flags.contains(CellFlags::OCCUPIED_BY_STRUCTURE)
            })
}

/// Whether `point` and the four points one cell from it are open cells, so a unit placed there
/// has room for its terrain radius (at most half a cell for the units staged here).
fn open_ground(world: &SimWorld, point: SimVec2) -> bool {
    let one = SimScalar::ONE;
    [
        SimVec2::new(SimScalar::ZERO, SimScalar::ZERO),
        SimVec2::new(one, SimScalar::ZERO),
        SimVec2::new(-one, SimScalar::ZERO),
        SimVec2::new(SimScalar::ZERO, one),
        SimVec2::new(SimScalar::ZERO, -one),
    ]
    .into_iter()
    .all(|offset| open_cell(world, point + offset))
}

/// Places one unit of `viewer` beside every structure of another player and returns the scouts.
///
/// # Errors
/// [`StageError`] when the viewer has no mobile unit or a structure has no open ground round it.
pub fn scout_enemy_structures(
    world: &mut SimWorld,
    viewer: PlayerId,
) -> Result<Vec<EntityId>, StageError> {
    let kind = mobile_type(world, viewer)?;
    let enemies: Vec<(EntityId, f32, f32)> = world
        .map
        .structures()
        .keys()
        .filter_map(|id| {
            let unit = world.entities.get(id)?;
            (unit.owner != viewer)
                .then(|| (*id, unit.position.x.to_f32(), unit.position.y.to_f32()))
        })
        .collect();
    let mut scouts = Vec::with_capacity(enemies.len());
    for (id, x, y) in enemies {
        let mut scout = None;
        for step in 0..SCOUT_DIRECTIONS {
            let angle = f32::from(step) * std::f32::consts::TAU / f32::from(SCOUT_DIRECTIONS);
            let point = sim(
                x + angle.cos() * SCOUT_DISTANCE,
                y + angle.sin() * SCOUT_DISTANCE,
            );
            if open_ground(world, point) {
                scout = world.spawn_unit(kind, viewer, point).ok();
                if scout.is_some() {
                    break;
                }
            }
        }
        scouts.push(scout.ok_or(StageError::NoGroundBeside(id))?);
    }
    Ok(scouts)
}

/// Sets every scout's health to zero, so the next tick reaps them and the viewer stops seeing the
/// structures they watched.
pub fn recall_scouts(world: &mut SimWorld, scouts: &[EntityId]) {
    for scout in scouts {
        if let Some(unit) = world.entities.get_mut(scout) {
            unit.hp = SimScalar::ZERO;
        }
    }
}

/// Adds [`UNITS_PER_PLAYER`] units of each player's first mobile type on open cells, the first
/// player's from the map's first corner and the second's from the opposite corner, and returns
/// how many were placed.
///
/// # Errors
/// [`StageError::NoMobileUnit`] when a player has no mobile unit to copy.
pub fn add_armies(world: &mut SimWorld) -> Result<usize, StageError> {
    let mut added = 0;
    for (index, owner) in PLAYERS.into_iter().enumerate() {
        let unit_type = mobile_type(world, owner)?;
        let (width, height) = (world.map.width(), world.map.height());
        let mut placed = 0;
        'cells: for row in 0..height {
            for column in 0..width {
                if placed == UNITS_PER_PLAYER {
                    break 'cells;
                }
                let (x, y) = if index == 0 {
                    (column, row)
                } else {
                    (width - 1 - column, height - 1 - row)
                };
                let at = SimVec2::new(
                    SimScalar::from_num(x) + SimScalar::HALF,
                    SimScalar::from_num(y) + SimScalar::HALF,
                );
                if open_ground(world, at) && world.spawn_unit(unit_type, owner, at).is_ok() {
                    placed += 1;
                }
            }
        }
        added += placed;
    }
    Ok(added)
}
