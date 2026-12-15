//! WP4 of plan `2026-12-15-swarm-playable` (D-8, Q0175 (a), Amendment 1): the burrowed Creep
//! Tumor analogue's footprint is walkable and not buildable, through the public tick API.
//!
//! # Responsibility
//! Proves P-9 on the shipped data, under each movement pipeline:
//! - While the tumor is a foundation (and until its burrow's `Stats` end, Q0227 U-63) a Zergling
//!   analogue ordered across its cell walks around it; on the tick the tumor settles burrowed its
//!   footprint opens, and the same order walks straight over the cell.
//! - For the tumor's whole life the owner may lay neither a structure nor a second tumor on its
//!   cell; an enemy who has seen the cell remembers it as unbuildable and, once it is open, not
//!   as blocked (Amendment 1): its route crosses the cell and its placement is refused, also
//!   after the cell falls out of its sight.
//! - When the tumor dies the cell is walkable and buildable ground again.
//!
//! # How it fits
//! Rows are chosen by their data (charter §3.3): the tumor is the one structure a unit lays, the
//! Queen analogue the unit that lays it, the hall a creep-spreading town hall of the same
//! faction, the walker the unit a larva morphs two of (the Zergling analogue), the enemy's
//! sentinel an unarmed flier and the probe structure the cheapest unlaid structure of the faction
//! that fits on creep. The pipeline is switched through the catalog's movement rules.
//!
//! # Invariants
//! - Behaviour is reached through `step` and `PlayerCommand`; setup may spawn or remove
//!   entities, never while a crossing is measured.
//! - Every step must leave no diagnostic.

#![allow(
    clippy::too_many_lines,
    reason = "one scenario per pipeline, read top to bottom; test code is exempt (charter §2.4)"
)]

use sim_core::catalog::{MovementPipeline, UnitArchetype};
use sim_core::SimWorld;
use sim_map::{CellFlags, CliffLevel, GameMap, MapCell};
use sim_types::{
    AbilityEffectSpec, EntityId, MoverType, PlaceStructureSpec, PlayerCommand, PlayerId, ShapeKind,
    SimScalar, SimVec2, SiteRefusal, Tick, TickBundle, UnitOrder, UnitTypeId,
};
use std::error::Error;

type TestResult = Result<(), Box<dyn Error>>;

const ME: PlayerId = PlayerId(0);
const ENEMY: PlayerId = PlayerId(1);
const SIDE: u32 = 64;
/// The minimum corner of the player's town hall: its creep reaches 13 cells from cell (6, 38).
const HALL_SITE: (u32, u32) = (4, 36);
/// Where the Queen analogue starts, on its hall's creep.
const QUEEN_SPOT: (i32, i32) = (10, 42);
/// The tumor's cell, on the hall's creep.
const TUMOR: (i32, i32) = (18, 38);
/// Where the enemy's sentinel hovers: 6 cells north of the tumor, within its sight.
const SENTINEL_SPOT: (i32, i32) = (18, 44);
/// How far west and east of the tumor's cell a crossing starts and ends, cells.
const REACH: i32 = 5;
/// Greatest ticks a crossing may take.
const CROSSING_TICKS: u32 = 240;

/// The centre of cell `(x, y)`.
fn centre((x, y): (i32, i32)) -> SimVec2 {
    SimVec2::from_i32(x, y) + SimVec2::new(SimScalar::HALF, SimScalar::HALF)
}

fn is_dome(arch: &UnitArchetype) -> bool {
    matches!(arch.shape, ShapeKind::BuildingDome { .. })
}

/// The rows the test needs, found by their data.
struct Rows {
    tumor: UnitTypeId,
    queen: UnitTypeId,
    queen_spawn: u8,
    spawn: PlaceStructureSpec,
    hall: UnitTypeId,
    walker: UnitTypeId,
    sentinel: UnitTypeId,
    probe: UnitTypeId,
}

impl Rows {
    fn of(world: &SimWorld) -> Result<Self, Box<dyn Error>> {
        let catalog = &world.catalog;
        let authored = || {
            catalog
                .archetypes()
                .filter(|arch| !catalog.factions().is_derived(arch.faction))
        };
        let lays = |placer: &UnitArchetype, laid: &UnitArchetype| {
            placer.abilities.iter().position(|ability| {
                matches!(&ability.effect, AbilityEffectSpec::PlaceStructure(spec) if spec.structure == laid.slug)
            })
        };
        let tumor = authored()
            .find(|laid| {
                laid.placed_by_ability
                    && authored().any(|placer| !is_dome(placer) && lays(placer, laid).is_some())
            })
            .ok_or("no structure is laid by a unit")?;
        let queen = authored()
            .find(|placer| !is_dome(placer) && lays(placer, tumor).is_some())
            .ok_or("no unit lays the tumor")?;
        let index = lays(queen, tumor).ok_or("the Queen analogue's spawn")?;
        let AbilityEffectSpec::PlaceStructure(spawn) = &queen.abilities[index].effect else {
            return Err("the spawn places a structure".into());
        };
        let hall = authored()
            .find(|arch| {
                arch.faction == tumor.faction
                    && !arch.placed_by_ability
                    && arch.capabilities.creep_source.is_some()
                    && arch.requires_structures.is_empty()
            })
            .ok_or("no town hall of the tumor's faction spreads creep")?;
        // The Zergling analogue: the unit a larva morphs two of (5.0.14 `MorphToZergling`).
        let walker = authored()
            .filter(|arch| arch.capabilities.larva_body.is_some())
            .flat_map(|larva| larva.capabilities.morphs.iter())
            .find(|morph| morph.count == 2)
            .and_then(|morph| catalog.get_by_slug(&morph.into))
            .ok_or("no larva morphs two of a unit")?;
        let sentinel = authored()
            .find(|arch| {
                !is_dome(arch)
                    && arch.default_locomotion().mover_type == MoverType::Air
                    && arch.default_locomotion().max_speed > SimScalar::ZERO
                    && arch.ground_weapon.is_none()
                    && arch.air_weapon.is_none()
                    && arch.sight_radius >= SimScalar::from_num(8)
            })
            .ok_or("no unarmed flier sees 8 cells")?;
        let probe = authored()
            .filter(|arch| {
                arch.faction == tumor.faction
                    && is_dome(arch)
                    && !arch.placed_by_ability
                    && arch.slug != hall.slug
                    && matches!(arch.shape, ShapeKind::BuildingDome { footprint_w, footprint_h, .. } if footprint_w <= 2 && footprint_h <= 2)
            })
            .min_by_key(|arch| (arch.mineral_cost, arch.unit_type_id))
            .ok_or("no small structure of the tumor's faction")?;
        Ok(Self {
            tumor: tumor.unit_type_id,
            queen: queen.unit_type_id,
            queen_spawn: u8::try_from(index)?,
            spawn: spawn.clone(),
            hall: hall.unit_type_id,
            walker: walker.unit_type_id,
            sentinel: sentinel.unit_type_id,
            probe: probe.unit_type_id,
        })
    }
}

/// One crossing's record.
#[derive(Debug)]
struct Crossing {
    /// Whether the walker's centre ever lay inside the tumor's cell.
    entered: bool,
    /// The walker's greatest distance from the cell row's centre line, world units.
    deviation: f32,
    /// Whether it ended within half a cell of its goal.
    arrived: bool,
}

struct Field {
    world: SimWorld,
    rows: Rows,
}

impl Field {
    /// A flat world on the shipped catalogs under `pipeline`, with the player's hall and Queen
    /// analogue and the enemy's sentinel, after one tick.
    fn new(pipeline: MovementPipeline) -> Result<Self, Box<dyn Error>> {
        let cells = vec![MapCell::default_ground(CliffLevel(0)); (SIDE * SIDE) as usize];
        let map = GameMap::from_cells(SIDE, SIDE, cells, Vec::new(), Vec::new())?;
        let mut world = sim_fixtures::try_world(map, 47)?;
        let rules = world.catalog.movement_rules();
        world
            .catalog
            .set_movement_rules(rules.with_contact(sim_core::catalog::ContactRules {
                pipeline,
                ..rules.contact()
            })?);
        let rows = Rows::of(&world)?;
        world.spawn_structure(rows.hall, ME, HALL_SITE.0, HALL_SITE.1)?;
        world.spawn_unit(rows.queen, ME, centre(QUEEN_SPOT))?;
        world.spawn_unit(rows.sentinel, ENEMY, centre(SENTINEL_SPOT))?;
        let mut field = Self { world, rows };
        field.steps(1);
        Ok(field)
    }

    fn step(&mut self, commands: Vec<PlayerCommand>) {
        let bundle = TickBundle {
            tick: Tick(self.world.current_tick),
            commands,
            state_checksum: None,
        };
        self.world.step(&bundle);
        assert_eq!(self.world.diagnostics(), []);
    }

    fn steps(&mut self, n: u32) {
        for _ in 0..n {
            self.step(Vec::new());
        }
    }

    /// The only living entity of `kind` owned by `owner`.
    fn one(&self, kind: UnitTypeId, owner: PlayerId) -> Option<EntityId> {
        let mut found = self
            .world
            .entities
            .values()
            .filter(|e| e.unit_type_id == kind && e.owner == owner && e.is_alive());
        let one = found.next().map(|e| e.id);
        assert!(found.next().is_none(), "one entity of the kind");
        one
    }

    /// Removes `id` (setup): its life goes to zero and the tick's reap takes it.
    fn remove(&mut self, id: EntityId) -> Result<(), Box<dyn Error>> {
        self.world
            .entities
            .get_mut(&id)
            .ok_or("the entity lives")?
            .hp = SimScalar::ZERO;
        self.steps(1);
        assert!(!self.world.entities.contains_key(&id), "reaped");
        Ok(())
    }

    /// The Queen analogue lays the tumor on its cell; returns it once its foundation stands, the
    /// Queen removed so nothing fights the enemy's sentinel.
    fn lay_tumor(&mut self) -> Result<EntityId, Box<dyn Error>> {
        let queen = self.one(self.rows.queen, ME).ok_or("the Queen analogue")?;
        self.step(vec![PlayerCommand {
            player_id: ME,
            entities: vec![queen],
            order: UnitOrder::CastAbility {
                ability_index: self.rows.queen_spawn,
                target_pos: Some(centre(TUMOR)),
                target_entity: None,
            },
            queue: false,
        }]);
        for _ in 0..400 {
            if let Some(tumor) = self.one(self.rows.tumor, ME) {
                self.remove(queen)?;
                return Ok(tumor);
            }
            self.steps(1);
        }
        Err("no tumor was laid".into())
    }

    /// Whether the tumor's footprint is open on the map.
    fn open(&self, tumor: EntityId) -> bool {
        self.world
            .map
            .structures()
            .get(&tumor)
            .is_some_and(|placed| placed.ground_open)
    }

    /// A walker of `owner` ordered from `REACH` cells west of the tumor's cell to `REACH` cells
    /// east of it along the cell's row, measured until it arrives or `CROSSING_TICKS` pass, then
    /// removed.
    fn cross(&mut self, owner: PlayerId) -> Result<Crossing, Box<dyn Error>> {
        let (from, to) = (
            centre((TUMOR.0 - REACH, TUMOR.1)),
            centre((TUMOR.0 + REACH, TUMOR.1)),
        );
        let walker = self.world.spawn_unit(self.rows.walker, owner, from)?;
        self.step(vec![PlayerCommand {
            player_id: owner,
            entities: vec![walker],
            order: UnitOrder::Move { target: to },
            queue: false,
        }]);
        let (cell_x, cell_y) = (f64::from(TUMOR.0), f64::from(TUMOR.1));
        let row = centre(TUMOR).y.to_f32();
        let mut crossing = Crossing {
            entered: false,
            deviation: 0.0,
            arrived: false,
        };
        for _ in 0..CROSSING_TICKS {
            let at = self.world.entities[&walker].position;
            let (x, y) = (f64::from(at.x.to_f32()), f64::from(at.y.to_f32()));
            crossing.entered |= x > cell_x && x < cell_x + 1.0 && y > cell_y && y < cell_y + 1.0;
            crossing.deviation = crossing.deviation.max((at.y.to_f32() - row).abs());
            if (at - to).length().to_f32() < 0.5 {
                crossing.arrived = true;
                break;
            }
            self.steps(1);
        }
        self.remove(walker)?;
        Ok(crossing)
    }

    /// Whether `viewer` may order the probe structure with its corner on the tumor's cell.
    fn structure_site(&self, viewer: PlayerId) -> Result<(), SiteRefusal> {
        let (x, y) = (u32::try_from(TUMOR.0), u32::try_from(TUMOR.1));
        let (Ok(x), Ok(y)) = (x, y) else {
            return Err(SiteRefusal::InvalidRequest);
        };
        self.world.preview_site(viewer, self.rows.probe, x, y)
    }

    /// Whether `viewer` may lay a tumor on the tumor's cell.
    fn tumor_site(&self, viewer: PlayerId) -> Result<(), SiteRefusal> {
        self.world
            .preview_placed_site(viewer, &self.rows.spawn, centre(TUMOR))
    }

    /// Whether the enemy remembers the tumor's cell as blocked, and as unbuildable.
    fn enemy_memory(&self) -> (bool, bool) {
        let index = usize::try_from(TUMOR.1 * i32::try_from(SIDE).unwrap_or(0) + TUMOR.0)
            .unwrap_or(usize::MAX);
        let read = |memory: &sim_types::PerPlayer<Vec<bool>>| {
            memory
                .get(ENEMY)
                .and_then(|cells| cells.get(index).copied())
                .unwrap_or(false)
        };
        (
            read(&self.world.known_blocked_cells),
            read(&self.world.known_unbuildable_cells),
        )
    }
}

/// P-9 under one pipeline (see the module doc).
fn walkable_not_buildable(pipeline: MovementPipeline) -> TestResult {
    let mut field = Field::new(pipeline)?;
    // The probe structure fits on the free cell beside the tumor's (the site rule itself).
    let free = (u32::try_from(TUMOR.0 - 3)?, u32::try_from(TUMOR.1)?);
    assert_eq!(
        field
            .world
            .preview_site(ME, field.rows.probe, free.0, free.1),
        Ok(()),
        "{pipeline:?}: the probe structure fits on the hall's creep"
    );
    assert_eq!(
        field.tumor_site(ME),
        Ok(()),
        "{pipeline:?}: the cell is free"
    );
    let tumor = field.lay_tumor()?;

    // The foundation blocks: a crossing walks around it, nothing is laid on it.
    assert!(!field.open(tumor));
    let around = field.cross(ME)?;
    assert!(
        around.arrived && !around.entered,
        "{pipeline:?}: detours around the foundation: {around:?}"
    );
    assert_eq!(field.structure_site(ME), Err(SiteRefusal::KnownStructure));
    assert_eq!(field.tumor_site(ME), Err(SiteRefusal::KnownStructure));
    assert_eq!(
        field.structure_site(ENEMY),
        Err(SiteRefusal::KnownStructure)
    );
    assert_eq!(
        field.enemy_memory(),
        (true, true),
        "{pipeline:?}: seen closed"
    );

    // The footprint opens on the tick the tumor settles burrowed (the Stats end, U-63).
    for _ in 0..600 {
        let settled = field.world.entities[&tumor].active_mode.is_some();
        assert_eq!(
            field.open(tumor),
            settled,
            "{pipeline:?}: opens with the stance"
        );
        if settled {
            break;
        }
        field.steps(1);
    }
    assert!(field.open(tumor), "{pipeline:?}: the tumor burrowed");
    let (x, y) = (u32::try_from(TUMOR.0)?, u32::try_from(TUMOR.1)?);
    let flags = field.world.map.cell(x, y)?.flags;
    assert!(flags.contains(CellFlags::GROUND_PATHABLE | CellFlags::OCCUPIED_BY_STRUCTURE));
    assert!(!flags.contains(CellFlags::BUILDABLE));
    field.steps(1);
    assert_eq!(
        field.enemy_memory(),
        (false, true),
        "{pipeline:?}: seen open: walkable, unbuildable"
    );

    let over = field.cross(ME)?;
    assert!(
        over.arrived && over.entered && over.deviation < 0.1,
        "{pipeline:?}: walks straight over the open footprint: {over:?}"
    );
    assert_eq!(field.structure_site(ME), Err(SiteRefusal::KnownStructure));
    assert_eq!(field.tumor_site(ME), Err(SiteRefusal::KnownStructure));

    // The enemy loses sight of the cell and keeps both memories (Amendment 1).
    let sentinel = field
        .one(field.rows.sentinel, ENEMY)
        .ok_or("the sentinel")?;
    field.remove(sentinel)?;
    field.steps(1);
    assert_eq!(
        field.enemy_memory(),
        (false, true),
        "{pipeline:?}: remembered"
    );
    assert_eq!(
        field.structure_site(ENEMY),
        Err(SiteRefusal::KnownStructure)
    );
    let enemy = field.cross(ENEMY)?;
    assert!(
        enemy.arrived && enemy.entered && enemy.deviation < 0.1,
        "{pipeline:?}: the enemy's known-map route crosses the open footprint: {enemy:?}"
    );

    // The tumor dies: the cell walks and builds again.
    field.remove(tumor)?;
    let flags = field.world.map.cell(x, y)?.flags;
    assert!(flags.contains(CellFlags::GROUND_PATHABLE | CellFlags::BUILDABLE));
    assert!(!flags.contains(CellFlags::OCCUPIED_BY_STRUCTURE));
    // The crossing also shows the player the bare cell, which its memory then forgets (a dead
    // structure out of sight is remembered as last seen, like any other).
    let again = field.cross(ME)?;
    assert!(
        again.arrived && again.entered && again.deviation < 0.1,
        "{pipeline:?}: walks over the bare cell: {again:?}"
    );
    assert_eq!(
        field.structure_site(ME),
        Ok(()),
        "{pipeline:?}: builds again"
    );
    assert_eq!(
        field.tumor_site(ME),
        Ok(()),
        "{pipeline:?}: a tumor fits again"
    );
    Ok(())
}

/// P-9 (plan `2026-12-15-swarm-playable` D-8, Amendment 1) under each movement pipeline.
#[test]
fn burrowed_tumor_is_walkable_not_buildable() -> TestResult {
    for pipeline in [
        MovementPipeline::Horizon,
        MovementPipeline::Solver,
        MovementPipeline::Legacy,
    ] {
        walkable_not_buildable(pipeline)?;
    }
    Ok(())
}
