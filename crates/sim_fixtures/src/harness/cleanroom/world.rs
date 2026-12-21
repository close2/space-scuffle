//! The world of a clean-room scene: its map, obstacles, catalog and units.
//!
//! # Responsibility
//! [`build_world`] turns a [`Scene`] into a [`SimWorld`] under a run's movement rules: open
//! ground of the scene's size; each wall on whole cells as blocked map cells, and each wall with
//! an edge inside a cell, each round rock and each structure as a structure entity whose pathing
//! shape is the exact outline on the quarter-cell lattice (`sim_map::footprint`); a scratch
//! catalog of the scene's test types ([`super::types`]) and obstacle rows; and the units in the
//! scene's order, so entity ids follow the prototype's unit ids. [`place_structure`] drops a
//! structure later in the play (`t_drop`).
//!
//! # How it fits
//! The runner ([`super::run`]) calls it once per scene. Obstacle structures need an owner with a
//! player slot (the simulation refuses `PlayerId::NEUTRAL` for an entity): walls, rocks and a
//! structure every player knows belong to player 0, whose units only walk past them; a structure
//! player 0 learns by sight (`fog`) belongs to player 1, as the prototype's `knownTo: [1]`. Walls
//! are terrain in the prototype, known from the start, so their cells are written into every
//! playing player's `known_blocked_cells` at once; so are a known structure's when it is placed.
//!
//! # Invariants
//! - The map and catalog are a function of the scene; the world's seed is fixed
//!   ([`WORLD_SEED`]), so a scene plays the same every time.
//! - A placed outline lies in its footprint cells and runs counter-clockwise with axis or
//!   diagonal edges (the footprint module's contract); a placement the map refuses is an error,
//!   never skipped.

use super::scenes::{QuarterRect, Rock, Scene, SceneStructure, QUARTERS, Q_SHIFT};
use super::types::TypeTable;
use crate::harness::{HarnessError, RunOptions};
use sim_core::{SimWorld, UnitCatalog};
use sim_map::{CellFlags, CliffLevel, GameMap, MapCell};
use sim_types::{
    EntityId, FootprintShape, PlayerId, QuarterOutline, ShapeKind, SimScalar, SimVec2, UnitTypeId,
};

/// The world seed of every clean-room scene.
pub const WORLD_SEED: u64 = 20_261_220;

/// Players whose knowledge of terrain structures is written at once.
const PLAYERS: [u8; 2] = [0, 1];

/// One obstacle structure of a scene: its footprint cells and outline.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Obstacle {
    /// Bottom-left footprint cell.
    pub cell: (u32, u32),
    /// Footprint size in cells.
    pub size: (u8, u8),
    /// Outline vertices, quarter cells from the footprint's centre, counter-clockwise.
    pub outline: QuarterOutline,
    /// Owner.
    pub owner: u8,
    /// Whether every player knows it when placed.
    pub known: bool,
}

/// A built scene world: the world, the scene units' ids in scene order, and the catalog type of
/// each obstacle still to be placed (`t_drop`'s structure), by scene structure index.
pub struct SceneWorld {
    /// The world.
    pub world: SimWorld,
    /// The ids of [`Scene::units`], in order.
    pub ids: Vec<EntityId>,
    /// For each [`Scene::structures`] entry, its catalog type and obstacle.
    pub structures: Vec<(UnitTypeId, Obstacle)>,
}

/// The obstacle of a quarter-cell rectangle: its cell hull as footprint, the rectangle as outline.
///
/// # Errors
/// [`HarnessError::Scene`] when the hull is wider than a footprint can be (255 cells).
pub fn rect_obstacle(rect: QuarterRect, owner: u8, known: bool) -> Result<Obstacle, HarnessError> {
    let (cx0, cy0) = (rect.x0.div_euclid(QUARTERS), rect.y0.div_euclid(QUARTERS));
    let (cx1, cy1) = (
        (rect.x1 + QUARTERS - 1).div_euclid(QUARTERS),
        (rect.y1 + QUARTERS - 1).div_euclid(QUARTERS),
    );
    let too_big = HarnessError::Scene("an obstacle is wider than a footprint");
    let w = u8::try_from(cx1 - cx0).map_err(|_| too_big)?;
    let h = u8::try_from(cy1 - cy0)
        .map_err(|_| HarnessError::Scene("an obstacle is taller than a footprint"))?;
    let (mx, my) = (2 * (cx0 + cx1), 2 * (cy0 + cy1));
    let v = |x: i64, y: i64| -> Result<(i16, i16), HarnessError> {
        let off = HarnessError::Scene("an outline vertex is out of range");
        Ok((
            i16::try_from(x - mx).map_err(|_| off)?,
            i16::try_from(y - my)
                .map_err(|_| HarnessError::Scene("an outline vertex is out of range"))?,
        ))
    };
    let vertices = [
        v(rect.x0, rect.y0)?,
        v(rect.x1, rect.y0)?,
        v(rect.x1, rect.y1)?,
        v(rect.x0, rect.y1)?,
    ];
    Ok(Obstacle {
        cell: (cell_u32(cx0)?, cell_u32(cy0)?),
        size: (w, h),
        outline: QuarterOutline::new(&vertices)
            .ok_or(HarnessError::Scene("an outline has too many vertices"))?,
        owner,
        known,
    })
}

fn cell_u32(value: i64) -> Result<u32, HarnessError> {
    u32::try_from(value).map_err(|_| HarnessError::Scene("an obstacle lies off the map"))
}

/// The octagon a round rock becomes: axis faces at the radius (rounded to quarter cells), corners
/// cut so the diagonal faces lie as near the radius as the lattice allows
/// (`c = round(2a − 4·r·√2)` quarter cells). A circle has no exact outline of axis and diagonal
/// edges; evidence `2026-12-20-cleanroom-movement` §1 records this rounding.
///
/// # Errors
/// [`HarnessError::Scene`] when the centre is not on a whole or half cell or the rock is too big.
pub fn rock_outline(rock: Rock, owner: u8) -> Result<Obstacle, HarnessError> {
    let a = super::scenes::to_quarter(rock.radius);
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_precision_loss,
        reason = "rock radii are a few cells; the cut is a small whole number of quarters"
    )]
    let c = (2.0 * a as f64 - 4.0 * rock.radius * std::f64::consts::SQRT_2)
        .round()
        .clamp(0.0, a as f64 - 1.0) as i64;
    let (qx, qy) = (
        super::scenes::to_quarter(rock.centre.0),
        super::scenes::to_quarter(rock.centre.1),
    );
    let half_cells = (a + QUARTERS - 1).div_euclid(QUARTERS);
    if qx % 2 != 0 || qy % 2 != 0 {
        return Err(HarnessError::Scene(
            "a rock centre is off the half-cell lattice",
        ));
    }
    // A footprint centred on the rock: whole cells either side of a whole-cell centre.
    let (cx0, cy0) = (
        (qx - half_cells * QUARTERS).div_euclid(QUARTERS),
        (qy - half_cells * QUARTERS).div_euclid(QUARTERS),
    );
    let size = u8::try_from(2 * half_cells)
        .map_err(|_| HarnessError::Scene("a rock is wider than a footprint"))?;
    let (mx, my) = (4 * cx0 + 2 * i64::from(size), 4 * cy0 + 2 * i64::from(size));
    if (mx, my) != (qx, qy) {
        return Err(HarnessError::Scene("a rock centre is not a cell corner"));
    }
    let s = |v: i64| i16::try_from(v).unwrap_or(i16::MAX);
    let (a, b) = (s(a), s(a - c));
    let vertices = [
        (a, -b),
        (a, b),
        (b, a),
        (-b, a),
        (-a, b),
        (-a, -b),
        (-b, -a),
        (b, -a),
    ];
    Ok(Obstacle {
        cell: (cell_u32(cx0)?, cell_u32(cy0)?),
        size: (size, size),
        outline: QuarterOutline::new(&vertices)
            .ok_or(HarnessError::Scene("an outline has too many vertices"))?,
        owner,
        known: true,
    })
}

/// The obstacle of a scene structure: player 0's if every player knows it, else player 1's.
///
/// # Errors
/// As [`rect_obstacle`].
pub fn structure_obstacle(structure: SceneStructure) -> Result<Obstacle, HarnessError> {
    let owner = u8::from(!structure.known);
    rect_obstacle(structure.rect, owner, structure.known)
}

/// The scene's map: open ground with its whole-cell walls blocked, its cliff levels and ramps
/// (the `movers` set) written in; or the shipped map the scene names.
fn build_map(scene: &Scene) -> Result<GameMap, HarnessError> {
    if let Some(file) = scene.map_file {
        return shipped_map(file);
    }
    let (width, height) = scene.size;
    let mut cells = vec![MapCell::default_ground(CliffLevel(0)); (width * height) as usize];
    let index_of = |x: u32, y: u32| (x < width && y < height).then(|| (y * width + x) as usize);
    for &((x0, y0, x1, y1), level) in &scene.levels {
        for y in y0..y1 {
            for x in x0..x1 {
                if let Some(cell) = index_of(x, y).and_then(|i| cells.get_mut(i)) {
                    cell.cliff_level = CliffLevel(level);
                }
            }
        }
    }
    for ramp in &scene.ramps {
        let cell = index_of(ramp.cell.0, ramp.cell.1)
            .and_then(|i| cells.get_mut(i))
            .ok_or(HarnessError::Scene("a ramp lies off the map"))?;
        cell.cliff_level = CliffLevel(ramp.low);
        cell.flags |= CellFlags::RAMP;
        cell.ramp = Some(ramp.dir);
    }
    for rect in scene.walls.iter().filter(|r| r.whole_cells()) {
        for y in rect.y0 / QUARTERS..rect.y1 / QUARTERS {
            for x in rect.x0 / QUARTERS..rect.x1 / QUARTERS {
                let index = usize::try_from(y * i64::from(width) + x)
                    .map_err(|_| HarnessError::Scene("a wall lies off the map"))?;
                if let Some(cell) = cells.get_mut(index) {
                    cell.flags = CellFlags::empty();
                }
            }
        }
    }
    GameMap::from_cells(width, height, cells, Vec::new(), Vec::new())
        .map_err(|e| HarnessError::World(e.to_string()))
}

/// The shipped map `file` under the repository's `assets/maps`, read at run time.
fn shipped_map(file: &str) -> Result<GameMap, HarnessError> {
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../assets/maps")
        .join(file);
    sim_map::MapFile::load(&path)
        .and_then(|map| map.decode())
        .map_err(|e| HarnessError::World(format!("{}: {e}", path.display())))?
        .to_game_map()
        .map_err(|e| HarnessError::World(format!("{}: {e}", path.display())))
}

/// A structure row of the catalog format with a full-box footprint of `size` cells; its shape is
/// replaced by the obstacle's outline after loading.
fn structure_ron(slug: &str, id: u16, faction: &str, size: (u8, u8)) -> String {
    let (w, h) = (f64::from(size.0) / 2.0, f64::from(size.1) / 2.0);
    format!(
        r#"(structure_type_id: {id}, slug: "{slug}", name: "{slug}", faction: "{faction}",
        display_name: "{slug}", lore_description: "Obstacle of a clean-room scene.",
        sc2_inspiration: None, footprint: ({}, {}),
        footprint_shape: (half_width: {w:?}, half_height: {h:?}, chamfer: 0.0),
        placement_excludes: [], placement_requires: [], radius: {r:?}, mineral_cost: 0,
        gas_cost: 0, build_time_ticks: 1, armor_disabled_while_constructing: false,
        attributes: [Structure], max_hp: 1000000.0, max_shields: 0.0, max_energy: 0.0,
        start_energy: 0.0, life_armor: 0.0, shield_armor: 0.0, sight_radius: 1.0,
        attack_target_priority: 11, supply_provided: 0, is_resource_dropoff: false,
        is_gas_extractor: false, hides_harvesters: false, requires_structures: [],
        trains_units: [], researches_upgrades: [], ground_weapon: None, air_weapon: None,
        abilities: [], veo_prompts: {{}})"#,
        size.0,
        size.1,
        r = (w.hypot(h) * 16.0).ceil() / 16.0,
    )
}

/// The scene's catalog: one unit row per (type, life) the scene uses, then one structure row per
/// obstacle; returns the catalog, each unit's type and each obstacle's type.
fn build_catalog(
    scene: &Scene,
    obstacles: &[Obstacle],
    options: &RunOptions,
) -> Result<(UnitCatalog, Vec<UnitTypeId>, Vec<UnitTypeId>), HarnessError> {
    let world_error = |e: &dyn std::fmt::Display| HarnessError::World(e.to_string());
    let types = TypeTable::load()?;
    let factions = crate::shipped_factions();
    let faction = factions
        .factions()
        .next()
        .map(|f| f.slug.clone())
        .ok_or(HarnessError::Scene("the shipped catalog has no faction"))?;
    let mut rows: Vec<(String, f64)> = Vec::new();
    let mut unit_types = Vec::with_capacity(scene.units.len());
    let mut unit_rows = Vec::new();
    for unit in &scene.units {
        let spec = types.get(&unit.kind)?;
        let life = unit.life.unwrap_or(spec.life);
        let index = rows
            .iter()
            .position(|(k, l)| *k == unit.kind && l.to_bits() == life.to_bits())
            .unwrap_or_else(|| {
                rows.push((unit.kind.clone(), life));
                let id = u16::try_from(rows.len()).unwrap_or(u16::MAX);
                let slug = format!("cleanroom_unit_{id}");
                let arms = super::types::Arms {
                    locomotion: options.cleanroom_locomotion,
                    terrain_split: options.cleanroom_terrain_split,
                };
                unit_rows.push(spec.unit_ron_with(&slug, id, &faction, (scene.sight, life), arms));
                rows.len() - 1
            });
        unit_types.push(UnitTypeId(u16::try_from(index + 1).unwrap_or(u16::MAX)));
    }
    let mut catalog =
        UnitCatalog::from_ron_str(&factions, &format!("(units: [{}])", unit_rows.join(",")))
            .map_err(|e| world_error(&e))?;
    let first = rows.len() + 1;
    let mut structure_rows = Vec::with_capacity(obstacles.len());
    let mut obstacle_types = Vec::with_capacity(obstacles.len());
    for (k, obstacle) in obstacles.iter().enumerate() {
        let id = u16::try_from(first + k)
            .map_err(|_| HarnessError::Scene("a scene has too many catalog rows"))?;
        structure_rows.push(structure_ron(
            &format!("cleanroom_obstacle_{id}"),
            id,
            &faction,
            obstacle.size,
        ));
        obstacle_types.push(UnitTypeId(id));
    }
    if !structure_rows.is_empty() {
        catalog
            .load_structures_from_ron_str(&format!("(structures: [{}])", structure_rows.join(",")))
            .map_err(|e| world_error(&e))?;
    }
    for (obstacle, &kind) in obstacles.iter().zip(&obstacle_types) {
        let archetype = catalog.get_mut(kind).map_err(|e| world_error(&e))?;
        archetype.shape = ShapeKind::BuildingDome {
            footprint_w: obstacle.size.0,
            footprint_h: obstacle.size.1,
            shape: FootprintShape::Outline(obstacle.outline),
        };
    }
    catalog.set_movement_rules(options.rules);
    Ok((catalog, unit_types, obstacle_types))
}

/// The world of `scene` under `options`.
///
/// # Errors
/// [`HarnessError::World`] when the map, catalog, a structure or a spawn is refused;
/// [`HarnessError::Scene`] or [`HarnessError::Io`] from the type fixture or the obstacles.
pub fn build_world(scene: &Scene, options: &RunOptions) -> Result<SceneWorld, HarnessError> {
    let world_error = |e: &dyn std::fmt::Display| HarnessError::World(e.to_string());
    let mut start = Vec::new();
    for rect in scene.walls.iter().filter(|r| !r.whole_cells()) {
        start.push(rect_obstacle(*rect, 0, true)?);
    }
    for rock in &scene.rocks {
        start.push(rock_outline(*rock, 0)?);
    }
    let later: Vec<Obstacle> = scene
        .structures
        .iter()
        .map(|s| structure_obstacle(*s))
        .collect::<Result<_, _>>()?;
    let all: Vec<Obstacle> = start.iter().chain(&later).copied().collect();
    let (catalog, unit_types, obstacle_types) = build_catalog(scene, &all, options)?;
    let mut world = crate::try_world(build_map(scene)?, WORLD_SEED).map_err(|e| world_error(&e))?;
    world.catalog = catalog;
    for (obstacle, &kind) in start.iter().zip(&obstacle_types) {
        place_obstacle(&mut world, kind, *obstacle)?;
    }
    let structures: Vec<(UnitTypeId, Obstacle)> = obstacle_types[start.len()..]
        .iter()
        .copied()
        .zip(later)
        .collect();
    for (structure, &(kind, obstacle)) in scene.structures.iter().zip(&structures) {
        if structure.after_tick == 0 {
            place_obstacle(&mut world, kind, obstacle)?;
        }
    }
    let mut ids = Vec::with_capacity(scene.units.len());
    for (unit, &kind) in scene.units.iter().zip(&unit_types) {
        let at = SimVec2::new(
            SimScalar::from_raw(unit.at.0 << Q_SHIFT),
            SimScalar::from_raw(unit.at.1 << Q_SHIFT),
        );
        let id = world
            .spawn_unit(kind, PlayerId(unit.player), at)
            .map_err(|e| world_error(&e))?;
        ids.push(id);
    }
    Ok(SceneWorld {
        world,
        ids,
        structures,
    })
}

/// Places a structure of the scene during play (`t_drop`): `kind` and `obstacle` from
/// [`SceneWorld::structures`].
///
/// # Errors
/// [`HarnessError::World`] when the map refuses it.
pub fn place_structure(
    world: &mut SimWorld,
    (kind, obstacle): (UnitTypeId, Obstacle),
) -> Result<EntityId, HarnessError> {
    place_obstacle(world, kind, obstacle)
}

fn place_obstacle(
    world: &mut SimWorld,
    kind: UnitTypeId,
    obstacle: Obstacle,
) -> Result<EntityId, HarnessError> {
    let id = world
        .spawn_structure(
            kind,
            PlayerId(obstacle.owner),
            obstacle.cell.0,
            obstacle.cell.1,
        )
        .map_err(|e| HarnessError::World(format!("obstacle at {:?}: {e}", obstacle.cell)))?;
    if obstacle.known {
        let width = world.map.width() as usize;
        for p in PLAYERS {
            let Some(memory) = world.known_blocked_cells.get_mut(PlayerId(p)) else {
                continue;
            };
            let total = width * world.map.height() as usize;
            if memory.len() != total {
                memory.resize(total, false);
            }
            for dy in 0..u32::from(obstacle.size.1) {
                for dx in 0..u32::from(obstacle.size.0) {
                    let index =
                        (obstacle.cell.1 + dy) as usize * width + (obstacle.cell.0 + dx) as usize;
                    if let Some(known) = memory.get_mut(index) {
                        *known = true;
                    }
                }
            }
        }
    }
    Ok(id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::cleanroom::scenes::{build, Params};

    #[test]
    fn every_movers_scene_builds_a_world_with_its_levels() -> Result<(), HarnessError> {
        let types = TypeTable::load()?;
        let options = RunOptions::default();
        for name in super::super::movers::NAMES {
            let scene = build(name, &Params::none(), &types)?;
            let built = build_world(&scene, &options)?;
            assert_eq!(built.ids.len(), scene.units.len(), "{name}");
        }
        let cliff = build("m_walk_cliff", &Params::none(), &types)?;
        let map = build_map(&cliff)?;
        let level = |x, y| map.cell(x, y).map(|c| c.cliff_level.0).ok();
        assert_eq!(
            (level(5, 5), level(5, 20), level(20, 17)),
            (Some(0), Some(1), Some(2))
        );
        assert!(map.cell(30, 14).is_ok_and(|c| c.ramp.is_some()));
        Ok(())
    }

    #[test]
    fn a_fractional_wall_becomes_its_hull_with_the_exact_outline() {
        // `t_mixed`'s lower wall, x 30..33, y 0..19.25 (quarters 120..132 × 0..77).
        let rect = QuarterRect {
            x0: 120,
            y0: 0,
            x1: 132,
            y1: 77,
        };
        let obstacle = rect_obstacle(rect, 0, true).expect("invariant: fits");
        assert_eq!(obstacle.cell, (30, 0));
        assert_eq!(obstacle.size, (3, 20));
        // Centre (126, 40) quarters: the outline runs from (-6, -40) to (6, 37).
        assert_eq!(
            obstacle.outline.vertices(),
            &[(-6, -40), (6, -40), (6, 37), (-6, 37)]
        );
    }

    #[test]
    fn a_round_rock_becomes_an_octagon_of_the_same_reach() {
        let rock = Rock {
            centre: (35.0, 20.0),
            radius: 4.0,
        };
        let obstacle = rock_outline(rock, 0).expect("invariant: fits");
        assert_eq!(obstacle.cell, (31, 16));
        assert_eq!(obstacle.size, (8, 8));
        // Axis faces at 16 quarters (4.0), corners cut by 9 quarters (2.25).
        assert_eq!(obstacle.outline.vertices()[0], (16, -7));
        assert_eq!(obstacle.outline.vertices().len(), 8);
        let off = Rock {
            centre: (35.5, 20.0),
            radius: 4.0,
        };
        assert!(rock_outline(off, 0).is_err());
    }

    #[test]
    fn every_default_scene_builds_a_world() -> Result<(), HarnessError> {
        let types = TypeTable::load()?;
        let options = RunOptions::default();
        for name in super::super::scenes::NAMES {
            let scene = build(name, &Params::none(), &types)?;
            let built = build_world(&scene, &options)?;
            assert_eq!(built.ids.len(), scene.units.len(), "{name}");
            assert_eq!(built.structures.len(), scene.structures.len(), "{name}");
        }
        Ok(())
    }
}
