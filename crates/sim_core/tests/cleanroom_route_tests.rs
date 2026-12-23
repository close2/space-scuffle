//! # Integration Test: the clean-room route layer (layer 1)
//!
//! # Responsibility
//! Plan `2026-12-20-cleanroom-movement` WP-C4, through the public API of
//! `sim_core::movement::cleanroom::route`, on real `GameMap` terrain:
//! - **T-F4** (budget independence within a budget): a group walking round a wall as points,
//!   driven only by route answers, gives the identical trace when run twice with the same
//!   budget; across budgets 1×, 2× and unlimited the finished field is identical and the
//!   documented difference is only how many queries were answered "not ready" (fewer with a
//!   larger budget);
//! - the budget is never exceeded, including ticks with graph repair after a belief change;
//! - the field cache is keyed by belief version: a reveal drops the field, the next one is
//!   built on the new belief, and a no-op reveal keeps it;
//! - a goal that moves behind a wall keeps its unit on a route and the fields bounded; a holder
//!   dying away from a route interrupts nobody on it; two players' work shares the budget evenly;
//! - one field serves a whole group; a stray unit gets an extension; a goal in another
//!   component is snapped; the labels after belief changes equal the whole-map flood.
//!
//! # How it fits
//! No tick calls the route layer before WP-C5 (the intent layer comes first), so these tests are
//! its only world-free callers; `sim_map`'s `route_graph_tests.rs` covers the coarse level.
//!
//! # Invariants
//! Integer only; units walk as points (no contact, no clamp): the tests are about the route.

use sim_core::movement::cleanroom::route::{
    GroupGoal, RouteBudget, RouteError, RouteLayer, RouteMode, RouteQuery, ROUTE_BUDGET_POINTS,
};
use sim_map::fields::{ComponentLabels, HolderStamp, RadiusClass, RadiusClasses, WallMask};
use sim_map::{CellFlags, CliffLevel, GameMap, MapCell, PlacedFootprint, StructureFootprint};
use sim_types::{EntityId, SimScalar, SimVec2};

type TestResult = Result<(), Box<dyn std::error::Error>>;

/// Radius 0.375 world units (24/64), the prototype's runner and rifle.
fn runner() -> Result<RadiusClass, Box<dyn std::error::Error>> {
    Ok(RadiusClass::from_terrain_radius(SimScalar::from_raw(
        24 << 26,
    ))?)
}

/// A 32×24-cell map with a wall at x = 16 from y = 0 to 17 (a 6-cell gap at the north end)
/// and a block of rock in the west half.
fn wall_map() -> Result<GameMap, Box<dyn std::error::Error>> {
    let mut map = GameMap::new(32, 24, MapCell::default_ground(CliffLevel(1)))?;
    for y in 0..18 {
        map.cell_mut(16, y)?.flags = CellFlags::empty();
    }
    for y in 8..12 {
        for x in 6..9 {
            map.cell_mut(x, y)?.flags = CellFlags::empty();
        }
    }
    Ok(map)
}

fn layer(budget: RouteBudget) -> Result<RouteLayer, Box<dyn std::error::Error>> {
    let terrain = WallMask::terrain(&wall_map()?)?;
    let classes = RadiusClasses::from_radii([SimScalar::from_raw(24 << 26)])?;
    Ok(RouteLayer::new(&terrain, classes, 2, budget))
}

fn at(x: i32, y: i32) -> SimVec2 {
    SimVec2::from_i32(x, y)
}

/// One recorded tick: points expanded, then every unit's (mode, direction, remaining).
type TickTrace = (u64, Vec<(RouteMode, SimVec2, SimScalar)>);

/// Twelve units west of the wall walk towards a group goal east of it, a quarter unit per
/// tick along their route direction, for `ticks` ticks.
fn walk(routes: &mut RouteLayer, ticks: u32) -> Result<(Vec<TickTrace>, Vec<SimVec2>), RouteError> {
    let class = RadiusClass::from_terrain_radius(SimScalar::from_raw(24 << 26))?;
    let mut units: Vec<SimVec2> = (0..12)
        .map(|i| at(3 + (i % 4) * 2, 3 + (i / 4) * 2))
        .collect();
    let goal = at(26, 4);
    let step = SimScalar::from_raw(1 << 30);
    let mut trace = Vec::new();
    for _ in 0..ticks {
        let used = routes.tick()?;
        let members = units.clone();
        let mut answers = Vec::new();
        for unit in &mut units {
            let query = RouteQuery {
                position: *unit,
                class,
                goal,
                group: Some(GroupGoal {
                    goal,
                    members: &members,
                }),
                moving: false,
            };
            let answer = routes.route(0, &query)?;
            if answer.remaining > step {
                *unit += answer.direction * step;
            }
            answers.push((answer.mode, answer.direction, answer.remaining));
        }
        trace.push((used, answers));
    }
    Ok((trace, units))
}

#[test]
fn t_f4_same_budget_same_trace_and_budgets_differ_only_in_waiting() -> TestResult {
    let goal_point = layer(RouteBudget::Unlimited)?
        .walls(0)?
        .lattice()
        .nearest_point(at(26, 4));
    let mut not_ready = Vec::new();
    let mut fields = Vec::new();
    let mut extensions = Vec::new();
    for budget in [
        RouteBudget::PointsPerTick(1024),
        RouteBudget::PointsPerTick(2048),
        RouteBudget::Unlimited,
    ] {
        let (first, end_a) = walk(&mut layer(budget)?, 160)?;
        let mut again = layer(budget)?;
        let (second, end_b) = walk(&mut again, 160)?;
        assert_eq!(
            first, second,
            "{budget:?}: the same budget gives the same trace"
        );
        assert_eq!(end_a, end_b);
        if let RouteBudget::PointsPerTick(points) = budget {
            assert!(first.iter().all(|(used, _)| *used <= points), "{budget:?}");
            assert!(again.stats().worst_tick <= points);
        }
        // Everyone ends at the goal, round the wall.
        for unit in &end_a {
            assert!(
                (*unit - at(26, 4)).length() < SimScalar::from_i32(2),
                "{budget:?}: {unit:?}"
            );
        }
        let field = again
            .ready_field(0, runner()?, goal_point)
            .ok_or("the group's field is ready")?;
        fields.push(field.clone());
        not_ready.push(again.stats().not_ready);
        extensions.push(again.stats().extensions);
        assert_eq!(again.stats().fields_started, 1, "one field for the group");
    }
    assert_eq!(
        fields[0], fields[1],
        "the finished field does not depend on the budget"
    );
    assert_eq!(fields[1], fields[2]);
    assert!(
        not_ready[0] > not_ready[1] && not_ready[1] > not_ready[2],
        "{not_ready:?}"
    );
    // Unlimited: every unit waits the one tick before the first build. One a step outside the
    // corridor follows it from its edge while the extension is built, so it waits no more.
    assert!(extensions[2] > 0, "a unit left the corridor");
    assert_eq!(not_ready[2], 12, "{not_ready:?} {extensions:?}");
    Ok(())
}

#[test]
fn the_budget_holds_through_belief_changes_and_repairs() -> TestResult {
    let mut routes = layer(RouteBudget::PointsPerTick(ROUTE_BUDGET_POINTS / 16))?;
    let class = runner()?;
    let mut position = at(3, 3);
    for tick in 0..200_u32 {
        if tick % 40 == 10 {
            let id = EntityId(tick);
            let footprint =
                PlacedFootprint::new((20 + tick / 40, 6), StructureFootprint::square(2, 2));
            assert!(routes.update_belief(0, |b| b.reveal_structure(id, footprint))?);
        }
        let used = routes.tick()?;
        assert!(used <= ROUTE_BUDGET_POINTS / 16, "tick {tick}: {used}");
        let answer = routes.route(
            0,
            &RouteQuery {
                position,
                class,
                goal: at(26, 4),
                group: None,
                moving: false,
            },
        )?;
        position += answer.direction * SimScalar::from_raw(1 << 30);
    }
    let stats = routes.stats();
    assert!(stats.maintenance_points > 0, "repairs ran from the budget");
    assert_eq!(stats.belief_changes, 5);
    assert!(stats.worst_tick <= ROUTE_BUDGET_POINTS / 16);
    Ok(())
}

#[test]
fn a_reveal_invalidates_the_field_and_a_no_op_does_not() -> TestResult {
    let mut routes = layer(RouteBudget::Unlimited)?;
    let class = runner()?;
    let query = RouteQuery {
        position: at(3, 3),
        class,
        goal: at(26, 4),
        group: None,
        moving: false,
    };
    let goal_point = routes.walls(0)?.lattice().nearest_point(at(26, 4));
    assert_eq!(routes.route(0, &query)?.mode, RouteMode::NotReady);
    routes.tick()?;
    let before = routes.route(0, &query)?;
    assert_eq!(before.mode, RouteMode::Field);
    let version = routes.belief(0)?.version();
    // A structure in the gap: the walk round it is longer.
    let gap = PlacedFootprint::new((15, 19), StructureFootprint::square(3, 3));
    assert!(routes.update_belief(0, |b| b.reveal_structure(EntityId(9), gap))?);
    assert_eq!(routes.belief(0)?.version(), version + 1);
    assert!(
        routes.ready_field(0, class, goal_point).is_none(),
        "the old version's field is gone"
    );
    assert_eq!(routes.route(0, &query)?.mode, RouteMode::NotReady);
    routes.tick()?;
    let after = routes.route(0, &query)?;
    assert_eq!(after.mode, RouteMode::Field);
    assert!(
        after.remaining > before.remaining,
        "{:?} vs {:?}",
        after.remaining,
        before.remaining
    );
    // The other player has not seen it: its belief and fields are untouched.
    assert_eq!(routes.belief(1)?.version(), 0);
    // Seeing the same structure again changes nothing and keeps the field.
    assert!(!routes.update_belief(0, |b| b.reveal_structure(EntityId(9), gap))?);
    assert!(routes.ready_field(0, class, goal_point).is_some());
    assert_eq!(routes.stats().fields_started, 2);
    Ok(())
}

#[test]
fn labels_after_belief_changes_equal_the_flood() -> TestResult {
    let mut routes = layer(RouteBudget::Unlimited)?;
    let class = runner()?;
    let shapes = [((15, 19), 3), ((4, 4), 2), ((20, 10), 4)];
    for (i, &((x, y), size)) in shapes.iter().enumerate() {
        let footprint = PlacedFootprint::new((x, y), StructureFootprint::square(size, size));
        let id = EntityId(u32::try_from(i)?);
        routes.update_belief(1, |b| b.reveal_structure(id, footprint))?;
        let walls = routes.walls(1)?;
        let oracle = ComponentLabels::build(walls, class);
        let labels = routes.components(1, class)?;
        let n = u32::try_from(walls.lattice().len())?;
        for a in (0..n).step_by(7) {
            for b in [0, n / 3, n / 2, n - 1] {
                let same_oracle = oracle.label(a) != 0 && oracle.label(a) == oracle.label(b);
                let same_tiles =
                    labels.component(a) != 0 && labels.component(a) == labels.component(b);
                assert_eq!(same_oracle, same_tiles, "points {a}, {b} after reveal {i}");
            }
            assert_eq!(oracle.label(a) == 0, labels.component(a) == 0);
        }
    }
    Ok(())
}

#[test]
fn a_goal_in_another_component_is_snapped_into_the_units() -> TestResult {
    let mut routes = layer(RouteBudget::Unlimited)?;
    let class = runner()?;
    // The goal lies inside the rock block (cells 6..9 × 8..12).
    let answer = routes.route(
        0,
        &RouteQuery {
            position: at(3, 3),
            class,
            goal: at(7, 10),
            group: None,
            moving: false,
        },
    )?;
    assert!(answer.snapped);
    let walls = routes.walls(0)?;
    let labels = routes.components(0, class)?;
    let start = walls.lattice().nearest_point(at(3, 3));
    let snapped = walls.lattice().nearest_point(answer.goal);
    assert_eq!(labels.component(snapped), labels.component(start));
    assert!((answer.goal - at(7, 10)).length() <= SimScalar::from_i32(2));
    Ok(())
}

#[test]
fn a_stray_unit_gets_an_extension_then_follows_the_field() -> TestResult {
    let mut routes = layer(RouteBudget::Unlimited)?;
    let class = runner()?;
    let goal = at(26, 4);
    let members = [at(3, 3)];
    let group = Some(GroupGoal {
        goal,
        members: &members,
    });
    routes.route(
        0,
        &RouteQuery {
            position: at(3, 3),
            class,
            goal,
            group,
            moving: false,
        },
    )?;
    routes.tick()?;
    // A unit of the same group far from the corridor (south-west, behind the rock).
    let stray = RouteQuery {
        position: at(2, 21),
        class,
        goal,
        group,
        moving: false,
    };
    let first = routes.route(0, &stray)?;
    assert_eq!(first.mode, RouteMode::NotReady);
    routes.tick()?;
    let second = routes.route(0, &stray)?;
    assert_eq!(second.mode, RouteMode::Field);
    let stats = routes.stats();
    assert_eq!(stats.fields_started, 1);
    assert!(stats.extensions >= 1);
    Ok(())
}

#[test]
fn unknown_players_and_classes_are_typed_errors() -> TestResult {
    let mut routes = layer(RouteBudget::Unlimited)?;
    let query = RouteQuery {
        position: at(3, 3),
        class: runner()?,
        goal: at(5, 5),
        group: None,
        moving: false,
    };
    assert_eq!(routes.route(7, &query), Err(RouteError::UnknownPlayer(7)));
    assert!(routes.update_belief(7, |_| ()).is_err());
    let other = RadiusClass::from_terrain_radius(SimScalar::ONE)?;
    assert!(matches!(
        routes.route(
            0,
            &RouteQuery {
                class: other,
                ..query
            }
        ),
        Err(RouteError::UnknownClass(64))
    ));
    Ok(())
}

/// B-419 (plan Amendment 19, A19-9): a unit standing in true rock, with no passable lattice
/// point near it, is answered `Embedded` — straight at its goal, unsnapped, never a stop — so
/// the tick can project it out or end its order with `NoProgress`, never count it as arrived.
#[test]
fn a_unit_in_rock_is_embedded_and_heads_for_its_goal() -> TestResult {
    let mut routes = layer(RouteBudget::Unlimited)?;
    let goal = at(4, 20);
    let query = RouteQuery {
        position: SimVec2::new(SimScalar::from_num(7.5), SimScalar::from_num(10)),
        class: runner()?,
        goal,
        group: None,
        moving: false,
    };
    let answer = routes.route(0, &query)?;
    assert_eq!(answer.mode, RouteMode::Embedded);
    assert!(!answer.snapped);
    assert_eq!(answer.goal, goal);
    assert!(answer.remaining > SimScalar::from_num(9));
    assert!(
        answer.direction.y > SimScalar::ZERO,
        "it heads for the goal"
    );
    Ok(())
}

/// B-441: a holder changes the belief field near it even where it walls no lattice point, and
/// the relabel must cover that. Seven holders of radius 1/8, centred where no lattice point lies
/// strictly inside them, close the 6-cell gap to a runner (each opening 34/64, under the 42/64
/// the class needs with its tolerance); removing one opens it again, and moving one closes it. After every change the tiled labels equal the
/// flood of the layer's own walls.
#[test]
fn labels_after_holder_changes_equal_the_flood() -> TestResult {
    let mut routes = layer(RouteBudget::Unlimited)?;
    let class = runner()?;
    let sixty_fourths =
        |x: i64, y: i64| SimVec2::new(SimScalar::from_raw(x << 26), SimScalar::from_raw(y << 26));
    let holder = |k: i64, y: i64| HolderStamp {
        id: EntityId(u32::try_from(k).unwrap_or(0)),
        centre: sixty_fourths(1064, y),
        radius: SimScalar::from_raw(8 << 26),
    };
    let row: Vec<HolderStamp> = (0..7).map(|k| holder(k, 1194 + 50 * k)).collect();
    let without_two: Vec<HolderStamp> = row
        .iter()
        .copied()
        .filter(|h| h.id != EntityId(2))
        .collect();
    let mut moved = row.clone();
    moved[2] = holder(2, 1194 + 50 * 2 + 2);
    let steps = [
        (&row, false),
        (&without_two, true),
        (&moved, false),
        (&Vec::new(), true),
    ];
    for (step, (holders, open)) in steps.into_iter().enumerate() {
        assert!(routes.update_belief(1, |b| b.set_holders(holders.iter().copied()))?);
        let walls = routes.walls(1)?;
        let lattice = walls.lattice();
        assert_eq!(
            routes.belief(1)?.wall_mask(),
            WallMask::terrain(&wall_map()?)?,
            "no holder walls a lattice point"
        );
        let oracle = ComponentLabels::build(walls, class);
        let labels = routes.components(1, class)?;
        let n = u32::try_from(lattice.len())?;
        for a in (0..n).step_by(7) {
            for b in [0, n / 3, n / 2, n - 1] {
                let same_oracle = oracle.label(a) != 0 && oracle.label(a) == oracle.label(b);
                let same_tiles =
                    labels.component(a) != 0 && labels.component(a) == labels.component(b);
                assert_eq!(same_oracle, same_tiles, "points {a}, {b} after step {step}");
            }
            assert_eq!(oracle.label(a) == 0, labels.component(a) == 0);
        }
        let (west, east) = (
            lattice.nearest_point(at(3, 22)),
            lattice.nearest_point(at(26, 22)),
        );
        assert_ne!(labels.component(west), 0);
        assert_eq!(
            labels.component(west) == labels.component(east),
            open,
            "step {step}: the gap is open only without the full row"
        );
    }
    Ok(())
}

/// A unit whose target paces on the far side of the wall, one lattice point every second tick:
/// it always has a route, and neither the fields nor the queue grow with the target's steps.
#[test]
fn a_target_moving_behind_a_wall_keeps_its_hunter_on_a_route() -> TestResult {
    let mut routes = layer(RouteBudget::PointsPerTick(ROUTE_BUDGET_POINTS))?;
    let class = runner()?;
    let mut goal = at(26, 4);
    let mut not_ready = 0;
    for tick in 0..500_i64 {
        if tick % 2 == 0 {
            // Up and down between y = 4 and y = 14, a quarter unit at a time.
            let along = (tick / 2) % 80;
            let quarters = if along < 40 { along } else { 80 - along };
            goal.y = SimScalar::from_i32(4) + SimScalar::from_raw(quarters << 30);
        }
        routes.tick()?;
        let answer = routes.route(
            0,
            &RouteQuery {
                position: at(3, 3),
                class,
                goal,
                group: None,
                moving: true,
            },
        )?;
        not_ready += u32::from(answer.mode == RouteMode::NotReady);
        assert!(
            routes.field_count() <= 16,
            "tick {tick}: {} fields",
            routes.field_count()
        );
    }
    assert!(not_ready <= 5, "{not_ready} of 500 ticks without a route");
    Ok(())
}

/// Forty holders in the west die one by one, every fifth tick, while a unit in the east walks
/// round the wall's end: no death leaves it without a route.
#[test]
fn holders_dying_elsewhere_interrupt_no_route() -> TestResult {
    let mut map = GameMap::new(96, 64, MapCell::default_ground(CliffLevel(1)))?;
    for y in 0..40 {
        map.cell_mut(70, y)?.flags = CellFlags::empty();
    }
    let classes =
        RadiusClasses::from_radii([24_i64, 32, 40].map(|r| SimScalar::from_raw(r << 26)))?;
    let budget = RouteBudget::PointsPerTick(ROUTE_BUDGET_POINTS);
    let mut routes = RouteLayer::new(&WallMask::terrain(&map)?, classes, 2, budget);
    let holders: Vec<HolderStamp> = (0..40_u32)
        .zip((0..4).flat_map(|column| (0..10).map(move |row| (column, row))))
        .map(|(id, (column, row))| HolderStamp {
            id: EntityId(id),
            centre: at(10 + column, 10 + 2 * row),
            radius: SimScalar::from_raw(24 << 26),
        })
        .collect();
    let query = RouteQuery {
        position: at(60, 5),
        class: runner()?,
        goal: at(80, 5),
        group: None,
        moving: false,
    };
    let mut not_ready = 0;
    for tick in 0..200_usize {
        if tick % 5 == 0 {
            let alive = holders.iter().skip(tick / 5).copied();
            for player in 0..2 {
                routes.update_belief(player, |b| b.set_holders(alive.clone()))?;
            }
        }
        routes.tick()?;
        not_ready += u32::from(routes.route(1, &query)?.mode == RouteMode::NotReady);
    }
    assert!(not_ready <= 10, "{not_ready} of 200 ticks without a route");
    Ok(())
}

/// The same change and the same question for two players: both have their route at the same time,
/// give or take the tick on which the points neither share needed went to one of them.
#[test]
fn two_players_get_their_routes_back_together() -> TestResult {
    let mut routes = layer(RouteBudget::PointsPerTick(1024))?;
    let class = runner()?;
    // A building in the gap's way, so every field is built anew.
    let gap = PlacedFootprint::new((18, 19), StructureFootprint::square(3, 3));
    for player in 0..2 {
        assert!(routes.update_belief(player, |b| b.reveal_structure(EntityId(9), gap))?);
    }
    let mut first = [None::<u32>, None];
    for tick in 0..100_u32 {
        for (player, first) in (0..).zip(&mut first) {
            let query = RouteQuery {
                position: at(3, 3),
                class,
                goal: at(26, 4),
                group: None,
                moving: false,
            };
            if routes.route(player, &query)?.mode == RouteMode::Field {
                first.get_or_insert(tick);
            }
        }
        routes.tick()?;
    }
    let (Some(a), Some(b)) = (first[0], first[1]) else {
        return Err("a route in 100 ticks".into());
    };
    assert!(a.abs_diff(b) <= 1, "ticks {a} and {b}");
    Ok(())
}

/// A layer made while a match runs spends no more than its budget on any tick, and once its graph
/// is searched it answers as one made at the match's start.
#[test]
fn a_deferred_layer_is_searched_from_the_budget_and_answers_alike() -> TestResult {
    let budget = RouteBudget::PointsPerTick(ROUTE_BUDGET_POINTS / 8);
    let terrain = WallMask::terrain(&wall_map()?)?;
    let classes = RadiusClasses::from_radii([SimScalar::from_raw(24 << 26)])?;
    let mut deferred = RouteLayer::deferred(&terrain, classes, 2, budget);
    assert_eq!(
        deferred.stats().load_points,
        0,
        "nothing is searched at once"
    );
    let mut ready = layer(budget)?;
    let query = RouteQuery {
        position: at(3, 3),
        class: runner()?,
        goal: at(26, 4),
        group: None,
        moving: false,
    };
    let mut answers = [None, None];
    for _ in 0..100 {
        for (routes, answer) in [&mut deferred, &mut ready].into_iter().zip(&mut answers) {
            assert!(routes.tick()? <= ROUTE_BUDGET_POINTS / 8);
            *answer = Some(routes.route(1, &query)?);
        }
    }
    assert_eq!(answers[0].map(|a| a.mode), Some(RouteMode::Field));
    assert_eq!(answers[0], answers[1]);
    Ok(())
}
