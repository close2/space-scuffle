//! CR-11 of plan `2026-12-02-creep` (WP7): what each player knows of creep, through the public
//! tick API and `SimWorld::write_player_view`.
//!
//! # Responsibility
//! Proves D-12 on a world with real creep: a player's `PlayerView::creep` equals the true creep
//! on every cell it sees, holds the creep last seen on explored cells in fog while the truth
//! there changes, and is clear on cells it never explored; its `creep_revision` moves only when
//! that knowledge does; a world without creep publishes no creep at all.
//!
//! # How it fits
//! The creep comes from a complete town hall that names a source (its start creep is grown at
//! tick 0, plan AB-9) and recedes once it is killed (D-5). The other player looks with a scout
//! placed at setup and killed again; rows are chosen by their data, never named (charter
//! §3.3).
//!
//! # Invariants
//! - Behaviour is reached through `step`; setup may spawn or kill an entity, never
//!   while a test measures.
//! - After every step the leak check holds: no known bit on an unexplored cell, and the truth on
//!   every visible cell.

use sim_core::SimWorld;
use sim_map::{CliffLevel, GameMap, MapCell};
use sim_types::{
    EntityId, FactionId, MoverType, PlacementFlag, PlayerId, PlayerView, ShapeKind, SimScalar,
    SimVec2, Tick, TickBundle, UnitTypeId, VisibilityState,
};
use std::collections::BTreeMap;
use std::error::Error;

type TestResult = Result<(), Box<dyn Error>>;

const OWNER: PlayerId = PlayerId(0);
const VIEWER: PlayerId = PlayerId(1);
const SIDE: u32 = 96;
/// The hall's minimum corner; its creep reaches about 14 cells around (30, 30).
const HALL_SITE: (u32, u32) = (28, 28);
/// Where the viewer's scout stands: at the creep's eastern edge.
const SCOUT: (i32, i32) = (44, 30);

fn step(world: &mut SimWorld) {
    let bundle = TickBundle {
        tick: Tick(world.current_tick),
        commands: Vec::new(),
        state_checksum: None,
    };
    world.step(&bundle);
    assert_eq!(world.diagnostics(), []);
}

fn view_of(world: &SimWorld, viewer: PlayerId) -> PlayerView {
    let mut view = PlayerView::default();
    world.write_player_view(viewer, &mut view);
    view
}

fn known(view: &PlayerView, cell: usize) -> bool {
    view.creep
        .get(cell / 64)
        .is_some_and(|word| word & (1 << (cell % 64)) != 0)
}

/// The faction `view` publishes cell `cell`'s known creep under, and how many bitsets hold it
/// (plan `2026-12-16-per-faction-creep` D-4).
fn known_faction(view: &PlayerView, cell: usize) -> (Option<FactionId>, usize) {
    let stride = view.creep.len();
    let mut found = (None, 0);
    for (index, faction) in view.creep_faction_ids.iter().enumerate() {
        let set = view
            .creep_by_faction
            .get(index * stride + cell / 64)
            .is_some_and(|word| word & (1 << (cell % 64)) != 0);
        if set {
            found = (Some(*faction), found.1 + 1);
        }
    }
    found
}

/// The leak check of D-12 for `viewer`: no known creep on an unexplored cell, and on every
/// visible cell exactly the truth, with the true faction (plan `2026-12-16-per-faction-creep`
/// P-5); each known cell is in exactly one published faction bitset and no other cell in any.
/// Returns the number of known cells.
fn check_view(world: &SimWorld, viewer: PlayerId) -> usize {
    let view = view_of(world, viewer);
    let field = world.creep().field();
    let attribution = world.creep().attribution();
    assert_eq!(
        view.creep_by_faction.len(),
        view.creep.len() * view.creep_faction_ids.len(),
        "one bitset per published faction"
    );
    assert_eq!(view.creep.is_empty(), view.creep_faction_ids.is_empty());
    let mut count = 0;
    for (cell, state) in view.visibility.iter().enumerate() {
        let bit = known(&view, cell);
        let index = u32::try_from(cell).unwrap_or(u32::MAX);
        let (faction, holders) = known_faction(&view, cell);
        assert_eq!(
            holders,
            usize::from(bit),
            "cell {cell}: the split's union is the creep"
        );
        match state {
            VisibilityState::Unexplored => assert!(!bit, "cell {cell} is unexplored"),
            VisibilityState::Visible => {
                assert_eq!(bit, field.has_creep_index(index), "visible cell {cell}");
                assert_eq!(
                    faction,
                    attribution.faction_of(index),
                    "visible cell {cell}"
                );
            }
            VisibilityState::Fogged => {}
        }
        count += usize::from(bit);
    }
    count
}

/// A flat world with a complete town hall of [`OWNER`] that spreads creep, returning it.
fn creeped_world() -> Result<(SimWorld, EntityId), Box<dyn Error>> {
    let cells = vec![MapCell::default_ground(CliffLevel(0)); (SIDE * SIDE) as usize];
    let map = GameMap::from_cells(SIDE, SIDE, cells, Vec::new(), Vec::new())?;
    let mut world = sim_fixtures::try_world(map, 41)?;
    let hall = world
        .catalog
        .archetypes()
        .find(|arch| {
            arch.capabilities.creep_source.is_some()
                && matches!(arch.shape, ShapeKind::BuildingDome { .. })
                && arch.placement_excludes.has(PlacementFlag::NearResources)
        })
        .ok_or("no town hall names a creep source")?
        .unit_type_id;
    let id = world.spawn_structure(hall, OWNER, HALL_SITE.0, HALL_SITE.1)?;
    Ok((world, id))
}

/// A ground unit type of the viewer's to scout with.
fn scout_type(world: &SimWorld) -> Result<UnitTypeId, Box<dyn Error>> {
    Ok(world
        .catalog
        .archetypes()
        .find(|arch| {
            arch.default_locomotion.mover_type == MoverType::Ground
                && !matches!(arch.shape, ShapeKind::BuildingDome { .. })
                && arch.sight_radius > SimScalar::from_i32(5)
        })
        .ok_or("no ground unit")?
        .unit_type_id)
}

/// CR-11: the viewer knows nothing before it looks; a scout shows it the truth where it sees;
/// once the scout is gone the knowledge is frozen while the creep recedes in fog, the revision
/// does not move, and nothing leaks; a second look shows the receded truth and moves the
/// revision.
#[test]
fn fogged_creep_is_frozen_at_last_sight_and_unexplored_shows_none() -> TestResult {
    let (mut world, hall) = creeped_world()?;
    step(&mut world);
    assert!(
        world.creep().field().count() > 400,
        "the hall's start creep"
    );
    let blind = view_of(&world, VIEWER);
    assert_eq!(
        blind.creep,
        Vec::<u64>::new(),
        "nothing explored, nothing known"
    );
    assert_eq!(blind.creep_revision, 0);
    let own = check_view(&world, OWNER);
    assert!(own > 0, "the owner sees its own creep");

    let scout_kind = scout_type(&world)?;
    let at = SimVec2::from_i32(SCOUT.0, SCOUT.1);
    let scout = world.spawn_unit(scout_kind, VIEWER, at)?;
    step(&mut world);
    let seen = check_view(&world, VIEWER);
    assert!(seen > 0, "the scout sees creep");
    let first = view_of(&world, VIEWER);
    assert!(first.creep_revision > 0);
    step(&mut world);
    assert_eq!(
        view_of(&world, VIEWER).creep_revision,
        first.creep_revision,
        "unchanged knowledge keeps its revision"
    );

    world.entities.get_mut(&scout).ok_or("the scout")?.hp = SimScalar::ZERO;
    step(&mut world);
    step(&mut world);
    assert!(!world.entities.contains_key(&scout), "the scout is gone");
    world.entities.get_mut(&hall).ok_or("the hall")?.hp = SimScalar::ZERO;
    let frozen = view_of(&world, VIEWER);
    let before = world.creep().field().count();
    for _ in 0..1_500 {
        step(&mut world);
        check_view(&world, VIEWER);
    }
    assert!(
        world.creep().field().count() + 60 < before,
        "the creep receded meanwhile"
    );
    let later = view_of(&world, VIEWER);
    assert_eq!(later.creep, frozen.creep, "fogged creep stays as last seen");
    assert_eq!(later.creep_revision, frozen.creep_revision);

    world.spawn_unit(scout_kind, VIEWER, at)?;
    step(&mut world);
    let again = check_view(&world, VIEWER);
    let looked = view_of(&world, VIEWER);
    assert!(looked.creep_revision > frozen.creep_revision);
    assert!(again < seen, "the second look shows the receded creep");
    Ok(())
}

/// Two creep-spreading town halls of different factions, by their data: the first such row of
/// the lowest faction, and the first of the next.
fn two_halls(world: &SimWorld) -> Result<[(UnitTypeId, FactionId); 2], Box<dyn Error>> {
    let mut by_faction: BTreeMap<FactionId, UnitTypeId> = BTreeMap::new();
    for arch in world.catalog.archetypes() {
        if arch.capabilities.creep_source.is_some()
            && matches!(arch.shape, ShapeKind::BuildingDome { .. })
            && arch.placement_excludes.has(PlacementFlag::NearResources)
        {
            by_faction.entry(arch.faction).or_insert(arch.unit_type_id);
        }
    }
    let mut halls = by_faction.into_iter().map(|(faction, id)| (id, faction));
    match (halls.next(), halls.next()) {
        (Some(first), Some(second)) => Ok([first, second]),
        _ => Err("two factions with a creep-spreading town hall".into()),
    }
}

/// P-5 of plan `2026-12-16-per-faction-creep` (D-4): the viewer sees the overlap of two halls'
/// creep in the older hall's faction; the older hall dies in fog, so the overlap is the
/// younger's in truth, but the viewer keeps its last-seen faction; a second look shows the
/// truth. Unexplored cells are in no bitset, and the split's union is `PlayerView::creep`
/// throughout (`check_view`).
#[test]
fn faction_change_in_fog_is_not_seen() -> TestResult {
    let cells = vec![MapCell::default_ground(CliffLevel(0)); (SIDE * SIDE) as usize];
    let map = GameMap::from_cells(SIDE, SIDE, cells, Vec::new(), Vec::new())?;
    let mut world = sim_fixtures::try_world(map, 47)?;
    let [(older_type, older_faction), (younger_type, younger_faction)] = two_halls(&world)?;
    let older = world.spawn_structure(older_type, OWNER, 28, 28)?;
    world.spawn_structure(younger_type, OWNER, 40, 28)?;
    step(&mut world);
    let scout_kind = scout_type(&world)?;
    let at = SimVec2::from_i32(36, 31);
    let scout = world.spawn_unit(scout_kind, VIEWER, at)?;
    step(&mut world);
    check_view(&world, VIEWER);
    let first = view_of(&world, VIEWER);
    // The overlap cells the viewer sees: supported by both halls, shown as the older's.
    let overlap: Vec<usize> = (0..(SIDE * SIDE) as usize)
        .filter(|&cell| {
            first.visibility[cell] == VisibilityState::Visible
                && world.creep().field().support()[cell] >= 2
        })
        .collect();
    assert!(!overlap.is_empty(), "premise: the scout sees the overlap");
    for &cell in &overlap {
        assert_eq!(
            known_faction(&first, cell).0,
            Some(older_faction),
            "cell {cell}"
        );
    }
    assert!(
        (0..(SIDE * SIDE) as usize)
            .filter(|&cell| first.visibility[cell] == VisibilityState::Unexplored)
            .all(|cell| known_faction(&first, cell).1 == 0),
        "unexplored cells are in no bitset"
    );

    world.entities.get_mut(&scout).ok_or("the scout")?.hp = SimScalar::ZERO;
    step(&mut world);
    step(&mut world);
    world.entities.get_mut(&older).ok_or("the older hall")?.hp = SimScalar::ZERO;
    step(&mut world);
    step(&mut world);
    let attribution = world.creep().attribution();
    for &cell in &overlap {
        let index = u32::try_from(cell)?;
        assert_eq!(
            attribution.faction_of(index),
            Some(younger_faction),
            "truth, cell {cell}"
        );
    }
    let fogged = view_of(&world, VIEWER);
    check_view(&world, VIEWER);
    for &cell in &overlap {
        assert_ne!(
            fogged.visibility[cell],
            VisibilityState::Visible,
            "premise: in fog"
        );
        assert_eq!(
            known_faction(&fogged, cell).0,
            Some(older_faction),
            "cell {cell} keeps its last-seen faction in fog"
        );
    }
    assert_eq!(
        fogged.creep_revision,
        view_of(&world, VIEWER).creep_revision
    );

    world.spawn_unit(scout_kind, VIEWER, at)?;
    step(&mut world);
    check_view(&world, VIEWER);
    let again = view_of(&world, VIEWER);
    assert!(again.creep_revision > fogged.creep_revision);
    for &cell in &overlap {
        if again.visibility[cell] == VisibilityState::Visible {
            assert_eq!(
                known_faction(&again, cell).0,
                Some(younger_faction),
                "cell {cell}"
            );
        }
    }
    Ok(())
}

/// CR-11: a world without creep publishes no creep in any view, so its views keep their
/// serialized bytes.
#[test]
fn a_world_without_creep_publishes_none() -> TestResult {
    let cells = vec![MapCell::default_ground(CliffLevel(0)); (SIDE * SIDE) as usize];
    let map = GameMap::from_cells(SIDE, SIDE, cells, Vec::new(), Vec::new())?;
    let mut world = sim_fixtures::try_world(map, 43)?;
    let scout_kind = scout_type(&world)?;
    world.spawn_unit(scout_kind, OWNER, SimVec2::from_i32(20, 20))?;
    for _ in 0..5 {
        step(&mut world);
    }
    for viewer in [OWNER, VIEWER] {
        let view = view_of(&world, viewer);
        assert_eq!(view.creep, Vec::<u64>::new());
        assert_eq!(view.creep_revision, 0);
        let text = ron::to_string(&view)?;
        assert!(!text.contains("creep"), "{text}");
    }
    Ok(())
}

/// A match opens with its start creep known: the view of tick 0 shows a player the creep around
/// its own hall and none of its enemy's, the first tick has nothing left to tell it, and the
/// hashed vision maps are as untouched as before.
#[test]
fn the_view_of_tick_0_shows_the_own_halls_creep_and_not_the_enemys() -> TestResult {
    let assets = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let mut world = sim_core::scenario::load_scenario_world(
        &assets,
        std::path::Path::new("scenarios/swarm_skirmish.ron"),
    )?;
    assert_eq!(world.current_tick, 0);
    let field = world.creep().field();
    let truth: Vec<bool> = (0..world.map.width() * world.map.height())
        .map(|cell| field.has_creep_index(cell))
        .collect();
    assert!(truth.contains(&true), "premise: the hall has start creep");

    let own = view_of(&world, OWNER);
    let seen: Vec<bool> = (0..truth.len()).map(|cell| known(&own, cell)).collect();
    assert!(seen.contains(&true), "the owner knows its creep at tick 0");
    assert!(
        seen.iter().zip(&truth).all(|(known, real)| !known || *real),
        "nothing is known that is not there"
    );
    assert_eq!(own.creep_faction_ids.len(), 1);
    assert_eq!(
        view_of(&world, VIEWER).creep,
        Vec::<u64>::new(),
        "the enemy's creep is out of sight"
    );
    assert!(
        world.vision_maps.iter().all(|map| map
            .states()
            .iter()
            .all(|s| *s == VisibilityState::Fogged)
            && map.visible_counter().iter().all(|count| *count == 0)),
        "the opening sight is not left in the hashed maps"
    );

    step(&mut world);
    check_view(&world, OWNER);
    let first = view_of(&world, OWNER);
    for cell in 0..truth.len() {
        assert!(
            seen[cell] || !truth[cell] || !known(&first, cell),
            "cell {cell}: the first tick tells only of creep it grew"
        );
    }
    Ok(())
}
