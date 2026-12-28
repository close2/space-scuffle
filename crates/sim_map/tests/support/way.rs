//! The one "is there a way" question of the map tests: whether a disc can come from a start to a
//! goal on the navigation mesh, as [`Pathfinder::reaches`] answers it (the flood of the nearest
//! reachable point, with the width of every triangle passed through).
//!
//! The tests of ramps, cliffs, diagonal cuts, bevels, wall-offs and resource footprints asked the
//! mesh route search this before it was removed; they never read the route, only whether there
//! was one.

use sim_map::{GameMap, PathRequestWithVision, Pathfinder};

/// Whether the disc of `request` can come from its start to its goal on `map`, by `pathfinder`'s
/// mesh of the request's class.
///
/// # Panics
/// When an end is invalid (off the mesh, in a triangle the request may not enter, or a goal
/// where the disc does not fit) or the class has no mesh: a test that means "there is no way"
/// must not pass because its goal was placed in a wall. Tests of invalid ends ask
/// [`Pathfinder::reaches`] itself.
pub fn way_exists<'a>(
    pathfinder: &mut Pathfinder,
    map: &GameMap,
    request: impl Into<PathRequestWithVision<'a>>,
) -> bool {
    let request = request.into();
    let reached = pathfinder.reaches(map, &request);
    assert!(
        reached.is_ok(),
        "invalid end for the way from {:?} to {:?} at radius {:?}: {reached:?}",
        request.start,
        request.goal,
        request.radius
    );
    reached == Ok(true)
}
