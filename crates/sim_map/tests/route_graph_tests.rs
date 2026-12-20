//! The route layer's coarse level through its public API (plan `2026-12-20-cleanroom-movement`
//! WP-C4, Amendments 2, 6 (b) and 7).
//!
//! # Responsibility
//! Pins that the component labels built on the tiles ([`TileComponents`]) give exactly the
//! whole-map flood's partition ([`ComponentLabels`]) after map load and after every belief
//! change on random maps (the P-1c criterion as a property test); that a portal graph repaired
//! after a belief change equals one built fresh on the new belief (so the dirty-tile padding
//! misses nothing); and that on the shipped canyon a corridor field from the channel search
//! reaches its target, costs at most 5 % more than the whole-map field at every start (P-1
//! criterion 4 in cost terms) and expands at most 10 % of the whole-map fields' points (P-1
//! criterion 1's bar).
//!
//! # How it fits
//! `sim_core`'s route layer (`movement::cleanroom::route`) composes exactly these calls; its
//! own tests (`cleanroom_route_tests.rs`) cover the budget, the cache keys and the queries.

#[path = "support/arena.rs"]
#[allow(
    dead_code,
    reason = "the shared map loader also serves other test files"
)]
mod arena;

use proptest::prelude::*;
use sim_map::fields::{
    BeliefPassability, ComponentLabels, CorridorFieldBuilder, CostField, FieldError, PortalGraph,
    RadiusClass, TileComponents, WallDistanceField, WallMask, FIELD_WALL_FADE,
};
use sim_map::{CellFlags, CliffLevel, GameMap, MapCell, PlacedFootprint, StructureFootprint};
use sim_types::{EntityId, SimScalar, SimVec2};

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn class(sixty_fourths: i64) -> Result<RadiusClass, FieldError> {
    RadiusClass::from_terrain_radius(SimScalar::from_raw(sixty_fourths << 26))
}

/// Whether two labelings induce the same partition of the points.
fn same_partition(a: &[u32], b: &[u32]) -> bool {
    let mut a_to_b = std::collections::BTreeMap::new();
    let mut b_to_a = std::collections::BTreeMap::new();
    a.iter().zip(b).all(|(&x, &y)| {
        (x == 0) == (y == 0)
            && (x == 0
                || (*a_to_b.entry(x).or_insert(y) == y && *b_to_a.entry(y).or_insert(x) == x))
    })
}

fn matches_flood(field: &WallDistanceField, labels: &TileComponents) -> bool {
    let oracle = ComponentLabels::build(field, labels.class());
    let n = u32::try_from(field.lattice().len()).unwrap_or(0);
    let a: Vec<u32> = (0..n).map(|i| oracle.label(i)).collect();
    let b: Vec<u32> = (0..n).map(|i| labels.component(i)).collect();
    same_partition(&a, &b)
}

/// A `w × h`-cell map with blocked cells where the xorshift stream from `seed` falls below
/// `density` percent.
fn random_map(
    w: u32,
    h: u32,
    density: u64,
    seed: u64,
) -> Result<GameMap, Box<dyn std::error::Error>> {
    let mut map = GameMap::new(w, h, MapCell::default_ground(CliffLevel(1)))?;
    let mut state = seed | 1;
    for y in 0..h {
        for x in 0..w {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            if state % 100 < density {
                map.cell_mut(x, y)?.flags = CellFlags::empty();
            }
        }
    }
    Ok(map)
}

/// Dirty-tile padding the route layer uses: `⌈(clearance + slack)/16⌉` lattice steps.
fn pad(units: i32) -> u32 {
    u32::try_from(units.max(0)).unwrap_or(0).div_ceil(16)
}

/// One belief change of the property test: reveal a `size`-cell square structure at `(x, y)`
/// as id `id`, or forget id `id`.
#[derive(Debug, Clone)]
enum Change {
    Reveal { id: u32, x: u32, y: u32, size: u8 },
    Forget { id: u32 },
}

fn change() -> impl Strategy<Value = Change> {
    prop_oneof![
        3 => (0_u32..4, 0_u32..20, 0_u32..20, 1_u8..4)
            .prop_map(|(id, x, y, size)| Change::Reveal { id, x, y, size }),
        1 => (0_u32..4).prop_map(|id| Change::Forget { id }),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(40))]

    /// P-1c criterion 1 as a property: after load and after every belief change, the tile
    /// labels' partition equals the whole-map flood's, for every class tried.
    #[test]
    fn tile_labels_equal_the_flood_through_belief_changes(
        w in 10_u32..22,
        h in 10_u32..22,
        density in 0_u64..30,
        seed in any::<u64>(),
        sixty_fourths in prop::sample::select(vec![0_i64, 16, 24, 32, 48]),
        changes in prop::collection::vec(change(), 1..5),
    ) {
        let run = || -> TestResult {
            let map = random_map(w, h, density, seed)?;
            let class = class(sixty_fourths)?;
            let mut belief = BeliefPassability::new(WallMask::terrain(&map)?);
            let mut mask = belief.wall_mask();
            let field = WallDistanceField::build(&mask);
            let (mut labels, work) = TileComponents::build(&field, class);
            assert_eq!(work.point_visits, field.lattice().len() as u64);
            assert!(matches_flood(&field, &labels), "after load");
            for change in &changes {
                match *change {
                    Change::Reveal { id, x, y, size } => {
                        let footprint = PlacedFootprint::new(
                            (x.min(w - 1), y.min(h - 1)),
                            StructureFootprint::square(size, size),
                        );
                        belief.reveal_structure(EntityId(id), footprint);
                    }
                    Change::Forget { id } => {
                        belief.forget_structure(EntityId(id));
                    }
                }
                let new_mask = belief.wall_mask();
                let new_field = WallDistanceField::build(&new_mask);
                let dirty = labels.grid().dirty_tiles(&mask, &new_mask, pad(class.clearance() + 32))?;
                let work = labels.relabel(&new_field, &dirty);
                assert_eq!(work.point_visits, dirty.iter().map(|&t| u64::from(labels.grid().bounds(t).len())).sum::<u64>());
                assert!(matches_flood(&new_field, &labels), "after {change:?}");
                mask = new_mask;
            }
            Ok(())
        };
        prop_assert!(run().is_ok(), "{:?}", run().err().map(|e| e.to_string()));
    }
}

#[test]
fn a_repaired_graph_equals_one_built_on_the_new_belief() -> TestResult {
    let map = random_map(24, 20, 12, 0x005e_edc4)?;
    let structures = [
        PlacedFootprint::new((5, 5), StructureFootprint::square(3, 3)),
        PlacedFootprint::new((14, 9), StructureFootprint::square(2, 4)),
        PlacedFootprint::new((20, 2), StructureFootprint::square(2, 2)),
    ];
    for sixty_fourths in [0, 24, 32, 64] {
        let class = class(sixty_fourths)?;
        let mut belief = BeliefPassability::new(WallMask::terrain(&map)?);
        let mut mask = belief.wall_mask();
        let (mut graph, load) = PortalGraph::build(&WallDistanceField::build(&mask), class);
        assert!(load.expanded > 0);
        for (i, footprint) in structures.iter().enumerate() {
            belief.reveal_structure(EntityId(u32::try_from(i)?), *footprint);
            let new_mask = belief.wall_mask();
            let walls = WallDistanceField::build(&new_mask);
            let dirty = graph.grid().dirty_tiles(
                &mask,
                &new_mask,
                pad(class.clearance() + FIELD_WALL_FADE + 32),
            )?;
            let queued = graph.repair(&walls, &dirty);
            assert!(queued.jobs > 0, "a structure on the map dirties some tile");
            let mut ran = 0;
            while let Some(points) = graph.run_job(&walls) {
                assert!(points <= 256);
                ran += 1;
            }
            assert_eq!(ran, queued.jobs);
            let (fresh, _) = PortalGraph::build(&walls, class);
            assert_eq!(graph, fresh, "class {sixty_fourths}, structure {i}");
            mask = new_mask;
        }
    }
    Ok(())
}

#[test]
fn canyon_corridor_fields_cost_at_most_five_percent_more_and_expand_less() -> TestResult {
    let map = arena::load_game_map(arena::SHOWCASE_CANYON_FILE);
    let walls = WallDistanceField::build(&WallMask::terrain(&map)?);
    let lattice = walls.lattice();
    let class = class(24)?;
    let labels = ComponentLabels::build(&walls, class);
    let (graph, _) = PortalGraph::build(&walls, class);
    let (tiles, _) = TileComponents::build(&walls, class);
    let (w, h) = (map.width(), map.height());
    let at = |fx: u32, fy: u32| -> Option<u32> {
        let pos = SimVec2::from_i32(
            i32::try_from(w * fx / 8).ok()?,
            i32::try_from(h * fy / 8).ok()?,
        );
        labels.nearest_passable_near(pos, 8)
    };
    let mut checked = 0;
    let (mut corridor_work, mut whole_work) = (0_u64, 0_u64);
    for (gx, gy) in [(7, 7), (1, 6), (4, 4)] {
        let Some(goal) = at(gx, gy) else { continue };
        let whole = CostField::build(&walls, class, goal)?;
        let whole_expanded = (0..u32::try_from(lattice.len())?)
            .filter(|&p| whole.cost(p).is_some())
            .count();
        for fy in 1..8 {
            for fx in 1..8 {
                let Some(start) = at(fx, fy) else { continue };
                let Some(best) = whole.cost(start) else {
                    continue;
                };
                let channel = graph.search(&walls, &tiles, goal, &[start])?;
                let mut corridor = CorridorFieldBuilder::new(&walls, class, goal, &channel.tiles)?;
                corridor.run(&walls, u64::MAX)?;
                let cost = corridor
                    .field()
                    .cost(start)
                    .ok_or("the channel's corridor reaches its own target (A9-2)")?;
                assert!(cost >= best);
                assert!(
                    u64::from(cost) * 100 <= u64::from(best) * 105,
                    "goal {goal} start {start}: corridor {cost} vs whole {best}"
                );
                corridor_work += corridor.expanded() + u64::from(channel.expanded);
                whole_work += whole_expanded as u64;
                checked += 1;
            }
        }
    }
    assert!(
        checked >= 60,
        "only {checked} start/goal pairs were connected"
    );
    // P-1 criterion 1's 10 % (set for the 256×256 canyon) holds here too: 7.5 % when written.
    assert!(
        corridor_work * 10 <= whole_work,
        "corridors {corridor_work} vs whole fields {whole_work}"
    );
    Ok(())
}
