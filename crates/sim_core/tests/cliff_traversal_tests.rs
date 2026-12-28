//! Cliff walkers and cliff jumpers through real catalog rows, full ticks and authored terrain
//! (plan `2026-12-10-cliff-walkers-and-jumpers` §7, P-3 to P-13, and the snapshot half of P-15).
//!
//! The walker and the jumper are found by their data (`capabilities.cliff_traversal`, with and
//! without a jump), never by name; a plain ground unit is any mobile ground row without a spec.
//! Worlds are built from small authored maps: two plateaus split by a straight cliff of one or
//! two levels, with a ramp at the west end, and an `UNPASSABLE_CLIFF` column.

use sim_core::catalog::RuntimeCatalogs;
use sim_core::movement::cliff_jump::{CliffJump, CliffJumpPhase};
use sim_core::transport::TransportAdmissionError;
use sim_core::{SimWorld, UnitCatalog, UpgradeCatalog};
use sim_map::{
    CellFlags, CliffLevel, GameMap, MapCell, PathRequestWithVision, RampDir, TerrainClass,
};
use sim_types::{
    EntityId, MoverType, PlayerCommand, PlayerId, ShapeKind, SimScalar, SimVec2, Tick, TickBundle,
    UnitOrder, UnitTypeId,
};

type TestResult = Result<(), Box<dyn std::error::Error>>;

/// The row at which the high plateau begins: cells with `y >= CLIFF_ROW` are high.
const CLIFF_ROW: u32 = 16;

fn point(x: f64, y: f64) -> SimVec2 {
    SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(y))
}

fn shipped() -> Result<UnitCatalog, Box<dyn std::error::Error>> {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/catalog");
    Ok(RuntimeCatalogs::load_from_directory(root)?.units)
}

/// The walker, the jumper and a plain mobile ground unit of the shipped catalog, by data.
struct Rows {
    walker: UnitTypeId,
    jumper: UnitTypeId,
    ground: UnitTypeId,
}

fn rows(catalog: &UnitCatalog) -> Result<Rows, Box<dyn std::error::Error>> {
    let with = |jump: bool| {
        catalog
            .archetypes()
            .find(|a| {
                a.capabilities
                    .cliff_traversal
                    .is_some_and(|spec| spec.jump.is_some() == jump)
            })
            .map(|a| a.unit_type_id)
    };
    let ground = catalog
        .archetypes()
        .find(|a| {
            a.default_locomotion.mover_type == MoverType::Ground
                && a.capabilities.cliff_traversal.is_none()
                && !matches!(a.shape, ShapeKind::BuildingDome { .. })
                && !a.is_immobile_by_default()
                && a.modes.is_empty()
        })
        .map(|a| a.unit_type_id);
    Ok(Rows {
        walker: with(false).ok_or("no cliff walker")?,
        jumper: with(true).ok_or("no cliff jumper")?,
        ground: ground.ok_or("no ground unit")?,
    })
}

/// A 32 × 32 map: level 0 below [`CLIFF_ROW`], level `high` from it, and, when `ramp`, a
/// three-cell-wide ramp north at `x` 3..6 on rows 13..16 joining the two.
fn cliff_map(high: u8, ramp: bool) -> Result<GameMap, Box<dyn std::error::Error>> {
    let mut map = GameMap::new(32, 32, MapCell::default_ground(CliffLevel(0)))?;
    for y in CLIFF_ROW..32 {
        for x in 0..32 {
            map.cell_mut(x, y)?.cliff_level = CliffLevel(high);
        }
    }
    if ramp {
        for y in 13..CLIFF_ROW {
            for x in 3..6 {
                let cell = map.cell_mut(x, y)?;
                cell.ramp = Some(RampDir::North);
                cell.flags = CellFlags::GROUND_PATHABLE | CellFlags::RAMP;
            }
        }
    }
    Ok(map)
}

/// A 32 × 32 map whose high side is two levels up east of `x = 10` and one level up west of it,
/// with the ramp of [`cliff_map`] onto level 1: a walker that steps one level reaches level 2
/// only by way of level 1.
fn stepped_map() -> Result<GameMap, Box<dyn std::error::Error>> {
    let mut map = cliff_map(1, true)?;
    for y in CLIFF_ROW..32 {
        for x in 10..32 {
            map.cell_mut(x, y)?.cliff_level = CliffLevel(2);
        }
    }
    Ok(map)
}

struct Fixture {
    world: SimWorld,
    rows: Rows,
}

impl Fixture {
    /// A world on `map` with the shipped catalog, every unit's weapons removed unless `armed`.
    fn new(map: GameMap, armed: bool) -> Result<Self, Box<dyn std::error::Error>> {
        let mut catalog = shipped()?;
        let rows = rows(&catalog)?;
        if !armed {
            for id in [rows.walker, rows.jumper, rows.ground] {
                let a = catalog.get_mut(id)?;
                a.weapon = None;
                a.ground_weapon = None;
                a.air_weapon = None;
            }
        }
        let mut world = SimWorld::with_catalogs(map, 45, catalog, UpgradeCatalog::default())?;
        world.vision_aware_pathfinding = false;
        Ok(Self { world, rows })
    }

    fn spawn(
        &mut self,
        kind: UnitTypeId,
        owner: u8,
        at: SimVec2,
    ) -> Result<EntityId, Box<dyn std::error::Error>> {
        Ok(self.world.spawn_unit(kind, PlayerId(owner), at)?)
    }

    fn order(&mut self, ids: Vec<EntityId>, order: UnitOrder) {
        let player = self.world.entities[&ids[0]].owner;
        self.world.step(&TickBundle {
            tick: Tick(self.world.current_tick),
            commands: vec![PlayerCommand {
                player_id: player,
                entities: ids,
                order,
                queue: false,
            }],
            state_checksum: None,
        });
    }

    fn step(&mut self) {
        self.world.step(&TickBundle {
            tick: Tick(self.world.current_tick),
            commands: vec![],
            state_checksum: None,
        });
        let diagnostics: Vec<_> = self.world.drain_diagnostics().collect();
        assert!(diagnostics.is_empty(), "{diagnostics:?}");
    }

    fn at(&self, id: EntityId) -> SimVec2 {
        self.world.entities[&id].position
    }

    fn jump(&self, id: EntityId) -> Option<CliffJump> {
        self.world.entities.get(&id).and_then(|e| e.cliff_jump)
    }

    fn terrain_radius(&self, id: EntityId) -> Result<SimScalar, Box<dyn std::error::Error>> {
        let entity = &self.world.entities[&id];
        let arch = self.world.catalog.get(entity.unit_type_id)?;
        Ok(entity.locomotion(arch).terrain_radius)
    }

    /// The jumper's jump spec, from its row.
    fn jump_spec(&self) -> Result<sim_types::CliffJumpSpec, Box<dyn std::error::Error>> {
        Ok(self
            .world
            .catalog
            .get(self.rows.jumper)?
            .capabilities
            .cliff_traversal
            .and_then(|spec| spec.jump)
            .ok_or("the jumper's jump")?)
    }
}

/// The shipped walker's or jumper's flight speed set to `speed` world units per tick, by data.
fn slow_flight(catalog: &mut UnitCatalog, jumper: UnitTypeId, speed: f64) -> TestResult {
    let spec = catalog
        .get_mut(jumper)?
        .capabilities
        .cliff_traversal
        .as_mut()
        .and_then(|spec| spec.jump.as_mut())
        .ok_or("the jumper's jump")?;
    spec.flight_speed = SimScalar::from_num(speed);
    Ok(())
}

/// Whether the disc of `radius` at `centre` stands across no cliff its `class` does not cross
/// (the trace invariant of P-9): of eight rim points at 0.9 of the radius, none that the centre
/// does not reach in `class` lies on a flat cell of another cliff level than the centre's. Ramp
/// side walls are not cliffs of this plan (B-352) and are not judged here.
fn stands_on_its_terrain(
    map: &GameMap,
    class: TerrainClass,
    centre: SimVec2,
    radius: SimScalar,
) -> bool {
    let flat_level = |p: SimVec2| {
        let (x, y) = map.world_to_cell(p).ok()?;
        let cell = map.cell(x, y).ok()?;
        cell.ramp.is_none().then_some(cell.cliff_level)
    };
    let Some(home) = flat_level(centre) else {
        return true;
    };
    let r = f64::from(radius.to_f32()) * 0.9;
    (0..8).all(|k| {
        let angle = f64::from(k) * std::f64::consts::FRAC_PI_4;
        let rim = centre + point(r * angle.cos(), r * angle.sin());
        map.ground_segment_is_connected_in(class, centre, rim, |_, _| true)
            || flat_level(rim).is_none_or(|level| level == home)
    })
}

/// The ticks a flight from `launch` to `land` takes at `speed` (the closed form of D-6).
fn flight_ticks(launch: SimVec2, land: SimVec2, speed: SimScalar) -> u32 {
    let gap = i128::from((land - launch).length().raw());
    let speed = i128::from(speed.raw());
    u32::try_from(((gap + speed - 1) / speed).max(1)).unwrap_or(u32::MAX)
}

/// P-3: a ground unit ordered across the one-level cliff takes the ramp and never stands across
/// the cliff. On the ground mesh there is a way and the straight line is none, with the cliff
/// classes' meshes beside it as with the ground mesh alone (a pathfinder of the ground class
/// only, as before the plan).
#[test]
fn a_ground_unit_takes_the_ramp() -> TestResult {
    let map = cliff_map(1, true)?;
    let mut f = Fixture::new(map.clone(), false)?;
    let start = point(20.5, 12.5);
    let goal = point(20.5, 20.5);
    let id = f.spawn(f.rows.ground, 0, start)?;
    let radius = f.terrain_radius(id)?;
    let request = PathRequestWithVision {
        start,
        goal,
        radius,
        vision: None,
        block_unexplored_ramps: false,
        known_structures: None,
        class: TerrainClass::GROUND,
    };
    let mut ground_only = sim_map::Pathfinder::new(&map);
    assert_eq!(ground_only.reaches(&map, &request), Ok(true));
    assert_eq!(f.world.pathfinder.reaches(&map, &request), Ok(true));
    assert!(!f
        .world
        .pathfinder
        .segment_is_passable(&map, &request, start, goal));
    f.order(vec![id], UnitOrder::Move { target: goal });
    assert_eq!(f.world.route_class(id), Some(TerrainClass::GROUND));
    assert_eq!(f.world.step_class(id), Some(TerrainClass::GROUND));
    let mut crossed = false;
    for _ in 0..400 {
        let pos = f.at(id);
        assert!(
            stands_on_its_terrain(&map, TerrainClass::GROUND, pos, radius),
            "{pos:?}"
        );
        if !crossed && pos.y >= SimScalar::from_num(CLIFF_ROW) {
            crossed = true;
            assert!(
                pos.x < SimScalar::from_num(6),
                "crossed off the ramp at {pos:?}"
            );
        }
        f.step();
    }
    assert!(crossed);
    assert!((f.at(id) - goal).length() < SimScalar::from_num(0.5));
    Ok(())
}

/// A move ends within this of its goal (`cleanroom::orders::TRAVEL_STOP`, 0.08), world units.
const ARRIVED: SimScalar = SimScalar::from_raw((1 << 32) / 12);

/// The ticks `kind` takes to walk from `start` to [`ARRIVED`] of `goal` on `map`.
fn walk_time(
    map: GameMap,
    pick: fn(&Rows) -> UnitTypeId,
    start: SimVec2,
    goal: SimVec2,
) -> Result<u32, Box<dyn std::error::Error>> {
    let mut f = Fixture::new(map, false)?;
    let id = f.spawn(pick(&f.rows), 0, start)?;
    f.order(vec![id], UnitOrder::Move { target: goal });
    for tick in 1..600 {
        if (f.at(id) - goal).length() < ARRIVED {
            return Ok(tick);
        }
        f.step();
    }
    Err("never arrived".into())
}

/// P-4: the walker crosses the one-level cliff straight, never off the line, in the time it takes to walk the same distance on flat ground (± 1 tick); across the
/// two-level cliff it takes the ramp (U-29); it never enters an `UNPASSABLE_CLIFF` cell.
#[test]
fn the_walker_steps_one_level_straight_and_takes_the_ramp_for_two() -> TestResult {
    let (start, goal) = (point(20.5, 12.5), point(20.5, 20.5));
    let mut f = Fixture::new(cliff_map(1, true)?, false)?;
    let id = f.spawn(f.rows.walker, 0, start)?;
    assert_eq!(f.world.route_class(id), Some(TerrainClass::with_step(1)));
    assert_eq!(f.world.step_class(id), Some(TerrainClass::with_step(1)));
    f.order(vec![id], UnitOrder::Move { target: goal });
    for _ in 0..200 {
        f.step();
        let off = (f.at(id).x - goal.x).abs();
        assert!(
            off < SimScalar::from_num(0.01),
            "off the line at {:?}",
            f.at(id)
        );
    }
    let flat = GameMap::new(32, 32, MapCell::default_ground(CliffLevel(0)))?;
    let over_cliff = walk_time(cliff_map(1, true)?, |r| r.walker, start, goal)?;
    let over_flat = walk_time(flat, |r| r.walker, start, goal)?;
    assert!(
        over_cliff.abs_diff(over_flat) <= 1,
        "{over_cliff} vs {over_flat}"
    );

    let map = stepped_map()?;
    let mut f = Fixture::new(map.clone(), false)?;
    let id = f.spawn(f.rows.walker, 0, start)?;
    f.order(vec![id], UnitOrder::Move { target: goal });
    let level = |p: SimVec2| -> Result<u8, Box<dyn std::error::Error>> {
        let (x, y) = map.world_to_cell(p)?;
        Ok(map.cell(x, y)?.cliff_level.0)
    };
    let mut was = level(f.at(id))?;
    for _ in 0..600 {
        f.step();
        let now = level(f.at(id))?;
        assert!(
            now.abs_diff(was) <= 1,
            "stepped from level {was} to {now} at {:?}",
            f.at(id)
        );
        was = now;
    }
    assert!(
        (f.at(id) - goal).length() < ARRIVED,
        "it went round by level 1"
    );

    let mut map = GameMap::new(32, 32, MapCell::default_ground(CliffLevel(0)))?;
    for y in 0..32 {
        map.cell_mut(12, y)?.flags = CellFlags::UNPASSABLE_CLIFF;
    }
    let mut f = Fixture::new(map, false)?;
    let id = f.spawn(f.rows.walker, 0, point(10.5, 10.5))?;
    f.order(
        vec![id],
        UnitOrder::Move {
            target: point(14.5, 10.5),
        },
    );
    for _ in 0..120 {
        assert!(f.at(id).x < SimScalar::from_num(12));
        f.step();
    }
    Ok(())
}

/// P-5: a walker attack-moving to the high ground climbs and fires at an enemy there, and its
/// collision class, which meets no ground class, leaves a ground unit standing on its way
/// where it was, on both levels.
#[test]
fn the_walker_climbs_and_fights_and_passes_ground_bodies() -> TestResult {
    let mut f = Fixture::new(cliff_map(1, true)?, true)?;
    let walker = f.spawn(f.rows.walker, 0, point(20.5, 10.5))?;
    let enemy = f.spawn(f.rows.ground, 1, point(20.5, 24.5))?;
    f.world
        .entities
        .get_mut(&enemy)
        .ok_or("enemy")?
        .issue_order(UnitOrder::HoldPosition, false)?;
    let low = f.spawn(f.rows.ground, 0, point(20.5, 13.0))?;
    let high = f.spawn(f.rows.ground, 0, point(20.5, 17.5))?;
    let (walker_class, ground_class) = (
        f.world.collision_class(walker).ok_or("class")?,
        f.world.collision_class(low).ok_or("class")?,
    );
    assert!(
        !walker_class.touches(ground_class),
        "the plan's premise: the classes do not meet"
    );
    let (low_at, high_at) = (f.at(low), f.at(high));
    let full = f.world.entities[&enemy].hp;
    f.order(
        vec![walker],
        UnitOrder::AttackMove {
            target: point(20.5, 26.5),
        },
    );
    let mut hit = false;
    for _ in 0..300 {
        f.step();
        if f.world.entities.get(&enemy).is_none_or(|e| e.hp != full) {
            hit = true;
            break;
        }
    }
    assert!(hit, "the walker fired at the enemy on the high ground");
    assert!(
        f.at(walker).y >= SimScalar::from_num(CLIFF_ROW),
        "it climbed first"
    );
    assert_eq!(
        (f.at(low), f.at(high)),
        (low_at, high_at),
        "no ground body was pushed"
    );
    Ok(())
}

/// The record of a jump: the positions after every step, the jump after every step.
struct Track {
    positions: Vec<SimVec2>,
    jumps: Vec<Option<CliffJump>>,
}

fn track(f: &mut Fixture, id: EntityId, ticks: usize) -> Track {
    let mut out = Track {
        positions: vec![f.at(id)],
        jumps: vec![f.jump(id)],
    };
    for _ in 0..ticks {
        f.step();
        out.positions.push(f.at(id));
        out.jumps.push(f.jump(id));
    }
    out
}

/// Checks one crossing of the jumper in `track` against D-5, D-6 and C-1's closed form; the
/// edge lies at `y = CLIFF_ROW`, the jump goes `up` or down, `radius` is the terrain radius.
/// Returns the index of the step after which the jump began.
fn assert_closed_form(
    t: &Track,
    spec: &sim_types::CliffJumpSpec,
    up: bool,
    radius: SimScalar,
) -> Result<usize, Box<dyn std::error::Error>> {
    let edge = SimScalar::from_num(CLIFF_ROW);
    let gap = |p: SimVec2| if up { edge - p.y } else { p.y - edge };
    let begun = t.jumps.iter().position(Option::is_some).ok_or("no jump")?;
    let launch = t.positions[begun - 1];
    assert_eq!(t.positions[begun], launch, "pre-launch holds");
    assert!(
        gap(launch) <= spec.initiate_range(up),
        "launched within range"
    );
    assert!(
        gap(t.positions[begun - 2]) > spec.initiate_range(up),
        "at the first tick in range"
    );
    let beyond = spec
        .land_adjustment(up)
        .max(radius + sim_map::CORNER_SAFETY_MARGIN);
    let land_y = if up { edge + beyond } else { edge - beyond };
    let first = t.jumps[begun].ok_or("jump")?;
    assert!(
        (first.land - SimVec2::new(launch.x, land_y)).length() < SimScalar::from_num(1e-5),
        "landing at {:?}",
        first.land
    );
    let flight = flight_ticks(launch, first.land, spec.flight_speed);
    assert_eq!(first.phase, CliffJumpPhase::Flight);
    assert_eq!(first.ticks_left, flight);
    let landed = begun + usize::try_from(flight)?;
    assert_eq!(
        t.positions[landed], first.land,
        "the last flight tick lands exactly"
    );
    assert_eq!(
        t.jumps[landed].map(|j| j.phase),
        Some(CliffJumpPhase::PostLand)
    );
    assert_eq!(t.positions[landed + 1], first.land, "post-land holds");
    assert_eq!(
        t.jumps[landed + 1].map(|j| j.phase),
        Some(CliffJumpPhase::MoveOut)
    );
    assert_eq!(t.jumps[landed + 2], None);
    assert_ne!(t.positions[landed + 2], first.land, "it moves on");
    for (index, (pos, jump)) in t.positions.iter().zip(&t.jumps).enumerate() {
        let flying = jump.is_some_and(|j| j.phase == CliffJumpPhase::Flight) && index > begun;
        if !flying {
            assert!(
                (pos.y - edge).abs() >= radius,
                "across the edge outside flight at {pos:?}"
            );
        }
    }
    Ok(begun)
}

/// P-6: the jumper ordered up the one-level cliff launches at the first tick within 1.5 of the
/// edge, holds one tick, flies `ceil(|q − p| / 0.392)` ticks, holds one, and moves on.
#[test]
fn the_jumper_jumps_up_by_the_closed_form() -> TestResult {
    let mut f = Fixture::new(cliff_map(1, true)?, false)?;
    let id = f.spawn(f.rows.jumper, 0, point(20.5, 10.5))?;
    assert_eq!(f.world.route_class(id), Some(TerrainClass::with_step(2)));
    assert_eq!(f.world.step_class(id), Some(TerrainClass::GROUND));
    let (spec, radius) = (f.jump_spec()?, f.terrain_radius(id)?);
    f.order(
        vec![id],
        UnitOrder::Move {
            target: point(20.5, 22.5),
        },
    );
    let t = track(&mut f, id, 120);
    assert_closed_form(&t, &spec, true, radius)?;
    assert!((f.at(id) - point(20.5, 22.5)).length() < ARRIVED);
    Ok(())
}

/// P-7: down at 0.5; the two-level cliff by one jump (step 2); no jump down three levels; no
/// landing in a structure (it crosses beside it).
#[test]
fn the_jumper_jumps_down_and_two_levels_but_not_three_or_into_a_structure() -> TestResult {
    let mut f = Fixture::new(cliff_map(1, true)?, false)?;
    let id = f.spawn(f.rows.jumper, 0, point(20.5, 21.5))?;
    let (spec, radius) = (f.jump_spec()?, f.terrain_radius(id)?);
    f.order(
        vec![id],
        UnitOrder::Move {
            target: point(20.5, 9.5),
        },
    );
    let t = track(&mut f, id, 120);
    assert_closed_form(&t, &spec, false, radius)?;

    let mut f = Fixture::new(cliff_map(2, false)?, false)?;
    let id = f.spawn(f.rows.jumper, 0, point(20.5, 10.5))?;
    f.order(
        vec![id],
        UnitOrder::Move {
            target: point(20.5, 22.5),
        },
    );
    let t = track(&mut f, id, 120);
    let begun = assert_closed_form(&t, &spec, true, radius)?;
    assert_eq!(
        t.jumps
            .iter()
            .skip(begun)
            .filter(|j| j.is_some_and(|j| j.phase == CliffJumpPhase::PostLand))
            .count(),
        1,
        "one jump"
    );

    let mut f = Fixture::new(cliff_map(3, false)?, false)?;
    let id = f.spawn(f.rows.jumper, 0, point(20.5, 10.5))?;
    f.order(
        vec![id],
        UnitOrder::Move {
            target: point(20.5, 22.5),
        },
    );
    for _ in 0..200 {
        assert!(f.jump(id).is_none(), "no jump of three levels");
        assert!(f.at(id).y < SimScalar::from_num(CLIFF_ROW));
        f.step();
    }

    let mut f = Fixture::new(cliff_map(1, false)?, false)?;
    let structure = f
        .world
        .catalog
        .archetypes()
        .find(|a| {
            matches!(
                a.shape,
                ShapeKind::BuildingDome {
                    footprint_w: 3,
                    footprint_h: 3,
                    ..
                }
            )
        })
        .map(|a| a.unit_type_id)
        .ok_or("a 3 × 3 structure")?;
    let building = f.world.spawn_structure(structure, PlayerId(0), 19, 16)?;
    let shape = f
        .world
        .map
        .structures()
        .get(&building)
        .ok_or("the placed structure")?
        .clone();
    let id = f.spawn(f.rows.jumper, 0, point(20.5, 10.5))?;
    f.order(
        vec![id],
        UnitOrder::Move {
            target: point(20.5, 24.5),
        },
    );
    // The contact rule's tolerance lets a disc graze a footprint; 0.95 of it never meets one.
    let inside = radius * SimScalar::from_num(0.95);
    let footprint = |p: SimVec2| shape.capsule_meets(p, p, inside);
    for _ in 0..300 {
        assert!(
            !footprint(f.at(id)),
            "stood in the structure at {:?}",
            f.at(id)
        );
        if let Some(jump) = f.jump(id) {
            assert!(
                !footprint(jump.land),
                "landing in the structure at {:?}",
                jump.land
            );
        }
        f.step();
    }
    assert!((f.at(id) - point(20.5, 24.5)).length() < SimScalar::from_num(0.5));
    Ok(())
}

/// Steps `f` until `id`'s jump is in flight, at most 200 ticks.
fn until_flying(f: &mut Fixture, id: EntityId) -> TestResult {
    for _ in 0..200 {
        if f.jump(id)
            .is_some_and(|j| j.phase == CliffJumpPhase::Flight)
        {
            return Ok(());
        }
        f.step();
    }
    Err("never flew".into())
}

/// A world with a slow flight (0.05 a tick, by data) and the jumper ordered up the cliff.
fn slow_world(armed: bool) -> Result<(Fixture, EntityId), Box<dyn std::error::Error>> {
    let mut f = Fixture::new(cliff_map(1, true)?, armed)?;
    let jumper = f.rows.jumper;
    slow_flight(&mut f.world.catalog, jumper, 0.05)?;
    let id = f.spawn(jumper, 0, point(20.5, 10.5))?;
    f.order(
        vec![id],
        UnitOrder::Move {
            target: point(20.5, 22.5),
        },
    );
    Ok((f, id))
}

/// P-15 (D-9): over a real jump up the one-level cliff (slow flight, by data), every published
/// record of the jumper carries its jump's view while it jumps and none after; in flight it plays
/// its Walk clip, its progress rises from launch to landing, and its height follows the arc from
/// the low ground to the high ground, peaking above the high side, while `ground_z` stays the
/// terrain under it. Outside the flight it is drawn on its terrain.
#[test]
fn the_snapshot_draws_a_jump_on_its_arc() -> TestResult {
    let (mut f, id) = slow_world(false)?;
    let spec = f.jump_spec()?;
    let mut flight = Vec::new();
    let mut jumped = false;
    for _ in 0..400 {
        f.step();
        let snapshot = f.world.build_render_snapshot();
        let bubble = snapshot
            .bubbles
            .iter()
            .find(|bubble| bubble.entity_id == id)
            .ok_or("the jumper is published")?;
        let terrain = f.world.map.terrain_altitude_at(f.at(id));
        assert_eq!(bubble.cliff_jump.is_some(), f.jump(id).is_some());
        assert!(
            (bubble.ground_z - terrain).abs() < 1e-6,
            "the shadow stays down"
        );
        match bubble.cliff_jump {
            Some(view) if view.phase == sim_types::CliffJumpPhaseView::Flight => {
                assert_eq!(bubble.anim_state, sim_types::AnimState::Walk);
                flight.push((view.progress, bubble.world_pos[2]));
            }
            Some(_) => {
                jumped = true;
                assert!((bubble.world_pos[2] - terrain).abs() < 1e-6, "{bubble:?}");
            }
            None => assert!((bubble.world_pos[2] - terrain).abs() < 1e-6, "{bubble:?}"),
        }
        if jumped && f.jump(id).is_none() {
            break;
        }
    }
    assert!(
        flight.len() >= 10,
        "a slow flight lasts many ticks: {flight:?}"
    );
    assert!(
        flight.windows(2).all(|pair| pair[1].0 > pair[0].0),
        "progress rises"
    );
    let low = f.world.map.terrain_altitude_at(point(20.5, 10.5));
    let high = f.world.map.terrain_altitude_at(point(20.5, 22.5));
    assert!(high > low, "premise: the cliff rises");
    let peak = flight.iter().map(|&(_, z)| z).fold(f32::MIN, f32::max);
    assert!(
        peak > high && peak <= high + spec.apex_clearance.to_f32() + 1e-4,
        "peak {peak}"
    );
    let last = flight.last().ok_or("flight")?;
    let rise = (last.1 - high).abs();
    assert!(
        rise <= spec.apex_clearance.to_f32(),
        "it comes down to the high side: {last:?}"
    );
    Ok(())
}

/// P-8 (D-6, U-30 to U-32): in flight the jumper is hit by a ranged attack at its position,
/// does not acquire or fire though an enemy stands in range, flies the straight line whatever
/// stands under it; an order given mid-flight, a Stop included, takes effect after the
/// post-land pause, which it reaches at the landing point.
#[test]
fn a_flying_jumper_is_hit_but_does_not_fight_and_orders_wait_for_the_landing() -> TestResult {
    let (mut f, id) = slow_world(true)?;
    let ranged = f
        .world
        .catalog
        .archetypes()
        .find(|a| {
            a.default_locomotion.mover_type == MoverType::Ground
                && !a.is_immobile_by_default()
                && a.modes.is_empty()
                && a.weapon_against(MoverType::CliffJumper, None)
                    .is_some_and(|w| w.max_range >= SimScalar::from_num(4) && w.splash.is_none())
        })
        .map(|a| a.unit_type_id)
        .ok_or("a ranged ground attacker")?;
    let attacker = f.spawn(ranged, 1, point(20.5, 19.5))?;
    // A body on Hold Position under the flight line: it never moves, so a flight that kept to
    // its line met it without contact.
    let bystander = f.spawn(f.rows.ground, 0, point(20.7, 15.4))?;
    f.world
        .entities
        .get_mut(&bystander)
        .ok_or("bystander")?
        .issue_order(UnitOrder::HoldPosition, false)?;
    until_flying(&mut f, id)?;
    let bystander_at = f.at(bystander);
    let full = f.world.entities[&id].hp;
    f.order(
        vec![attacker],
        UnitOrder::AttackTarget {
            target: id,
            origin: sim_types::AttackOrigin::Explicit,
        },
    );
    let jump = f.jump(id).ok_or("jump")?;
    let speed = f.jump_spec()?.flight_speed;
    f.order(vec![id], UnitOrder::Stop);
    let mut hit = false;
    let total = flight_ticks(jump.launch, jump.land, speed);
    while f
        .jump(id)
        .is_some_and(|j| j.phase == CliffJumpPhase::Flight)
    {
        let entity = &f.world.entities[&id];
        hit |= entity.hp < full;
        assert!(
            matches!(
                entity.weapon_phase,
                sim_core::entity::WeaponPhase::Ready | sim_core::entity::WeaponPhase::Cooldown
            ),
            "no swing in flight"
        );
        let flown = total - f.jump(id).map_or(0, |j| j.ticks_left);
        let along = (speed * SimScalar::from_num(flown)).min((jump.land - jump.launch).length());
        let expected = jump.launch + (jump.land - jump.launch).normalize()? * along;
        assert!(
            (entity.position - expected).length() < SimScalar::from_num(0.001),
            "off the line at {:?}",
            entity.position
        );
        f.step();
    }
    assert!(hit, "the ranged attack hit the jumper in flight");
    assert_eq!(f.at(id), jump.land);
    assert_eq!(f.jump(id).map(|j| j.phase), Some(CliffJumpPhase::PostLand));
    assert_eq!(f.at(bystander), bystander_at, "the flight pushed nobody");
    f.step();
    f.step();
    assert_eq!(
        f.at(id),
        jump.land,
        "the Stop holds it at the landing point"
    );

    let (mut f, id) = slow_world(false)?;
    until_flying(&mut f, id)?;
    let jump = f.jump(id).ok_or("jump")?;
    let elsewhere = point(28.5, 24.5);
    f.order(vec![id], UnitOrder::Move { target: elsewhere });
    while f.jump(id).is_some_and(|j| j.is_airborne()) {
        f.step();
    }
    assert_eq!(f.at(id), jump.land, "the new order waited for the landing");
    for _ in 0..200 {
        f.step();
    }
    assert!(
        (f.at(id) - elsewhere).length() < ARRIVED,
        "then it was obeyed"
    );
    Ok(())
}

/// P-8 with Amendment 1 C-4: a transport refuses a flying jumper with `InCliffJump`; a unit
/// killed in flight stays where it died.
#[test]
fn a_flying_jumper_is_not_loaded_and_dies_where_it_flies() -> TestResult {
    let (mut f, id) = slow_world(false)?;
    let carrier_kind = f
        .world
        .catalog
        .archetypes()
        .find(|a| {
            a.capabilities.transport.is_some() && !matches!(a.shape, ShapeKind::BuildingDome { .. })
        })
        .map(|a| a.unit_type_id)
        .ok_or("a mobile transport")?;
    let carrier = f.spawn(carrier_kind, 0, point(24.5, 12.5))?;
    until_flying(&mut f, id)?;
    f.step();
    assert_eq!(
        f.world.try_load_unit_into_transport(id, carrier),
        Err(TransportAdmissionError::InCliffJump(id))
    );
    let died_at = f.at(id);
    f.world.entities.get_mut(&id).ok_or("jumper")?.hp = SimScalar::ZERO;
    f.world.step(&TickBundle {
        tick: Tick(f.world.current_tick),
        commands: vec![],
        state_checksum: None,
    });
    if let Some(dead) = f.world.entities.get(&id) {
        assert_eq!(dead.position, died_at, "a dead jumper flies no further");
    }
    Ok(())
}

/// P-8 with Amendment 1 C-4: Abduct cast on a flying jumper ends its jump where it is and pulls
/// it as any unit. The caster is found by its ability's name (`Abduct`).
#[test]
fn abduct_ends_a_jump_and_pulls_the_jumper() -> TestResult {
    let (mut f, id) = slow_world(false)?;
    let (caster_kind, index) = f
        .world
        .catalog
        .archetypes()
        .find_map(|a| {
            let index = a
                .abilities
                .iter()
                .position(|ability| ability.name == "Abduct")?;
            Some((a.unit_type_id, u8::try_from(index).ok()?))
        })
        .ok_or("an Abduct caster")?;
    let caster = f.spawn(caster_kind, 1, point(26.5, 20.5))?;
    f.world.entities.get_mut(&caster).ok_or("caster")?.energy = SimScalar::from_num(200);
    until_flying(&mut f, id)?;
    assert!(
        f.world.execute_ability(caster, index, None, Some(id)),
        "Abduct admitted"
    );
    let mut ended = false;
    for _ in 0..60 {
        f.step();
        let entity = &f.world.entities[&id];
        if entity.displacement.is_some() {
            assert_eq!(entity.cliff_jump, None, "the pull ended the jump");
            ended = true;
            break;
        }
    }
    assert!(ended, "the jumper was pulled");
    Ok(())
}

/// The units a random crowd of seed `seed` is made of, where, and where each is sent.
fn random_crowd(
    f: &mut Fixture,
    seed: u64,
) -> Result<Vec<(EntityId, SimVec2)>, Box<dyn std::error::Error>> {
    use rand::{Rng, SeedableRng};
    let mut rng = rand_chacha::ChaCha8Rng::seed_from_u64(seed);
    let kinds = [f.rows.walker, f.rows.jumper, f.rows.ground];
    let mut sent = Vec::new();
    for _ in 0..rng.gen_range::<u32, _>(4..10) {
        let kind = kinds[usize::try_from(rng.gen_range::<u32, _>(0..3))?];
        let low = rng.gen_bool(0.5);
        let y = |rng: &mut rand_chacha::ChaCha8Rng, low: bool| {
            if low {
                rng.gen_range::<f64, _>(2.0..14.0)
            } else {
                rng.gen_range::<f64, _>(18.0..30.0)
            }
        };
        let from = point(rng.gen_range::<f64, _>(2.0..30.0), y(&mut rng, low));
        let to = point(rng.gen_range::<f64, _>(2.0..30.0), y(&mut rng, !low));
        let Ok(id) = f.world.spawn_unit(kind, PlayerId(0), from) else {
            continue;
        };
        let class = f.world.step_class(id).ok_or("a ground body")?;
        if !stands_on_its_terrain(&f.world.map, class, f.at(id), f.terrain_radius(id)?) {
            // A spawn half inside a wall is no movement fault: the unit stays, unchecked.
            continue;
        }
        sent.push((id, to));
    }
    Ok(sent)
}

/// P-9 (S-C5): over random crowds of walkers, jumpers and ground units sent across the cliff
/// (seeds 1–200, the development range), no ground-class body ever stands across a cliff and no
/// jumper does outside its flight; a walker stands only where its class connects.
#[test]
fn no_body_ever_stands_across_a_cliff_its_class_does_not_cross() -> TestResult {
    for seed in 1..=200_u64 {
        let high = if seed % 2 == 0 { 1 } else { 2 };
        let map = cliff_map(high, seed % 3 != 0)?;
        let mut f = Fixture::new(map.clone(), false)?;
        let sent = random_crowd(&mut f, seed)?;
        for &(id, to) in &sent {
            f.order(vec![id], UnitOrder::Move { target: to });
        }
        for _ in 0..90 {
            for &(id, _) in &sent {
                let Some(class) = f.world.step_class(id) else {
                    continue;
                };
                if f.jump(id)
                    .is_some_and(|j| j.phase == CliffJumpPhase::Flight)
                {
                    continue;
                }
                let (pos, radius) = (f.at(id), f.terrain_radius(id)?);
                assert!(
                    stands_on_its_terrain(&map, class, pos, radius),
                    "seed {seed}: {id:?} of class {class:?} across a cliff at {pos:?}"
                );
            }
            f.step();
        }
    }
    Ok(())
}

/// P-10: a mixed selection of the walker and ground units ordered across the cliff: the ground
/// units form a route group and take the ramp; the walker is no member and steps straight.
#[test]
fn a_mixed_selection_splits_by_route_class() -> TestResult {
    let mut f = Fixture::new(cliff_map(1, true)?, false)?;
    let walker = f.spawn(f.rows.walker, 0, point(20.5, 11.5))?;
    let ground: Vec<EntityId> = [18.5, 19.5, 21.5]
        .into_iter()
        .map(|x| f.spawn(f.rows.ground, 0, point(x, 10.5)))
        .collect::<Result<_, _>>()?;
    let mut all = ground.clone();
    all.push(walker);
    f.order(
        all,
        UnitOrder::Move {
            target: point(20.5, 22.5),
        },
    );
    let groups = f.world.route_groups();
    assert_eq!(groups.len(), 1);
    let members: Vec<EntityId> = groups[0].members.iter().map(|(id, _)| *id).collect();
    assert_eq!(members, ground);
    let mut crossed = vec![None; ground.len() + 1];
    for _ in 0..500 {
        for (slot, &id) in ground.iter().chain([&walker]).enumerate() {
            if crossed[slot].is_none() && f.at(id).y >= SimScalar::from_num(CLIFF_ROW) {
                crossed[slot] = Some(f.at(id).x);
            }
        }
        f.step();
    }
    for (slot, x) in crossed.iter().enumerate() {
        let x = x.ok_or("every unit crossed")?;
        if slot < ground.len() {
            assert!(
                x < SimScalar::from_num(6),
                "a ground unit crossed off the ramp at x {x}"
            );
        } else {
            assert!(
                x > SimScalar::from_num(18),
                "the walker stepped straight up"
            );
        }
    }
    Ok(())
}

/// P-11: rotations 0, 1 and 7 of the movement order give identical checksums, tick by tick, on
/// a world where the walker, the jumper (slow and fast) and ground units cross the cliff.
#[test]
fn movement_order_rotations_agree_on_cliff_crossings() -> TestResult {
    let run = |rotation: u32| -> Result<Vec<u64>, Box<dyn std::error::Error>> {
        let mut f = Fixture::new(cliff_map(1, true)?, true)?;
        let ids = [
            f.spawn(f.rows.walker, 0, point(20.5, 11.5))?,
            f.spawn(f.rows.jumper, 0, point(22.5, 10.5))?,
            f.spawn(f.rows.jumper, 0, point(24.5, 21.5))?,
            f.spawn(f.rows.ground, 0, point(18.5, 10.5))?,
            f.spawn(f.rows.ground, 1, point(20.5, 24.5))?,
        ];
        f.world.set_movement_order_rotation(rotation);
        f.order(
            ids[..4].to_vec(),
            UnitOrder::AttackMove {
                target: point(20.5, 24.5),
            },
        );
        f.order(
            vec![ids[4]],
            UnitOrder::AttackMove {
                target: point(20.5, 8.5),
            },
        );
        let mut sums = Vec::new();
        for _ in 0..240 {
            f.step();
            sums.push(f.world.compute_checksum());
        }
        Ok(sums)
    };
    let shipped = run(0)?;
    assert_eq!(run(1)?, shipped);
    assert_eq!(run(7)?, shipped);
    Ok(())
}
