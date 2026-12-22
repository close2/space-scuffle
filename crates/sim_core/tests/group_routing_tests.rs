//! # Integration Test: route groups (plan `docs/plans/2026-11-10-group-routing.md`)
//!
//! # Responsibility
//! Pins, through the public command path, that a group command binds its members to the order's
//! ordinal and that the binding ends exactly when the order does; that an army ordered as one
//! passes an obstacle on one side; and that a bad `movement_rules.ron` fails loudly.
//!
//! # How it fits
//! The clean-room pipeline routes a group by one shared field; the groups themselves are formed by
//! `sim_core::movement::groups`.
//!
//! # Invariants
//! - Archetypes are chosen by capability, never by name.

use sim_core::catalog::{CatalogLoadError, RuntimeCatalogs};
use sim_core::movement::groups::{RouteGroup, RouteGroupId, RouteGroupKind};
use sim_core::scenario::{
    apply_initial_orders, build_world_with_catalogs, InitialOrder, ScenarioManifest,
    StartLoadoutCatalog,
};
use sim_core::{SimCoreError, SimWorld};
use sim_map::{CliffLevel, GameMap, MapCell, MapFile};
use sim_types::{
    AttackOrigin, EntityId, MoverType, PlayerCommand, PlayerId, ShapeKind, SimScalar, SimVec2,
    Tick, TickBundle, UnitOrder, UnitTypeId,
};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

type TestResult = Result<(), Box<dyn std::error::Error>>;
const SEED: u64 = 0x6e_2026_1110;

fn catalog_directory() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/catalog")
}

fn center(x: i32, y: i32) -> SimVec2 {
    SimVec2::from_i32(x, y) + SimVec2::new(SimScalar::HALF, SimScalar::HALF)
}

fn flat() -> Result<GameMap, Box<dyn std::error::Error>> {
    Ok(GameMap::new(
        64,
        64,
        MapCell::default_ground(CliffLevel(0)),
    )?)
}

/// A world on `map` with an unarmed mobile ground archetype.
fn world(map: GameMap) -> Result<(SimWorld, UnitTypeId), Box<dyn std::error::Error>> {
    let mut catalogs = RuntimeCatalogs::load_from_directory(catalog_directory())?;
    let kind = catalogs
        .units
        .archetypes()
        .find(|a| {
            a.default_locomotion.mover_type == MoverType::Ground
                && !a.is_immobile_by_default()
                && !matches!(a.shape, ShapeKind::BuildingDome { .. })
        })
        .ok_or("catalog requires a mobile archetype")?
        .unit_type_id;
    let arch = catalogs.units.get_mut(kind)?;
    arch.weapon = None;
    arch.ground_weapon = None;
    arch.air_weapon = None;
    let world = SimWorld::with_catalogs(map, SEED, catalogs.units, catalogs.upgrades)?;
    Ok((world, kind))
}

fn command(ids: &[EntityId], order: UnitOrder, queue: bool) -> PlayerCommand {
    PlayerCommand {
        player_id: PlayerId(0),
        entities: ids.to_vec(),
        order,
        queue,
    }
}

fn tick(world: &mut SimWorld, commands: Vec<PlayerCommand>) {
    world.step(&TickBundle {
        tick: Tick(world.current_tick),
        commands,
        state_checksum: None,
    });
}

fn spawn_row(
    world: &mut SimWorld,
    kind: UnitTypeId,
    cells: &[(i32, i32)],
) -> Result<Vec<EntityId>, Box<dyn std::error::Error>> {
    cells
        .iter()
        .map(|&(x, y)| Ok(world.spawn_unit(kind, PlayerId(0), center(x, y))?))
        .collect()
}

fn members(world: &SimWorld, group: u32) -> Vec<(EntityId, u32)> {
    world
        .route_groups()
        .iter()
        .find(|g| g.id == RouteGroupId(group))
        .map_or_default(|g| g.members.clone())
}

/// G-6a: ordinals through Move A, queued Move B, a chase pushed in front and ended, a retarget,
/// a flee and non-queued replacements; memberships drop exactly when their order is consumed.
#[test]
fn g6a_ordinals_follow_every_insertion_path() -> TestResult {
    let (mut world, kind) = world(flat()?)?;
    let ids = spawn_row(&mut world, kind, &[(10, 10), (12, 10), (14, 10)])?;
    let a = center(12, 13);
    let b = center(40, 40);
    tick(
        &mut world,
        vec![command(&ids, UnitOrder::Move { target: a }, false)],
    );
    tick(
        &mut world,
        vec![command(&ids, UnitOrder::Move { target: b }, true)],
    );
    let expect_a: Vec<_> = ids.iter().map(|&id| (id, 0)).collect();
    let expect_b: Vec<_> = ids.iter().map(|&id| (id, 1)).collect();
    assert_eq!(members(&world, 1), expect_a);
    assert_eq!(members(&world, 2), expect_b);
    let group = &world.route_groups()[0];
    assert_eq!((group.kind, group.target), (RouteGroupKind::Move, a));
    for &id in &ids {
        let unit = world.entities.get(&id).ok_or("unit")?;
        assert_eq!(
            (unit.route_orders_issued, unit.active_route_ordinal()),
            (2, 0)
        );
    }

    // A chase is pushed in front of the route order and ends; a retarget rewrites the front
    // order in place. Neither is a route order entering the queue.
    let unit = world.entities.get_mut(&ids[0]).ok_or("unit")?;
    unit.order_queue.push_front(UnitOrder::AttackTarget {
        target: ids[1],
        origin: AttackOrigin::Acquired,
    });
    assert_eq!(unit.active_route_ordinal(), 0);
    unit.order_queue.pop_front();
    if let Some(UnitOrder::Move { target }) = unit.order_queue.front_mut() {
        *target = a;
    }
    assert_eq!(
        (unit.route_orders_issued, unit.active_route_ordinal()),
        (2, 0)
    );

    // Walk until every unit has consumed Move A: group 1 dissolves, group 2 is active.
    for _ in 0..200 {
        tick(&mut world, Vec::new());
        if world.route_groups().iter().all(|g| g.id != RouteGroupId(1)) {
            break;
        }
    }
    assert_eq!(members(&world, 1), Vec::new(), "Move A was consumed by all");
    assert_eq!(members(&world, 2), expect_b);
    for &id in &ids {
        let unit = world.entities.get(&id).ok_or("unit")?;
        assert_eq!(unit.active_route_ordinal(), 1);
    }

    // A flee clears the queue and enqueues a Move: the flee path's own insertion.
    let unit = world.entities.get_mut(&ids[0]).ok_or("unit")?;
    unit.order_queue.clear();
    unit.enqueue_order(UnitOrder::Move {
        target: center(5, 5),
    });
    assert_eq!(
        (unit.route_orders_issued, unit.active_route_ordinal()),
        (3, 2)
    );
    tick(&mut world, Vec::new());
    assert_eq!(members(&world, 2), expect_b[1..].to_vec());

    // A single-unit non-queued replacement drops that member and forms no group.
    tick(
        &mut world,
        vec![command(&ids[1..2], UnitOrder::Move { target: b }, false)],
    );
    tick(&mut world, Vec::new());
    assert_eq!(members(&world, 2), expect_b[2..].to_vec());
    assert_eq!(world.route_groups().len(), 1);

    // A non-queued group order replaces the rest: group 2 dissolves, group 3 forms.
    tick(
        &mut world,
        vec![command(&ids, UnitOrder::AttackMove { target: a }, false)],
    );
    tick(&mut world, Vec::new());
    assert_eq!(members(&world, 2), Vec::new());
    let third = members(&world, 3);
    assert_eq!(
        third,
        vec![(ids[0], 3), (ids[1], 3), (ids[2], 2)],
        "each member is bound to the ordinal its own counter gave the order"
    );
    assert_eq!(world.route_groups()[0].kind, RouteGroupKind::AttackMove);
    assert_eq!(world.next_route_group(), RouteGroupId(4));
    Ok(())
}

/// G-4a: group ids and memberships do not depend on the order of `PlayerCommand::entities`.
#[test]
fn g4a_groups_do_not_depend_on_selection_order() -> TestResult {
    let mut results = Vec::new();
    for reverse in [false, true] {
        let (mut world, kind) = world(flat()?)?;
        let mut ids = spawn_row(&mut world, kind, &[(10, 10), (12, 10), (14, 10), (16, 10)])?;
        if reverse {
            ids.reverse();
        }
        let (left, right) = ids.split_at(2);
        tick(
            &mut world,
            vec![
                command(
                    left,
                    UnitOrder::Move {
                        target: center(30, 30),
                    },
                    false,
                ),
                command(
                    right,
                    UnitOrder::AttackMove {
                        target: center(31, 30),
                    },
                    false,
                ),
                command(
                    &ids,
                    UnitOrder::Move {
                        target: center(40, 40),
                    },
                    true,
                ),
            ],
        );
        results.push((world.route_groups().to_vec(), world.compute_checksum()));
    }
    // Reversal changes which units each half selects, so compare the full-selection group,
    // which has the same members, and the ids, which follow command order alone.
    let ids = |r: &(Vec<RouteGroup>, u64)| r.0.iter().map(|g| g.id).collect::<Vec<_>>();
    assert_eq!(ids(&results[0]), ids(&results[1]));
    assert_eq!(results[0].0[2], results[1].0[2]);
    Ok(())
}

/// D-1: a command with fewer than two ground recipients forms no group, and advances the order
/// counter alike.
#[test]
fn single_unit_commands_form_no_group() -> TestResult {
    let (mut world, kind) = world(flat()?)?;
    let ids = spawn_row(&mut world, kind, &[(10, 10), (12, 10)])?;
    let target = center(30, 30);
    for (selected, groups) in [(1, 0), (2, 1)] {
        let order = UnitOrder::Move { target };
        tick(&mut world, vec![command(&ids[..selected], order, false)]);
        assert_eq!(world.route_groups().len(), groups);
    }
    let unit = world.entities.get(&ids[0]).ok_or("unit")?;
    assert_eq!(unit.route_orders_issued, 2);
    Ok(())
}

/// Air units do not path: one in a group command joins no group.
#[test]
fn air_units_join_no_group() -> TestResult {
    let (mut world, kind) = world(flat()?)?;
    let air_kind = world
        .catalog
        .archetypes()
        .find(|a| a.default_locomotion.mover_type == MoverType::Air && !a.is_immobile_by_default())
        .ok_or("an air archetype")?
        .unit_type_id;
    let mut ids = spawn_row(&mut world, kind, &[(10, 10), (12, 10)])?;
    let air = world.spawn_unit(air_kind, PlayerId(0), center(10, 6))?;
    ids.push(air);
    let target = center(30, 30);
    tick(
        &mut world,
        vec![command(&ids, UnitOrder::AttackMove { target }, false)],
    );
    let group = &world.route_groups()[0];
    assert_eq!(group.ordinal_of(air), None);
    assert_eq!(group.members.len(), 2);
    Ok(())
}

/// A catalog directory holding copies of the shipped files, removed on drop.
struct Bundle {
    directory: PathBuf,
}

impl Bundle {
    fn new(label: &str) -> Result<Self, std::io::Error> {
        let directory = std::env::temp_dir().join(format!(
            "space-scuffle-movement-rules-{}-{label}",
            std::process::id()
        ));
        std::fs::create_dir_all(&directory)?;
        for entry in std::fs::read_dir(catalog_directory())? {
            let path = entry?.path();
            if let Some(name) = path.file_name() {
                std::fs::copy(&path, directory.join(name))?;
            }
        }
        Ok(Self { directory })
    }

    fn rules_path(&self) -> PathBuf {
        self.directory.join("movement_rules.ron")
    }
}

impl Drop for Bundle {
    fn drop(&mut self) {
        // Cleanup of a temporary directory; a failure leaves a stray directory only.
        drop(std::fs::remove_dir_all(&self.directory));
    }
}

/// G-11: an out-of-range value, a missing file and an unparsable file each fail loudly with the
/// path; the shipped file loads.
#[test]
fn g11_movement_rules_fail_loudly_with_the_path() -> TestResult {
    let bundle = Bundle::new("g11")?;
    let path = bundle.rules_path();
    let load = || RuntimeCatalogs::load_from_directory(&bundle.directory);
    load()?;
    let shipped = std::fs::read_to_string(&path)?;
    let edited = shipped.replace("look_ahead_milli: 3000", "look_ahead_milli: 0");
    assert_ne!(edited, shipped, "premise: the shipped look-ahead");
    std::fs::write(&path, edited)?;
    assert!(matches!(
        load(),
        Err(CatalogLoadError::Invalid { path: failed, source: SimCoreError::CatalogInvalidValue { .. } })
            if failed == path
    ));
    std::fs::write(&path, "(pursuit:")?;
    assert!(matches!(
        load(),
        Err(CatalogLoadError::Invalid { path: failed, source: SimCoreError::RonDeserializationError(_) })
            if failed == path
    ));
    std::fs::remove_file(&path)?;
    let error = load()
        .err()
        .ok_or("a missing movement_rules.ron must fail")?;
    assert!(
        matches!(&error, CatalogLoadError::Io { path: failed, source } if *failed == path && source.kind() == std::io::ErrorKind::NotFound)
    );
    assert!(error.to_string().contains("movement_rules.ron"));
    Ok(())
}

fn checked_tick(world: &mut SimWorld, commands: Vec<PlayerCommand>) -> TestResult {
    tick(world, commands);
    let diagnostics: Vec<_> = world.drain_diagnostics().collect();
    if diagnostics.is_empty() {
        Ok(())
    } else {
        Err(format!("tick {}: {diagnostics:?}", world.current_tick).into())
    }
}

/// The world of the Q0079 split: the shipped showcase with player 1's order before Amendment 5,
/// `AttackMoveToStart` towards player 0, built in memory (never under `assets/`).
fn g1_world() -> Result<SimWorld, Box<dyn std::error::Error>> {
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let mut manifest = ScenarioManifest::from_ron_str(&std::fs::read_to_string(
        assets.join("scenarios/showcase.ron"),
    )?)?;
    manifest.initial_orders = vec![
        InitialOrder::AttackMoveToCell {
            player_slot: 0,
            cell: (52, 52),
        },
        InitialOrder::AttackMoveToStart {
            player_slot: 1,
            target_player_slot: 0,
        },
    ];
    let document = MapFile::load(&assets.join(&manifest.map))?.decode()?;
    let loadouts = StartLoadoutCatalog::load(assets.join("catalog/start_loadouts.ron"))?;
    let catalogs = RuntimeCatalogs::load_from_directory(assets.join("catalog"))?;
    let mut world = build_world_with_catalogs(
        &document,
        &loadouts,
        &manifest.players,
        manifest.seed,
        catalogs.units,
        catalogs.upgrades,
    )?;
    apply_initial_orders(
        &mut world,
        &document,
        &manifest.players,
        &manifest.initial_orders,
    )?;
    Ok(world)
}

fn player_one_group(world: &SimWorld) -> Result<RouteGroup, Box<dyn std::error::Error>> {
    Ok(world
        .route_groups()
        .iter()
        .find(|g| g.player == PlayerId(1))
        .ok_or("player 1's army is one group")?
        .clone())
}

/// G-1 (Q0079's intent): with the old player 1 order, player 1's ten attackers form one group,
/// and every attacker that crosses y = 32 within 600 ticks crosses on one side.
#[test]
fn g1_the_q0079_split_closes() -> TestResult {
    let mut world = g1_world()?;
    let group = player_one_group(&world)?;
    assert_eq!(group.members.len(), 10);
    let line = SimScalar::from_num(32);
    let mut crossed: BTreeMap<EntityId, bool> = BTreeMap::new();
    let mut last: BTreeMap<EntityId, SimVec2> = group
        .members
        .iter()
        .filter_map(|&(id, _)| Some((id, world.entities.get(&id)?.position)))
        .collect();
    for _ in 0..600 {
        checked_tick(&mut world, Vec::new())?;
        for (&id, before) in &mut last {
            let Some(now) = world.entities.get(&id).map(|e| e.position) else {
                continue;
            };
            if before.y > line && now.y <= line {
                crossed.entry(id).or_insert(now.x > line);
            }
            *before = now;
        }
        if crossed.len() == group.members.len() {
            break;
        }
    }
    let sides: BTreeSet<bool> = crossed.values().copied().collect();
    assert!(sides.len() <= 1, "one side: {crossed:?}");
    Ok(())
}
