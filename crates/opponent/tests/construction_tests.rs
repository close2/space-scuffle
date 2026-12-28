//! Every structure a worker can raise, ordered as a player orders it, gets finished.
//!
//! # Responsibility
//! Plays the building half of a match for one player on every shipped two-player map with every
//! start loadout: all workers stay selected and mine, and every structure they can raise is
//! ordered with that one selection, a few seconds apart, close to the hall. A foundation, once
//! laid, must be complete within its build time and a short allowance. The owner's report behind
//! it: each next building took the builder off the one before, which then stood at some per cent.
//!
//! # How it fits
//! It lives here because `arena` builds whole matches on the shipped maps. No opponent plays.
//!
//! # Invariants
//! - Setup sets the bank, adds workers, and places supply structures and the prerequisites no
//!   worker can raise.
//!   Everything else happens through the commands the client sends.
//! - No structure or faction is named: the catalog says what a worker can raise.

#![allow(clippy::expect_used, clippy::panic)]

#[path = "support/arena.rs"]
mod arena;

use arena::{loadouts, map_named, AnyError, Arena};
use sim_core::economy::TaskEventKind;
use sim_core::UnitArchetype;
use sim_map::CellFlags;
use sim_types::{
    EntityId, PlayerCommand, PlayerId, PlayerSlot, ResourceKind, ResourceNodeId, ShapeKind,
    SimScalar, SimVec2, Supply, UnitOrder, UnitTypeId,
};
use std::collections::{BTreeMap, BTreeSet};

type TestResult = Result<(), AnyError>;

const ME: PlayerId = PlayerId(0);
const MAPS: [&str; 4] = [
    "sunken_quarry",
    "twin_terraces",
    "default_arena",
    "showcase_canyon",
];

/// Workers added to the start's own: enough that a faction whose builders become their buildings
/// does not run out, and a crowd round every builder.
const MORE_WORKERS: usize = 24;

/// Ticks between two building orders: three seconds, less than any structure takes to build.
const ORDER_PERIOD: u32 = 75;

/// Ticks a foundation may take beyond its build time. A crowd may push a builder out of reach,
/// and it walks back.
const PUSHED_TICKS: u32 = 200;

/// Ticks within which everything must stand.
const LIMIT: u32 = 16_000;

/// Cells round the hall in which sites are sought.
const REACH: u32 = 24;

/// Whether a structure of `kind` at `site` leaves a lane one cell wide all round. Without lanes one
/// of everything walls the mining crew in behind its minerals, which is the player's fault. An
/// extractor has no choice of site.
fn leaves_a_lane(arena: &Arena, kind: UnitTypeId, (left, bottom): (u32, u32)) -> bool {
    let Ok(archetype) = arena.world.catalog.get(kind) else {
        return false;
    };
    let ShapeKind::BuildingDome {
        footprint_w,
        footprint_h,
        ..
    } = archetype.shape
    else {
        return false;
    };
    let (right, top) = (
        left + u32::from(footprint_w),
        bottom + u32::from(footprint_h),
    );
    let map = &arena.world.map;
    let open = |x, y| {
        // Beyond the map's edge there is nothing to wall off.
        map.cell(x, y).map_or(true, |cell| {
            cell.occupying_structure.is_none() && cell.flags.contains(CellFlags::GROUND_PATHABLE)
        })
    };
    // An extractor stands on its geyser, and a module touches the building it serves.
    archetype.capabilities.is_gas_extractor
        || archetype.capabilities.extra_lines.is_some()
        || (left.saturating_sub(1)..=right)
            .all(|x| (bottom.saturating_sub(1)..=top).all(|y| open(x, y)))
}

/// The free sites of `kind` round `hall`, nearest first.
fn sites(arena: &Arena, kind: UnitTypeId, hall: SimVec2) -> Vec<(u32, u32)> {
    let cell = |value: SimScalar| u32::try_from(value.raw() >> 32).unwrap_or(0);
    let (hall_x, hall_y) = (cell(hall.x), cell(hall.y));
    let mut found = Vec::new();
    for y in hall_y.saturating_sub(REACH)..hall_y + REACH {
        for x in hall_x.saturating_sub(REACH)..hall_x + REACH {
            if arena.world.preview_site(ME, kind, x, y).is_ok()
                && leaves_a_lane(arena, kind, (x, y))
            {
                let away = x.abs_diff(hall_x).pow(2) + y.abs_diff(hall_y).pow(2);
                found.push((away, (x, y)));
            }
        }
    }
    found.sort_unstable();
    found.into_iter().map(|(_, site)| site).collect()
}

/// The living workers of the player, those inside a building left out as a drag box leaves them.
fn workers(arena: &Arena, kind: UnitTypeId) -> Vec<EntityId> {
    let units = arena.world.entities.values();
    units
        .filter(|unit| unit.owner == ME && unit.unit_type_id == kind)
        .filter(|unit| unit.is_alive() && !unit.is_hidden())
        .map(|unit| unit.id)
        .collect()
}

/// Gives `order` to `entities` on the tick decided for.
fn give(arena: &mut Arena, entities: Vec<EntityId>, order: UnitOrder) {
    arena.add([PlayerCommand {
        player_id: ME,
        entities,
        order,
        queue: false,
    }]);
}

/// The player's side of one match, and what it has built.
struct Site {
    arena: Arena,
    hall: SimVec2,
    worker: UnitTypeId,
    /// What the workers can raise.
    kinds: Vec<UnitArchetype>,
    /// The structures that stood at the start.
    given: BTreeSet<EntityId>,
    /// The tick each foundation was first seen on.
    laid: BTreeMap<EntityId, u32>,
    /// Why builders gave orders up, as `tick unit reason`.
    given_up: Vec<String>,
    /// Orders given for each kind.
    tries: BTreeMap<UnitTypeId, usize>,
}

impl Site {
    fn open(map: &str, loadout: &str) -> Result<Self, AnyError> {
        let mut arena = Arena::on(&map_named(map)?, [loadout, loadout], &[], 7)?;
        let bank = &mut arena.world.player_resources[PlayerSlot::ALL[0]];
        (bank.minerals, bank.gas) = (50_000, 50_000);
        let world = &arena.world;
        let mine = || world.entities.values().filter(|unit| unit.owner == ME);
        let hall = mine()
            .find(|unit| world.map.structures().contains_key(&unit.id))
            .ok_or("no hall")?
            .position;
        let (worker, from) = mine()
            .find_map(|unit| {
                let archetype = world.catalog.get(unit.unit_type_id).ok()?;
                let builds = archetype.capabilities.can_construct();
                builds.then_some((archetype.clone(), unit.position))
            })
            .ok_or("no worker")?;
        let kinds: Vec<UnitArchetype> = world
            .catalog
            .archetypes()
            .filter(|kind| worker.can_raise(kind) && !kind.morph_only)
            .cloned()
            .collect();
        for _ in 0..MORE_WORKERS {
            arena.world.spawn_unit(worker.unit_type_id, ME, from)?;
        }
        let needed: BTreeSet<&String> = kinds.iter().flat_map(|k| &k.requires_structures).collect();
        for slug in needed {
            if kinds.iter().any(|kind| kind.slug == *slug) {
                continue;
            }
            let kind = arena.world.catalog.id_by_slug(slug).ok_or("no such slug")?;
            let owned = |unit: &sim_core::Entity| unit.owner == ME && unit.unit_type_id == kind;
            if !arena.world.entities.values().any(owned) {
                let free = sites(&arena, kind, hall);
                let &(x, y) = free.last().ok_or("no site for a prerequisite")?;
                arena.world.spawn_structure(kind, ME, x, y)?;
            }
        }
        // A base some minutes old has several supply structures, which for one faction are also
        // the ground the others may stand on: without them it runs out of powered sites.
        let supplies = |kind: &&UnitArchetype| {
            kind.supply_provided > Supply::ZERO && !kind.is_resource_dropoff
        };
        for kind in kinds.iter().filter(supplies) {
            for eighth in 0..8 {
                let free = sites(&arena, kind.unit_type_id, hall);
                let &(x, y) = free.get(free.len() * eighth / 8).ok_or("no site")?;
                arena.world.spawn_structure(kind.unit_type_id, ME, x, y)?;
            }
        }
        let given = arena.world.map.structures().keys().copied().collect();
        Ok(Self {
            arena,
            hall,
            worker: worker.unit_type_id,
            kinds,
            given,
            laid: BTreeMap::new(),
            given_up: Vec::new(),
            tries: BTreeMap::new(),
        })
    }

    /// Whether the player owns a complete structure of `slug`.
    fn owns(&self, slug: &str) -> bool {
        let world = &self.arena.world;
        world.entities.values().any(|unit| {
            unit.owner == ME
                && unit.is_completed
                && world.map.structures().contains_key(&unit.id)
                && world
                    .catalog
                    .get(unit.unit_type_id)
                    .is_ok_and(|a| a.slug == slug)
        })
    }

    /// Whether the player has raised, or begun, a `kind` of its own.
    fn begun(&self, kind: UnitTypeId) -> bool {
        self.laid.keys().any(|id| {
            let built = self.arena.world.entities.get(id);
            built.is_some_and(|built| built.unit_type_id == kind)
        })
    }

    /// Whether the structure `id` stands complete.
    fn finished(&self, id: EntityId) -> bool {
        let built = self.arena.world.entities.get(&id);
        built.is_some_and(|built| built.is_completed)
    }

    /// Orders the next structure that can be started, with every worker selected.
    fn order_next(&mut self) -> TestResult {
        let ordered = |kind: UnitTypeId| {
            self.arena.world.entities.values().any(|unit| {
                unit.order_queue.iter().any(|order| {
                    matches!(order, UnitOrder::Build { structure_type, .. } if *structure_type == kind)
                })
            })
        };
        let next = self.kinds.iter().find_map(|kind| {
            let ready = !self.begun(kind.unit_type_id)
                && !ordered(kind.unit_type_id)
                && kind.requires_structures.iter().all(|s| self.owns(s));
            let free = ready.then(|| sites(&self.arena, kind.unit_type_id, self.hall))?;
            // Another site each time: a player looks for a better one when a crowd stands there.
            let tried = self.tries.get(&kind.unit_type_id).copied().unwrap_or(0);
            let site = *free.get((tried * 11 + 3) % free.len().max(1))?;
            Some((kind.unit_type_id, site))
        });
        let Some((structure_type, (cell_x, cell_y))) = next else {
            return Ok(());
        };
        let tries = self.tries.entry(structure_type).or_default();
        *tries += 1;
        if *tries > 8 {
            let why = &self.given_up;
            return Err(
                format!("{structure_type:?} could not be started in 8 tries: {why:?}").into(),
            );
        }
        let selected = workers(&self.arena, self.worker);
        let order = UnitOrder::Build {
            structure_type,
            cell_x,
            cell_y,
        };
        give(&mut self.arena, selected, order);
        Ok(())
    }

    /// Notes new foundations and fails on one that stands unfinished for too long.
    fn check(&mut self) -> TestResult {
        let world = &self.arena.world;
        for event in world.task_events() {
            if event.owner == ME && !matches!(event.kind, TaskEventKind::StructureCompleted { .. })
            {
                let (tick, unit, kind) = (event.tick, event.entity, &event.kind);
                self.given_up.push(format!("{tick:?} {unit:?} {kind:?}"));
            }
        }
        for &id in world.map.structures().keys() {
            let Some(built) = world.entities.get(&id).filter(|built| built.owner == ME) else {
                continue;
            };
            if self.given.contains(&id) {
                continue;
            }
            let laid = *self.laid.entry(id).or_insert(world.current_tick);
            let Some(record) = built.construction else {
                continue;
            };
            if world.current_tick > laid + record.total_ticks + PUSHED_TICKS {
                let slug = &world.catalog.get(built.unit_type_id)?.slug;
                let done = 100 * (record.total_ticks - record.remaining_ticks) / record.total_ticks;
                return Err(format!("{slug}, laid on tick {laid}, stands at {done} %").into());
            }
        }
        Ok(())
    }

    /// Builds one of everything.
    fn play(&mut self) -> TestResult {
        let world = &self.arena.world;
        let nodes = (0_u32..).zip(world.map.resources());
        let minerals = nodes
            .filter(|(_, node)| node.kind == ResourceKind::Mineral)
            .min_by_key(|(_, node)| (node.pos - self.hall).length())
            .map(|(index, _)| ResourceNodeId(index))
            .ok_or("no minerals")?;
        self.arena.decide();
        let everyone = workers(&self.arena, self.worker);
        give(
            &mut self.arena,
            everyone,
            UnitOrder::Harvest { target: minerals },
        );
        while self.arena.world.current_tick < LIMIT {
            self.arena.step()?;
            self.check()?;
            self.arena.decide();
            if self.arena.world.current_tick.is_multiple_of(ORDER_PERIOD) {
                if self.kinds.iter().all(|kind| self.begun(kind.unit_type_id))
                    && self.laid.keys().all(|id| self.finished(*id))
                {
                    return Ok(());
                }
                self.order_next()?;
            }
        }
        let missing = self
            .kinds
            .iter()
            .filter(|kind| !self.begun(kind.unit_type_id));
        let missing: Vec<String> = missing
            .map(|kind| {
                let free = sites(&self.arena, kind.unit_type_id, self.hall).len();
                let tried = self.tries.get(&kind.unit_type_id).unwrap_or(&0);
                format!("{} ({free} sites, {tried} tries)", kind.slug)
            })
            .collect();
        let why = &self.given_up;
        Err(format!("not started by tick {LIMIT}: {missing:?}, given up: {why:?}").into())
    }
}

#[test]
fn every_structure_a_worker_can_raise_is_finished_on_every_map() -> TestResult {
    let loadouts = loadouts()?;
    let failures: Vec<String> = std::thread::scope(|scope| {
        let matches = MAPS.iter().flat_map(|map| {
            loadouts.iter().map(move |loadout| {
                scope.spawn(move || {
                    Site::open(map, loadout)
                        .and_then(|mut site| site.play())
                        .err()
                        .map(|error| format!("{map}, {loadout}: {error}"))
                })
            })
        });
        let running: Vec<_> = matches.collect();
        running
            .into_iter()
            .filter_map(|run| {
                run.join()
                    .expect("invariant: a match reports, never panics")
            })
            .collect()
    });
    assert!(failures.is_empty(), "{failures:#?}");
    Ok(())
}
