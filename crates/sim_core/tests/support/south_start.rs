//! The start of the canyon march: a player's units on the open side of their hall.
//!
//! The zig-zag tests judge a march over open ground. Starting units stand between their hall and its
//! minerals, so on `showcase_canyon` player 0's would first have to file round the hall; the tests
//! put them south of it, where the way out is free.

use sim_core::base_side::BaseSide;
use sim_core::SimWorld;
use sim_types::{PlayerId, SimScalar, SimVec2};

/// Moves the mobile units of `player`, in id order, onto the ring of cells round that player's
/// one structure, from its south-western corner on.
pub fn start_south(world: &mut SimWorld, player: PlayerId) -> Result<(), &'static str> {
    let owned = |id| world.entities.get(id).is_some_and(|e| e.owner == player);
    let hall = world.map.structures().values().find(|s| owned(&s.id));
    let hall = hall.ok_or("the player has a hall")?;
    let low = |cell: u32| i32::try_from(cell).map_err(|_| "a cell of the map");
    let (x, y) = (low(hall.top_left.0)?, low(hall.top_left.1)?);
    let (w, h) = (i32::from(hall.width), i32::from(hall.height));
    let mut ring = BaseSide::South.ring(x - 1, x + w, y - 1, y + h);
    let centre = |cell| SimScalar::from_i32(cell) + SimScalar::HALF;
    for unit in world.entities.values_mut() {
        if unit.owner == player && !unit.is_immobile {
            let (x, y) = ring.next().ok_or("one ring holds the units")?;
            unit.position = SimVec2::new(centre(x), centre(y));
            unit.pos_at_tick_start = unit.position;
        }
    }
    Ok(())
}
