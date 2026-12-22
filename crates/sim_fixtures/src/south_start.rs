//! A fixed start for tests that stage a scene round a player's first units.
//!
//! Starting units stand on the side of their hall its minerals lie on, so on a map such as
//! `showcase_canyon` player 0's stand in a narrow strip between the two. A test that needs open
//! ground about them, for a march, a click on bare terrain or a staged fight, puts them south of
//! the hall instead. Tests of the start itself never do.

use sim_core::base_side::BaseSide;
use sim_core::SimWorld;
use sim_types::{PlayerId, SimScalar, SimVec2};

/// Moves the mobile units of `player`, in id order, to the cell centres of the first ring round the
/// player's one structure, from its south-western corner on. Changes nothing for a player without
/// a structure, or with more units than the ring has cells.
///
/// Call it before the first tick: it leaves orders, routes and vision as they are.
pub fn start_south(world: &mut SimWorld, player: PlayerId) {
    let owned = |id| world.entities.get(id).is_some_and(|e| e.owner == player);
    let hall = world.map.structures().values().find(|s| owned(&s.id));
    let Some(hall) = hall else {
        return;
    };
    let low = |cell: u32| i32::try_from(cell).expect("invariant: map cells fit an i32");
    let (x, y) = (low(hall.top_left.0), low(hall.top_left.1));
    let (w, h) = (i32::from(hall.width), i32::from(hall.height));
    let ring: Vec<_> = BaseSide::South.ring(x - 1, x + w, y - 1, y + h).collect();
    let mut units: Vec<_> = world
        .entities
        .values_mut()
        .filter(|unit| unit.owner == player && !unit.is_immobile)
        .collect();
    if units.len() > ring.len() {
        return;
    }
    let centre = |cell| SimScalar::from_i32(cell) + SimScalar::HALF;
    for (unit, (x, y)) in units.iter_mut().zip(ring) {
        unit.position = SimVec2::new(centre(x), centre(y));
        unit.pos_at_tick_start = unit.position;
    }
}
