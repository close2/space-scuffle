//! WP-T of plan `2026-12-02-creep` (D-10): the Creep Tumor analogue and the Queen analogue's
//! Spawn Creep Tumor, through the public tick API.
//!
//! # Responsibility
//! Proves the tumor end to end on the shipped data:
//! - The census: exactly one structure row is placed by an ability; it spreads creep by the
//!   tumor rule, must stand on creep, raises itself in 268 ticks (15 Normal s), burrows itself
//!   once complete, and carries one spawn of itself, refused in fog, available 19 Normal s after
//!   it burrows. The one unit row whose ability places it pays 25 energy. No worker raises it.
//! - The Queen analogue's spawn: refused off creep, short of energy or on a structure, accepted
//!   on creep even in fog; the caster walks to the site and lays a foundation there that raises
//!   itself with no builder, spreads no creep until complete, then its birth mask, and burrows
//!   (cloaked) after its morph's channel.
//! - The tumor's spawn: refused while cooling down, beyond its range, off creep and in fog;
//!   accepted once, then spent, while the spent tumor keeps spreading creep.
//! - Death: a dead tumor's creep recedes.
//! - The owner's view lists the site a cast is to lay a tumor on, until it is laid or the order
//!   ends.
//! - A cast that ends without its tumor says why to its owner alone: a site taken or held, too
//!   little energy, no way into range, or a caster lost on the way; a stopped one says nothing.
//!
//! # How it fits
//! Rows are chosen by their data (the one row placed by an ability, the unit whose ability
//! places it, a town hall of the same faction that spreads creep), never named (charter §3.3).
//! A second town hall, the enemy's, spreads creep where the player does not see, because creep
//! is neutral (plan D-6) and a site in fog needs creep the player's own units do not reveal.
//!
//! # Invariants
//! - Behaviour is reached through `step` and `PlayerCommand`; setup may spawn or edit entities,
//!   never while a test measures.
//! - Every step must leave no diagnostic.

use sim_core::economy::{GameCommandError, TaskEvent, TaskEventKind, TaskPlace};
use sim_core::production::construction::BuildRejection;
use sim_core::SimWorld;
use sim_map::{CliffLevel, GameMap, MapCell};
use sim_types::{
    AbilityEffectSpec, AbilityTargetKind, EntityId, PlacementFlag, PlayerCommand, PlayerId,
    PlayerView, ShapeKind, SimScalar, SimVec2, Tick, TickBundle, UnitOrder, UnitTypeId,
};
use std::error::Error;

type TestResult = Result<(), Box<dyn Error>>;

const ME: PlayerId = PlayerId(0);
const ENEMY: PlayerId = PlayerId(1);
const SIDE: u32 = 64;
/// The minimum corner of the player's town hall: its creep reaches 13 cells from cell (6, 38).
const HALL_SITE: (u32, u32) = (4, 36);
/// The minimum corner of the enemy's town hall: its creep reaches 13 cells from cell (40, 38),
/// so from cell 27 eastward on row 38.
const ENEMY_HALL_SITE: (u32, u32) = (38, 36);
/// Where the Queen analogue starts, on its hall's creep.
const QUEEN_SPOT: (i32, i32) = (10, 42);
/// The first tumor's cell, on the hall's creep, 12 cells east of its anchor.
const FIRST: (i32, i32) = (18, 38);
/// A cell on the enemy's creep the first tumor sees (9 cells away, within its sight of 10).
const SEEN: (i32, i32) = (27, 38);
/// A cell on the enemy's creep in range of the first tumor (11 cells away, within 10 plus the
/// radii) that nothing of the player sees.
const FOGGED: (i32, i32) = (29, 38);
/// A cell 9 cells north of the first tumor that only its creep reaches.
const NORTH: (i32, i32) = (18, 47);

/// The three rows the tumor concerns, found by their data.
struct Rows {
    tumor: UnitTypeId,
    queen: UnitTypeId,
    queen_spawn: u8,
    tumor_spawn: u8,
    tumor_burrow: u8,
    hall: UnitTypeId,
}

impl Rows {
    fn of(world: &SimWorld) -> Result<Self, Box<dyn Error>> {
        let catalog = &world.catalog;
        // The authored rows: a derived faction's tumor and Queen are their sources' twins
        // (`coven_catalog_tests.rs`).
        let authored = || {
            catalog
                .archetypes()
                .filter(|arch| !catalog.factions().is_derived(arch.faction))
        };
        // The tumor is the one laid structure a unit lays; the Nydus Worm analogue is laid by a
        // structure (plan `2026-12-09-nydus-network` D-7).
        let laid_by_a_unit = |laid: &sim_core::catalog::UnitArchetype| {
            authored().any(|placer| {
                !matches!(placer.shape, ShapeKind::BuildingDome { .. })
                    && placer
                        .abilities
                        .iter()
                        .any(|ability| match &ability.effect {
                            AbilityEffectSpec::PlaceStructure(spec) => spec.structure == laid.slug,
                            _ => false,
                        })
            })
        };
        let mut placed = authored().filter(|arch| arch.placed_by_ability && laid_by_a_unit(arch));
        let tumor = placed.next().ok_or("no row is laid by a unit")?;
        assert!(placed.next().is_none(), "one row is laid by a unit");
        let places_tumor = |ability: &sim_types::AbilitySpec| matches!(&ability.effect, AbilityEffectSpec::PlaceStructure(spec) if spec.structure == tumor.slug);
        let mut placers = authored().filter(|arch| {
            !matches!(arch.shape, ShapeKind::BuildingDome { .. })
                && arch.abilities.iter().any(places_tumor)
        });
        let queen = placers.next().ok_or("no unit places the tumor")?;
        assert!(placers.next().is_none(), "one unit places the tumor");
        let index = |abilities: &[sim_types::AbilitySpec],
                     wanted: &dyn Fn(&sim_types::AbilitySpec) -> bool| {
            abilities
                .iter()
                .position(wanted)
                .and_then(|index| u8::try_from(index).ok())
                .ok_or("ability not found")
        };
        let hall = catalog
            .archetypes()
            .find(|arch| {
                arch.faction == tumor.faction
                    && !arch.placed_by_ability
                    && arch.capabilities.creep_source.is_some()
                    && arch.requires_structures.is_empty()
            })
            .ok_or("no town hall of the tumor's faction spreads creep")?;
        Ok(Self {
            tumor: tumor.unit_type_id,
            queen: queen.unit_type_id,
            queen_spawn: index(&queen.abilities, &places_tumor)?,
            tumor_spawn: index(&tumor.abilities, &places_tumor)?,
            tumor_burrow: index(&tumor.abilities, &|ability| ability.usage.automatic)?,
            hall: hall.unit_type_id,
        })
    }
}

struct Field {
    world: SimWorld,
    rows: Rows,
    queen: EntityId,
}

/// The centre of cell `(x, y)`.
fn centre((x, y): (i32, i32)) -> SimVec2 {
    SimVec2::from_i32(x, y) + SimVec2::new(SimScalar::HALF, SimScalar::HALF)
}

impl Field {
    /// A flat `SIDE`-cell world on the shipped catalogs with the player's hall, the enemy's hall
    /// and the player's Queen analogue, after one tick.
    fn new() -> Result<Self, Box<dyn Error>> {
        Self::on(vec![
            MapCell::default_ground(CliffLevel(0));
            (SIDE * SIDE) as usize
        ])
    }

    /// [`Self::new`] on the map of `cells`, row by row from `y = 0`.
    fn on(cells: Vec<MapCell>) -> Result<Self, Box<dyn Error>> {
        let map = GameMap::from_cells(SIDE, SIDE, cells, Vec::new(), Vec::new())?;
        let mut world = sim_fixtures::try_world(map, 31)?;
        let rows = Rows::of(&world)?;
        world.spawn_structure(rows.hall, ME, HALL_SITE.0, HALL_SITE.1)?;
        world.spawn_structure(rows.hall, ENEMY, ENEMY_HALL_SITE.0, ENEMY_HALL_SITE.1)?;
        let queen = world.spawn_unit(rows.queen, ME, centre(QUEEN_SPOT))?;
        let mut field = Self { world, rows, queen };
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

    /// The task events of the latest tick that ended an order to place a structure.
    fn dropped(&self) -> Vec<TaskEvent> {
        let events = self.world.task_events().iter();
        events
            .filter(|event| event.build.is_some())
            .cloned()
            .collect()
    }

    /// Steps `n` ticks and returns [`Self::dropped`] of them all.
    fn dropped_over(&mut self, n: u32) -> Vec<TaskEvent> {
        let mut all = Vec::new();
        for _ in 0..n {
            self.steps(1);
            all.extend(self.dropped());
        }
        all
    }

    /// Orders `caster` to cast its ability `index` at the centre of `cell`.
    fn cast(&mut self, caster: EntityId, index: u8, cell: (i32, i32)) {
        self.step(vec![PlayerCommand {
            player_id: ME,
            entities: vec![caster],
            order: UnitOrder::CastAbility {
                ability_index: index,
                target_pos: Some(centre(cell)),
                target_entity: None,
            },
            queue: false,
        }]);
    }

    fn accepts(&self, caster: EntityId, index: u8, cell: (i32, i32)) -> bool {
        self.world
            .would_accept_cast_order(caster, index, Some(centre(cell)), None)
    }

    /// The tumors of the player, in id order.
    fn tumors(&self) -> Vec<EntityId> {
        self.world
            .entities
            .values()
            .filter(|entity| entity.unit_type_id == self.rows.tumor && entity.owner == ME)
            .map(|entity| entity.id)
            .collect()
    }

    /// Steps until the player has `count` tumors, at most `limit` ticks; returns the newest.
    fn await_tumor(&mut self, count: usize, limit: u32) -> Result<EntityId, Box<dyn Error>> {
        for _ in 0..limit {
            if self.tumors().len() >= count {
                break;
            }
            self.steps(1);
        }
        let tumors = self.tumors();
        assert_eq!(tumors.len(), count, "a tumor was laid");
        tumors.last().copied().ok_or_else(|| "no tumor".into())
    }

    /// Lays the first tumor with the Queen analogue and returns it with the tick it was laid.
    fn lay_first(&mut self) -> Result<(EntityId, u32), Box<dyn Error>> {
        self.cast(self.queen, self.rows.queen_spawn, FIRST);
        let tumor = self.await_tumor(1, 400)?;
        Ok((tumor, self.world.current_tick))
    }

    /// Steps until `tumor` is burrowed, at most `limit` ticks; returns the tick it burrowed.
    fn await_burrow(&mut self, tumor: EntityId, limit: u32) -> Result<u32, Box<dyn Error>> {
        for _ in 0..limit {
            if self.world.entities[&tumor].active_mode.is_some() {
                return Ok(self.world.current_tick);
            }
            self.steps(1);
        }
        Err("the tumor did not burrow".into())
    }

    /// Whether the player sees cell `(x, y)` now.
    fn sees(&self, (x, y): (i32, i32)) -> bool {
        let (Ok(x), Ok(y)) = (u32::try_from(x), u32::try_from(y)) else {
            return false;
        };
        self.world
            .vision_maps
            .get(ME)
            .is_some_and(|map| map.visibility_at(x, y) == sim_types::VisibilityState::Visible)
    }

    fn has_creep(&self, (x, y): (i32, i32)) -> bool {
        let (Ok(x), Ok(y)) = (u32::try_from(x), u32::try_from(y)) else {
            return false;
        };
        self.world.creep().field().has_creep(x, y)
    }
}

/// D-10 census: one structure row is placed by an ability, with the 5.0.14 Creep Tumor's data;
/// the one unit whose ability places it is the Queen analogue; no worker raises it.
#[test]
fn the_tumor_and_its_spawns_carry_the_creep_tumor_data() -> TestResult {
    let field = Field::new()?;
    let catalog = &field.world.catalog;
    let tumor = catalog.get(field.rows.tumor)?;
    // CreepTumor (liberty UnitData:8497-8552; voidmulti UnitData:275-281).
    assert!(matches!(
        tumor.shape,
        ShapeKind::BuildingDome {
            footprint_w: 1,
            footprint_h: 1,
            ..
        }
    ));
    assert_eq!(tumor.max_hp, SimScalar::from_num(50));
    assert_eq!(tumor.sight_radius, SimScalar::from_num(10));
    assert_eq!((tumor.mineral_cost, tumor.gas_cost), (0, 0));
    assert_eq!(tumor.build_time_ticks, 268, "15 Normal s");
    assert!(tumor.placement_requires.has(PlacementFlag::Creep));
    let rules = catalog.creep_rules();
    let source = tumor
        .capabilities
        .creep_source
        .as_deref()
        .and_then(|name| rules.source_id(name))
        .and_then(|id| rules.source(id))
        .ok_or("the tumor spreads creep by a rule")?;
    assert_eq!(source.grown.len(), 333, "Footprint4x4CreepSourceGrown");
    assert!(source.build.is_none(), "no creep under construction");

    let [mode] = tumor.modes.as_slice() else {
        return Err("the tumor has one mode".into());
    };
    assert!(mode.is_cloaked && mode.burrowed && mode.is_immobile);
    let burrow = &tumor.abilities[usize::from(field.rows.tumor_burrow)];
    assert_eq!(burrow.target_kind, AbilityTargetKind::ToggleMode);
    assert!(
        matches!(&burrow.effect, AbilityEffectSpec::SwitchMode { mode_name } if *mode_name == mode.mode_name)
    );
    let spawn = &tumor.abilities[usize::from(field.rows.tumor_spawn)];
    assert_eq!(spawn.usage.charges, Some(1), "one charge, never recharged");
    assert_eq!(
        spawn.usage.start_cooldown_ticks, 339,
        "TimeStart 19 Normal s"
    );
    assert_eq!(
        spawn.usage.in_mode.as_deref(),
        Some(mode.mode_name.as_str())
    );
    assert_eq!(spawn.cast_range, SimScalar::from_num(10));
    assert_eq!(spawn.energy_cost, SimScalar::ZERO);
    let AbilityEffectSpec::PlaceStructure(tumor_site) = &spawn.effect else {
        return Err("the tumor's spawn places a structure".into());
    };
    assert_eq!(tumor_site.site_excludes, [PlacementFlag::Fogged]);

    let queen = catalog.get(field.rows.queen)?;
    let spawn = &queen.abilities[usize::from(field.rows.queen_spawn)];
    assert_eq!(spawn.energy_cost, SimScalar::from_num(25));
    assert_eq!(spawn.cast_range, SimScalar::ZERO);
    assert_eq!(spawn.usage, sim_types::AbilityUsage::default());
    let AbilityEffectSpec::PlaceStructure(queen_site) = &spawn.effect else {
        return Err("the Queen analogue's spawn places a structure".into());
    };
    assert!(
        queen_site.site_excludes.is_empty(),
        "CreepTumorQueen does not refuse Fogged"
    );

    assert!(
        catalog
            .archetypes()
            .all(|builder| !builder.can_raise(tumor)),
        "no worker raises the tumor"
    );
    Ok(())
}

/// A worker of the tumor's faction cannot be ordered to build it.
#[test]
fn no_worker_takes_a_build_order_for_the_tumor() -> TestResult {
    let mut field = Field::new()?;
    let faction = field.world.catalog.get(field.rows.tumor)?.faction;
    let worker = field
        .world
        .catalog
        .archetypes()
        .find(|arch| arch.capabilities.can_construct() && arch.faction == faction)
        .ok_or("no worker of the tumor's faction")?
        .unit_type_id;
    let drone = field.world.spawn_unit(worker, ME, centre((12, 44)))?;
    field.step(vec![PlayerCommand {
        player_id: ME,
        entities: vec![drone],
        order: UnitOrder::Build {
            structure_type: field.rows.tumor,
            cell_x: 14,
            cell_y: 44,
        },
        queue: false,
    }]);
    let outcomes: Vec<_> = field
        .world
        .game_command_outcomes()
        .iter()
        .map(|outcome| outcome.result.clone())
        .collect();
    assert_eq!(outcomes, [Err(GameCommandError::NoCapableBuilder)]);
    assert_eq!(field.tumors(), []);
    Ok(())
}

/// The Queen analogue's spawn is refused off creep, short of energy and on a structure, and
/// accepted on creep even where the player does not see.
#[test]
fn the_queen_spawn_needs_creep_and_energy_but_not_sight() -> TestResult {
    let mut field = Field::new()?;
    let (queen, index) = (field.queen, field.rows.queen_spawn);
    assert!(field.accepts(queen, index, FIRST), "on the hall's creep");
    assert!(!field.accepts(queen, index, (22, 50)), "off creep");
    assert!(!field.accepts(queen, index, (6, 38)), "on the hall");
    assert!(!field.sees(FOGGED), "the fogged cell is not seen");
    assert!(
        field.accepts(queen, index, FOGGED),
        "in fog, on the enemy's creep"
    );
    if let Some(entity) = field.world.entities.get_mut(&queen) {
        entity.energy = SimScalar::from_num(24);
    }
    assert!(!field.accepts(queen, index, FIRST), "short of energy");
    // Refused orders change nothing.
    field.cast(queen, index, FIRST);
    field.steps(200);
    assert_eq!(field.tumors(), []);
    Ok(())
}

/// The Queen analogue walks to the site, pays 25 energy and lays a foundation that raises itself
/// in 268 ticks with no builder and spreads no creep meanwhile; complete, it spreads its birth
/// mask, then burrows itself, cloaked, after its morph's channel of 18 ticks and at most 7 more.
#[test]
fn a_laid_tumor_raises_itself_then_burrows() -> TestResult {
    let mut field = Field::new()?;
    let queen = &field.world.entities[&field.queen];
    assert!(
        queen.position.distance(centre(FIRST)) > SimScalar::from_num(5),
        "a walk first"
    );
    let (energy, ordered) = (queen.energy, field.world.current_tick);
    let regen = field
        .world
        .catalog
        .get(field.rows.queen)?
        .energy_regen_per_tick;
    let (tumor, laid) = field.lay_first()?;
    let regenerated = regen * SimScalar::from_num(laid - ordered);
    assert_eq!(
        field.world.entities[&field.queen].energy,
        energy + regenerated - SimScalar::from_num(25),
        "25 energy paid on the tick it was laid"
    );
    let entity = &field.world.entities[&tumor];
    assert_eq!(entity.position, centre(FIRST), "laid on the target cell");
    assert!(!entity.is_completed);
    assert_eq!(
        entity.construction.map(|record| record.remaining_ticks),
        Some(268)
    );
    // No builder works on it: the Queen analogue is done with it.
    assert!(field.world.entities[&field.queen].order_queue.is_empty());
    field.steps(267);
    assert!(
        !field.world.entities[&tumor].is_completed,
        "tick {}",
        field.world.current_tick - laid
    );
    let claimed = |field: &Field| {
        field
            .world
            .creep()
            .source_of(tumor)
            .map_or(0, sim_core::creep::CreepSourceState::cursor)
    };
    assert_eq!(
        claimed(&field),
        0,
        "no creep under construction (no build mask)"
    );
    field.steps(1);
    assert!(
        field.world.entities[&tumor].is_completed,
        "complete 268 ticks after it was laid"
    );
    assert!(claimed(&field) >= 9, "its 3×3 birth mask once complete");

    let completed = field.world.current_tick;
    let burrowed = field.await_burrow(tumor, 40)?;
    let channel = burrowed - completed;
    assert!(
        (19..=26).contains(&channel),
        "cast on the next tick, then 18 ticks and at most 7 random: {channel}"
    );
    let entity = &field.world.entities[&tumor];
    assert!(entity.is_cloaked, "the burrowed tumor is cloaked");
    // The burrow is never left again.
    field.steps(400);
    assert!(field.world.entities[&tumor].active_mode.is_some());
    assert!(field.world.entities[&tumor].is_cloaked);
    Ok(())
}

/// The tumor's own spawn: refused while cooling down for 339 ticks after it burrowed, beyond
/// its range, off creep and in fog; accepted once on seen creep; then spent, while it keeps
/// spreading creep.
#[test]
fn a_tumor_spawns_once_in_range_on_seen_creep() -> TestResult {
    let mut field = Field::new()?;
    let (first, _) = field.lay_first()?;
    // The Queen analogue goes home, out of sight of the fogged cell.
    let queen = field.queen;
    field.step(vec![PlayerCommand {
        player_id: ME,
        entities: vec![queen],
        order: UnitOrder::Move {
            target: centre(QUEEN_SPOT),
        },
        queue: false,
    }]);
    let burrowed = field.await_burrow(first, 400)?;
    let index = field.rows.tumor_spawn;
    let wait = 339 - (field.world.current_tick - burrowed);
    field.steps(wait - 2);
    assert!(!field.accepts(first, index, SEEN), "still cooling down");
    field.steps(1);
    assert!(
        field.accepts(first, index, SEEN),
        "339 ticks after it burrowed"
    );
    assert!(!field.accepts(first, index, (31, 38)), "beyond its range");
    assert!(!field.has_creep((18, 30)));
    assert!(!field.accepts(first, index, (18, 30)), "off creep");
    assert!(field.has_creep(FOGGED));
    assert!(!field.sees(FOGGED));
    assert!(!field.accepts(first, index, FOGGED), "in fog");

    field.cast(first, index, SEEN);
    let second = field.await_tumor(2, 2)?;
    assert_eq!(field.world.entities[&second].position, centre(SEEN));
    assert!(!field.world.entities[&second].is_completed);
    assert_eq!(
        field.world.entities[&first].ability_uses[usize::from(index)],
        1
    );
    assert!(!field.accepts(first, index, (26, 38)), "spent");
    field.cast(first, index, (26, 38));
    field.steps(5);
    assert_eq!(field.tumors().len(), 2, "a spent tumor lays nothing");
    assert!(
        field.world.creep().source_of(first).is_some(),
        "it still spreads creep"
    );
    Ok(())
}

/// A dead tumor's creep recedes: a cell only it supported loses its creep within the
/// recession of its whole grown mask.
#[test]
fn a_dead_tumors_creep_recedes() -> TestResult {
    let mut field = Field::new()?;
    let (tumor, _) = field.lay_first()?;
    field.steps(268 + 333 * 12);
    assert!(field.has_creep(NORTH), "the tumor's creep reached the cell");
    field.world.entities.get_mut(&tumor).ok_or("no tumor")?.hp = SimScalar::ZERO;
    field.steps(2);
    assert!(field.world.creep().source_of(tumor).is_none());
    // ⌈333 × 18.75⌉ ticks recede every cell of its mask.
    field.steps(6244 + 2);
    assert!(!field.has_creep(NORTH), "receded");
    Ok(())
}

/// Plan `2026-12-10-faction-construction` P-10 (D-9): a tumor's foundation, which raises itself,
/// reports its completion on itself for its owner, once, on the tick it completes; nothing else
/// about it changes (the cases above run unedited).
#[test]
fn a_tumor_reports_its_own_completion() -> TestResult {
    let mut field = Field::new()?;
    let (tumor, _) = field.lay_first()?;
    let reported = |field: &Field| {
        field
            .world
            .task_events()
            .iter()
            .filter(|event| {
                event.entity == tumor
                    && event.owner == ME
                    && event.kind == TaskEventKind::StructureCompleted { foundation: tumor }
            })
            .count()
    };
    field.steps(267);
    assert!(!field.world.entities[&tumor].is_completed);
    assert_eq!(reported(&field), 0);
    field.steps(1);
    assert!(field.world.entities[&tumor].is_completed);
    assert_eq!(reported(&field), 1, "reported on the tick it completes");
    field.steps(1);
    assert_eq!(reported(&field), 0, "reported once");
    Ok(())
}

/// A tumor counts for nothing in the end of a match, as in 5.0.14 (no `PreventDefeat`): raising one
/// is no progress, and its owner is beaten once nothing else stands.
#[test]
fn a_tumor_neither_makes_progress_nor_keeps_its_owner_in() -> TestResult {
    let mut field = Field::new()?;
    assert_eq!(field.world.match_state.last_progress, Tick(0), "premise");
    let (tumor, _) = field.lay_first()?;
    field.await_burrow(tumor, 1_000)?;
    assert!(field.world.entities[&tumor].is_completed);
    assert_eq!(field.world.match_state.last_progress, Tick(0));

    let hall = field
        .world
        .entities
        .values()
        .find(|entity| entity.unit_type_id == field.rows.hall && entity.owner == ME)
        .map(|entity| entity.id)
        .ok_or("the hall")?;
    field.world.entities.get_mut(&hall).ok_or("hall")?.hp = SimScalar::ZERO;
    field.steps(1);
    assert!(field.world.entities.contains_key(&tumor), "still standing");
    assert!(field.world.match_state.is_defeated(ME));
    assert!(matches!(
        field.world.match_state.result,
        sim_types::MatchResult::Victory { winner, .. } if winner == ENEMY
    ));
    Ok(())
}

/// The sites `viewer`'s view lists as ordered and not begun, each as (holder, minimum corner).
fn planned(field: &Field, viewer: PlayerId) -> Vec<(EntityId, (u32, u32))> {
    let mut view = PlayerView::default();
    field.world.write_player_view(viewer, &mut view);
    view.planned_sites
        .iter()
        .inspect(|planned| assert_eq!(planned.site.structure, field.rows.tumor))
        .map(|planned| (planned.entity, (planned.site.cell_x, planned.site.cell_y)))
        .collect()
}

/// The minimum corner of a 1×1 structure on `cell`.
fn corner((x, y): (i32, i32)) -> (u32, u32) {
    (x.unsigned_abs(), y.unsigned_abs())
}

/// The order `field.queen` holds lists its site in its owner's view, and only there, from the
/// order on, through the walk, until the foundation is laid.
#[test]
fn a_cast_that_lays_a_structure_lists_its_site_until_it_is_laid() -> TestResult {
    let mut field = Field::new()?;
    let queen = field.queen;
    assert_eq!(planned(&field, ME), []);
    field.cast(queen, field.rows.queen_spawn, FIRST);
    assert_eq!(planned(&field, ME), [(queen, corner(FIRST))]);
    field.steps(20);
    assert_eq!(field.tumors(), [], "still walking");
    assert_eq!(planned(&field, ME), [(queen, corner(FIRST))]);
    assert_eq!(planned(&field, ENEMY), [], "the enemy learns nothing");
    field.await_tumor(1, 400)?;
    assert_eq!(planned(&field, ME), []);
    Ok(())
}

/// The site goes with the order: on a stop, and with the caster.
#[test]
fn a_stopped_or_dead_caster_lists_no_site() -> TestResult {
    let mut field = Field::new()?;
    let queen = field.queen;
    field.cast(queen, field.rows.queen_spawn, FIRST);
    field.step(vec![PlayerCommand {
        player_id: ME,
        entities: vec![queen],
        order: UnitOrder::Stop,
        queue: false,
    }]);
    assert_eq!(planned(&field, ME), []);

    field.cast(queen, field.rows.queen_spawn, FIRST);
    assert_eq!(planned(&field, ME), [(queen, corner(FIRST))], "the control");
    field.world.entities.get_mut(&queen).ok_or("no queen")?.hp = SimScalar::ZERO;
    field.steps(2);
    assert_eq!(planned(&field, ME), []);
    assert_eq!(field.tumors(), []);
    Ok(())
}

/// Of two casters ordered at once only the one that goes is listed, and queued casts are listed
/// in queue order. A second caster sent to one site lists it too, and its order is left out once
/// the first has laid the structure, though it has not yet given up.
#[test]
fn queued_casts_and_several_casters_list_only_what_is_not_laid() -> TestResult {
    let mut field = Field::new()?;
    let queen = field.queen;
    let far = field
        .world
        .spawn_unit(field.rows.queen, ME, centre((10, 30)))?;
    field.steps(1);
    let second = (18, 42);
    let ability_index = field.rows.queen_spawn;
    let spawn = |entities, cell, queue| PlayerCommand {
        player_id: ME,
        entities,
        order: UnitOrder::CastAbility {
            ability_index,
            target_pos: Some(centre(cell)),
            target_entity: None,
        },
        queue,
    };
    field.step(vec![spawn(vec![queen, far], FIRST, false)]);
    assert_eq!(planned(&field, ME), [(queen, corner(FIRST))], "one goes");
    let commands = vec![
        spawn(vec![far], FIRST, false),
        spawn(vec![queen], second, true),
    ];
    field.step(commands);
    assert_eq!(
        planned(&field, ME),
        [
            (queen, corner(FIRST)),
            (queen, corner(second)),
            (far, corner(FIRST)),
        ]
    );
    field.await_tumor(1, 400)?;
    assert!(
        !field.world.entities[&far].order_queue.is_empty(),
        "the farther caster has not given up yet"
    );
    assert_eq!(planned(&field, ME), [(queen, corner(second))]);
    Ok(())
}

/// The one event of `events`: the player's, naming `caster` and a tumor on `cell`.
fn only_drop(
    field: &Field,
    events: &[TaskEvent],
    caster: EntityId,
    cell: (i32, i32),
) -> Result<TaskEventKind, Box<dyn Error>> {
    let [event] = events else {
        return Err(format!("one notice, got {events:?}").into());
    };
    assert_eq!((event.entity, event.owner), (caster, ME), "the owner only");
    let site = event.build.ok_or("it names the site")?;
    assert_eq!(site.structure, field.rows.tumor);
    assert_eq!((site.cell_x, site.cell_y), corner(cell));
    Ok(event.kind.clone())
}

/// Another caster lays its tumor on the site while this one still walks to it.
#[test]
fn a_cast_onto_a_site_taken_meanwhile_says_so() -> TestResult {
    let mut field = Field::new()?;
    let queen = field.queen;
    let far = field
        .world
        .spawn_unit(field.rows.queen, ME, centre((10, 30)))?;
    field.steps(1);
    let index = field.rows.queen_spawn;
    field.cast(queen, index, FIRST);
    field.cast(far, index, FIRST);
    let events = field.dropped_over(400);
    assert_eq!(field.tumors().len(), 1, "the nearer caster laid it");
    let kind = only_drop(&field, &events, far, FIRST)?;
    assert!(
        matches!(
            kind,
            TaskEventKind::BuildAbandoned(BuildRejection::Blocked(_))
        ),
        "{kind:?}"
    );
    assert!(field.world.entities[&far].order_queue.is_empty());
    Ok(())
}

#[test]
fn a_cast_that_arrives_without_its_energy_says_so() -> TestResult {
    let mut field = Field::new()?;
    let queen = field.queen;
    field.cast(queen, field.rows.queen_spawn, FIRST);
    assert_eq!(field.dropped_over(20), [], "still walking");
    field
        .world
        .entities
        .get_mut(&queen)
        .ok_or("no queen")?
        .energy = SimScalar::ZERO;
    let events = field.dropped_over(400);
    let kind = only_drop(&field, &events, queen, FIRST)?;
    assert!(
        matches!(
            kind,
            TaskEventKind::CastEnergy {
                required: 25,
                available
            } if available < 25
        ),
        "{kind:?}"
    );
    assert_eq!(field.tumors(), []);
    Ok(())
}

/// A stop is the player's own doing.
#[test]
fn a_stopped_cast_gives_no_notice() -> TestResult {
    let mut field = Field::new()?;
    let queen = field.queen;
    field.cast(queen, field.rows.queen_spawn, FIRST);
    field.steps(20);
    field.step(vec![PlayerCommand {
        player_id: ME,
        entities: vec![queen],
        order: UnitOrder::Stop,
        queue: false,
    }]);
    assert_eq!(field.dropped(), []);
    assert_eq!(field.dropped_over(400), []);
    assert_eq!(field.tumors(), []);
    Ok(())
}

/// A tumor cannot walk and takes no order: its cast is refused on the tick it is given, here
/// because a unit stands on the site, which the player's knowledge of structures does not ask.
#[test]
fn a_refused_cast_of_a_caster_that_cannot_walk_says_so() -> TestResult {
    let mut field = Field::new()?;
    let (first, _) = field.lay_first()?;
    let burrowed = field.await_burrow(first, 400)?;
    let index = field.rows.tumor_spawn;
    field.steps(339 - (field.world.current_tick - burrowed));
    field.world.spawn_unit(field.rows.queen, ME, centre(SEEN))?;
    assert!(field.accepts(first, index, SEEN), "the order is taken");
    field.cast(first, index, SEEN);
    let events = field.dropped();
    assert_eq!(
        only_drop(&field, &events, first, SEEN)?,
        TaskEventKind::BuildAbandoned(BuildRejection::Obstructed)
    );
    assert_eq!(
        field.world.entities[&first].ability_uses[usize::from(index)],
        0,
        "nothing was spent"
    );
    assert_eq!(field.dropped_over(5), [], "said once");
    Ok(())
}

/// A cliff with no ramp stands between the caster and its site, further off than it can cast.
#[test]
fn a_cast_no_walk_brings_into_range_says_so() -> TestResult {
    const WALL: u32 = 21;
    let cells = (0..SIDE * SIDE)
        .map(|at| MapCell::default_ground(CliffLevel(u8::from(at % SIDE == WALL))))
        .collect();
    let mut field = Field::on(cells)?;
    let queen = field.queen;
    field.cast(queen, field.rows.queen_spawn, SEEN);
    let events = field.dropped_over(600);
    assert_eq!(
        only_drop(&field, &events, queen, SEEN)?,
        TaskEventKind::Unreachable(TaskPlace::Site)
    );
    assert!(field.world.entities[&queen].order_queue.is_empty());
    assert_eq!(field.tumors(), []);
    Ok(())
}

#[test]
fn a_caster_lost_with_queued_casts_counts_them() -> TestResult {
    let mut field = Field::new()?;
    let queen = field.queen;
    field.cast(queen, field.rows.queen_spawn, FIRST);
    field.step(vec![PlayerCommand {
        player_id: ME,
        entities: vec![queen],
        order: UnitOrder::CastAbility {
            ability_index: field.rows.queen_spawn,
            target_pos: Some(centre((18, 42))),
            target_entity: None,
        },
        queue: true,
    }]);
    field.world.entities.get_mut(&queen).ok_or("no queen")?.hp = SimScalar::ZERO;
    let events = field.dropped_over(2);
    assert_eq!(
        only_drop(&field, &events, queen, FIRST)?,
        TaskEventKind::BuilderLost { further: 1 }
    );
    Ok(())
}
