//! WP1 of plan `2026-12-02-morphs-larva-warpin-power`: the latent morph model (D-4 to D-7 and
//! Amendment 1), through the public tick API on a test catalog.
//!
//! # Responsibility
//! Proves the morph model end to end:
//! - Refusals (unknown target, no eligible source, a missing structure, minerals, gas, supply,
//!   a source already morphing, nothing to cancel) leave the world's checksum unchanged.
//! - A unit morph pays the increment, takes the supply increment at once, becomes its cocoon,
//!   counts down its exact ticks and becomes the target with the same `EntityId`; the supply
//!   ledger holds on every tick.
//! - Life and shields carry over as a fraction of the maximum; `heal_on_finish` fills them.
//! - A cancel returns the spec's share (75 %, rounded down) and the supply and reverts the unit
//!   to its source; with `cancel_kills` the unit dies after a full refund; death refunds nothing.
//! - One command morphs exactly one of several eligible sources, the others byte-equal, and a
//!   second command the next (Amendment 1, V4).
//! - A structure morph is the queue's last job, closes the queue behind it, keeps the supply
//!   its structure provides, refunds 75 % running and all queued, and switches the structure's
//!   archetype at its end.
//! - A cocoon neither attacks nor takes an attack order; a cocoon whose morph lets it walk
//!   walks, and one that may not refuses the move.
//!
//! # How it fits
//! The test catalog is the shipped one less its own morphs, with a morph authored in memory on
//! rows chosen by their data (a mobile armed ground unit, two structures of one shape), never by
//! name (charter §3.3). Costs and vitals are set on the
//! chosen rows so every number is exact.
//!
//! # Invariants
//! - Behaviour is reached through `step`, `process_commands` and `PlayerCommand`; setup may
//!   spawn or edit, never while a test measures.
//! - `validate_supply_ledger` holds and no diagnostic is raised after every step (R-2).

use sim_core::economy::{GameCommandError, GameCommandReceipt};
use sim_core::production::MorphAdmissionError;
use sim_core::{SimWorld, UnitCatalog, UpgradeCatalog};
use sim_map::{CliffLevel, GameMap, MapCell};
use sim_types::Supply;
use sim_types::{
    EntityId, MorphSpec, MoverType, PlayerCommand, PlayerId, PlayerSlot, ShapeKind, SimScalar,
    SimVec2, Tick, TickBundle, UnitOrder, UnitTypeId,
};
use std::error::Error;

type TestResult = Result<(), Box<dyn Error>>;
type Outcome = Result<GameCommandReceipt, GameCommandError>;

const ME: PlayerId = PlayerId(0);
const FOE: PlayerId = PlayerId(1);
const SIDE: u32 = 48;
/// The morph's exact duration: 20.25 ticks, so it takes 21 updates.
const MORPH_TICKS: f64 = 20.25;
const MORPH_UPDATES: u32 = 21;

/// The chosen rows: a unit source, its target and its cocoon; a structure source and target of
/// one shape; and a unit the structure trains.
#[derive(Clone, Copy)]
struct Rows {
    source: UnitTypeId,
    target: UnitTypeId,
    cocoon: UnitTypeId,
    hall: UnitTypeId,
    hall_target: UnitTypeId,
    product: UnitTypeId,
}

struct Field {
    world: SimWorld,
    rows: Rows,
    hall: EntityId,
}

/// Whether `arch` can stand in for a unit of the test: mobile on the ground, armed against
/// ground, selectable, and free of the capabilities a morph refuses or that act by themselves.
fn plain_ground_unit(arch: &sim_core::UnitArchetype) -> bool {
    !matches!(arch.shape, ShapeKind::BuildingDome { .. })
        && arch.default_locomotion.mover_type == MoverType::Ground
        && arch.default_locomotion.max_speed > SimScalar::ZERO
        && arch.ground_weapon.is_some()
        && arch.selectable
        && arch.order_targetable
        && arch.capabilities.hangar.is_none()
        && arch.capabilities.harvester.is_none()
        && arch.capabilities.strike_magazine.is_none()
        && arch.capabilities.death_spawn.is_none()
        && arch.capabilities.barrier.is_none()
        && arch.abilities.is_empty()
        && arch.modes.is_empty()
}

fn load() -> Result<UnitCatalog, Box<dyn Error>> {
    let directory = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/catalog");
    Ok(sim_core::catalog::RuntimeCatalogs::load_from_directory(directory)?.units)
}

/// Removes every shipped morph from `catalog`, the morph-only marks and the power fields a morph
/// switches on (which need a structure morph), so the test authors every morph it runs.
fn strip_morphs(catalog: &mut UnitCatalog) -> TestResult {
    let ids: Vec<UnitTypeId> = catalog.archetypes().map(|a| a.unit_type_id).collect();
    for id in ids {
        let archetype = catalog.get_mut(id)?;
        archetype.capabilities.morphs.clear();
        // An automatic morph's autocast names a morph (plan `2026-12-07-autocast-toggle` D-1).
        archetype
            .capabilities
            .autocasts
            .retain(|autocast| !matches!(autocast.source, sim_types::AutocastSource::Morph(_)));
        archetype
            .capabilities
            .power_sources
            .retain(|source| !source.only_while_morphing);
        archetype.morph_only = false;
    }
    Ok(())
}

/// Chooses the rows and authors the test's numbers on them, on the shipped catalog less its own
/// morphs: the test authors every morph it runs (the shipped command-hall morphs of plan WP2 are
/// proved in `command_hall_morph_tests.rs`).
fn rows(catalog: &mut UnitCatalog) -> Result<Rows, Box<dyn Error>> {
    strip_morphs(catalog)?;
    let units: Vec<UnitTypeId> = catalog
        .archetypes()
        .filter(|a| plain_ground_unit(a))
        .map(|a| a.unit_type_id)
        .take(3)
        .collect();
    let [source, target, cocoon] = units[..] else {
        return Err("three plain ground units".into());
    };
    let domes = |a: &&sim_core::UnitArchetype| matches!(a.shape, ShapeKind::BuildingDome { .. });
    let structures: Vec<_> = catalog.archetypes().filter(domes).collect();
    let (hall, hall_target) = structures
        .iter()
        .enumerate()
        .find_map(|(index, a)| {
            structures[index + 1..]
                .iter()
                .find(|b| b.shape == a.shape)
                .map(|b| (a.unit_type_id, b.unit_type_id))
        })
        .ok_or("two structures of one shape")?;
    let rows = Rows {
        source,
        target,
        cocoon,
        hall,
        hall_target,
        product: cocoon,
    };
    let unit = |catalog: &mut UnitCatalog, id, minerals, gas, food: u32, hp| -> TestResult {
        let a = catalog.get_mut(id)?;
        a.mineral_cost = minerals;
        a.gas_cost = gas;
        a.supply_cost = Supply::whole(food);
        a.supply_provided = Supply::ZERO;
        a.max_hp = SimScalar::from_i32(hp);
        a.max_shields = SimScalar::ZERO;
        a.max_energy = SimScalar::ZERO;
        a.start_energy = SimScalar::ZERO;
        a.hp_regen_per_tick = SimScalar::ZERO;
        a.requires_structures.clear();
        a.build_time_ticks = 1;
        Ok(())
    };
    unit(catalog, source, 50, 25, 2, 100)?;
    unit(catalog, target, 100, 100, 3, 200)?;
    unit(catalog, cocoon, 25, 0, 1, 50)?;
    let slug = |catalog: &UnitCatalog, id| catalog.get(id).map(|a| a.slug.clone());
    let cocoon_slug = slug(catalog, cocoon)?;
    let spec = MorphSpec {
        into: slug(catalog, target)?,
        via: Some(cocoon_slug.clone()),
        ticks: SimScalar::from_num(MORPH_TICKS),
        refund_percent: 75,
        requires_structures: Vec::new(),
        mobile_while_morphing: false,
        heal_on_finish: false,
        queue: false,
        cancel_kills: false,
        back_morph: false,
        requires_upgrades: Vec::new(),
        hatch_range: None,
        hatch_crowd_range: None,
        disables_autocast_ticks: None,
        count: 1,
        random_delay_max_ticks: SimScalar::ZERO,
        to_selection: false,
    };
    catalog.get_mut(source)?.capabilities.morphs = vec![spec.clone()];
    let hall_spec = MorphSpec {
        into: slug(catalog, hall_target)?,
        via: None,
        queue: true,
        ..spec
    };
    let h = catalog.get_mut(hall)?;
    h.mineral_cost = 400;
    h.gas_cost = 0;
    h.supply_provided = Supply::whole(20);
    h.max_hp = SimScalar::from_i32(1000);
    h.max_shields = SimScalar::ZERO;
    h.max_energy = SimScalar::ZERO;
    h.start_energy = SimScalar::ZERO;
    h.hp_regen_per_tick = SimScalar::ZERO;
    h.trains_units = vec![cocoon_slug];
    h.researches_upgrades.clear();
    h.capabilities.morphs = vec![hall_spec];
    let t = catalog.get_mut(hall_target)?;
    t.mineral_cost = 550;
    t.gas_cost = 150;
    t.supply_provided = Supply::whole(22);
    t.max_hp = SimScalar::from_i32(2000);
    t.max_shields = SimScalar::ZERO;
    t.max_energy = SimScalar::from_i32(200);
    t.start_energy = SimScalar::from_i32(50);
    t.hp_regen_per_tick = SimScalar::ZERO;
    catalog.validate_production_references()?;
    Ok(rows)
}

fn point(x: i32, y: i32) -> SimVec2 {
    SimVec2::new(SimScalar::from_i32(x), SimScalar::from_i32(y))
}

impl Field {
    /// A flat world with the test catalog, `edit` applied to it, and a completed hall of the
    /// player's (20 supply) far from the units' spots.
    fn with(edit: impl FnOnce(&mut UnitCatalog, Rows)) -> Result<Self, Box<dyn Error>> {
        let mut catalog = load()?;
        let rows = rows(&mut catalog)?;
        edit(&mut catalog, rows);
        let map = GameMap::new(SIDE, SIDE, MapCell::default_ground(CliffLevel(0)))?;
        let mut world = SimWorld::with_catalogs(map, 77, catalog, UpgradeCatalog::default())?;
        let hall = world.spawn_structure(rows.hall, ME, 36, 36)?;
        Ok(Self { world, rows, hall })
    }

    fn new() -> Result<Self, Box<dyn Error>> {
        Self::with(|_, _| {})
    }

    fn spawn(&mut self, unit: UnitTypeId, at: SimVec2) -> Result<EntityId, Box<dyn Error>> {
        Ok(self.world.spawn_unit(unit, ME, at)?)
    }

    fn resources(&self) -> sim_core::PlayerResources {
        self.world.player_resources[PlayerSlot::ALL[0]]
    }

    /// Steps one tick with `commands`, checks the ledger and the diagnostics, and returns the
    /// game command outcomes of the tick.
    fn step(&mut self, commands: Vec<PlayerCommand>) -> Result<Vec<Outcome>, Box<dyn Error>> {
        self.world.step(&TickBundle {
            tick: Tick(self.world.current_tick + 1),
            commands,
            state_checksum: None,
        });
        self.world.validate_supply_ledger()?;
        assert_eq!(self.world.diagnostics(), [], "no diagnostic");
        Ok(self
            .world
            .game_command_outcomes()
            .iter()
            .map(|outcome| outcome.result.clone())
            .collect())
    }

    fn idle(&mut self, ticks: u32) -> TestResult {
        for _ in 0..ticks {
            self.step(Vec::new())?;
        }
        Ok(())
    }

    /// Steps one tick with `order` to `entities` and returns its outcome.
    fn order(
        &mut self,
        entities: &[EntityId],
        order: UnitOrder,
    ) -> Result<Outcome, Box<dyn Error>> {
        let outcomes = self.step(vec![PlayerCommand {
            player_id: ME,
            entities: entities.to_vec(),
            order,
            queue: false,
        }])?;
        outcomes
            .into_iter()
            .last()
            .ok_or_else(|| "an outcome".into())
    }

    fn morph(
        &mut self,
        entities: &[EntityId],
        into: UnitTypeId,
    ) -> Result<Outcome, Box<dyn Error>> {
        self.order(entities, UnitOrder::Morph { into })
    }

    /// Runs `order` through the command phase alone and asserts it was refused with `expected`
    /// and changed nothing.
    fn refused(&mut self, entities: &[EntityId], order: UnitOrder, expected: GameCommandError) {
        let before = self.world.compute_checksum();
        self.world.process_commands(&TickBundle {
            tick: Tick(self.world.current_tick + 1),
            commands: vec![PlayerCommand {
                player_id: ME,
                entities: entities.to_vec(),
                order,
                queue: false,
            }],
            state_checksum: None,
        });
        let outcome = self.world.drain_game_command_outcomes().next_back();
        assert_eq!(outcome.map(|o| o.result), Some(Err(expected)));
        assert_eq!(
            self.world.compute_checksum(),
            before,
            "a refusal changes nothing"
        );
    }

    fn kind(&self, id: EntityId) -> UnitTypeId {
        self.world.entities[&id].unit_type_id
    }
}

/// Refusals leave the world's checksum unchanged.
#[test]
fn refusals_change_nothing() -> TestResult {
    let mut f = Field::new()?;
    let rows = f.rows;
    let unit = f.spawn(rows.source, point(10, 10))?;
    let other = f.spawn(rows.target, point(14, 10))?;
    f.refused(
        &[unit],
        UnitOrder::Morph {
            into: UnitTypeId(u16::MAX),
        },
        MorphAdmissionError::UnknownTarget(UnitTypeId(u16::MAX)).into(),
    );
    f.refused(
        &[other],
        UnitOrder::Morph { into: rows.target },
        MorphAdmissionError::NoEligibleSource.into(),
    );
    f.refused(
        &[unit],
        UnitOrder::CancelMorph,
        MorphAdmissionError::NothingToCancel.into(),
    );
    let required = f.world.catalog.get(rows.hall_target)?.slug.clone();
    f.world.catalog.get_mut(rows.source)?.capabilities.morphs[0].requires_structures =
        vec![required];
    f.refused(
        &[unit],
        UnitOrder::Morph { into: rows.target },
        MorphAdmissionError::MissingPrerequisite(rows.hall_target).into(),
    );
    f.world.catalog.get_mut(rows.source)?.capabilities.morphs[0]
        .requires_structures
        .clear();
    let slot = PlayerSlot::ALL[0];
    let saved = f.resources();
    f.world.player_resources[slot].minerals = 49;
    f.refused(
        &[unit],
        UnitOrder::Morph { into: rows.target },
        MorphAdmissionError::Minerals {
            required: 50,
            available: 49,
        }
        .into(),
    );
    f.world.player_resources[slot] = saved;
    f.world.player_resources[slot].gas = 74;
    f.refused(
        &[unit],
        UnitOrder::Morph { into: rows.target },
        MorphAdmissionError::Gas {
            required: 75,
            available: 74,
        }
        .into(),
    );
    f.world.player_resources[slot] = saved;
    // Fill the supply: the two units hold 2 + 3 of the hall's 20.
    let used = f.resources().supply_used;
    let filler = f.world.catalog.get_mut(rows.cocoon)?;
    filler.supply_cost = Supply::whole(20).checked_sub(used).ok_or("room")?;
    f.spawn(rows.cocoon, point(10, 30))?;
    f.refused(
        &[unit],
        UnitOrder::Morph { into: rows.target },
        MorphAdmissionError::Supply {
            used: Supply::whole(20),
            required: Supply::ONE,
            capacity: Supply::whole(20),
        }
        .into(),
    );
    // A foreign recipient refuses the whole command.
    let foe = f.world.spawn_unit(rows.source, FOE, point(30, 10))?;
    f.refused(
        &[unit, foe],
        UnitOrder::Morph { into: rows.target },
        GameCommandError::ForeignRecipient(foe),
    );
    Ok(())
}

/// D-5: pay, supply at once, the cocoon, the exact countdown, the target with the same id.
#[test]
fn a_unit_morph_pays_counts_down_and_keeps_its_id() -> TestResult {
    let mut f = Field::new()?;
    let rows = f.rows;
    let unit = f.spawn(rows.source, point(10, 10))?;
    let before = f.resources();
    assert_eq!(
        f.morph(&[unit], rows.target)?,
        Ok(GameCommandReceipt::Accepted { recipients: 1 })
    );
    let paid = f.resources();
    assert_eq!(paid.minerals, before.minerals - 50);
    assert_eq!(paid.gas, before.gas - 75);
    assert_eq!(
        Some(paid.supply_used),
        before.supply_used.checked_add(Supply::ONE)
    );
    assert_eq!(f.kind(unit), rows.cocoon, "the unit is its cocoon");
    let progress = f.world.entities[&unit].morph().copied().ok_or("morphing")?;
    assert_eq!(progress.source, rows.source);
    assert_eq!(progress.target, rows.target);
    assert_eq!(progress.total, SimScalar::from_num(MORPH_TICKS));
    // The admitting tick counted once; the morph finishes on its 21st update.
    f.idle(MORPH_UPDATES - 2)?;
    assert_eq!(f.kind(unit), rows.cocoon);
    assert_eq!(
        f.world.entities[&unit].morph().map(|m| m.remaining),
        Some(SimScalar::from_num(MORPH_TICKS) - SimScalar::from_i32(20))
    );
    // A turret entry would belong to the old archetype's weapon: the switch releases it (R-1).
    let enemy = f.world.spawn_unit(rows.source, FOE, point(30, 30))?;
    f.world.tracked_targets.set(unit, enemy);
    f.idle(1)?;
    assert_eq!(f.kind(unit), rows.target, "the same id is now the target");
    assert_eq!(f.world.tracked_targets.get(unit), None);
    assert!(!f.world.entities[&unit].is_morphing());
    assert_eq!(
        f.world.entities[&unit].captured_supply_used,
        Supply::whole(3)
    );
    assert_eq!(f.resources().supply_used, paid.supply_used);
    assert_eq!(f.resources().minerals, paid.minerals);
    Ok(())
}

/// V1: life carries over as a fraction of the maximum, through the cocoon and into the target;
/// `heal_on_finish` fills it.
#[test]
fn vitals_carry_by_fraction_and_heal_fills_them() -> TestResult {
    for heal in [false, true] {
        let mut f = Field::with(|catalog, rows| {
            if let Ok(a) = catalog.get_mut(rows.source) {
                a.capabilities.morphs[0].heal_on_finish = heal;
            }
        })?;
        let rows = f.rows;
        let unit = f.spawn(rows.source, point(10, 10))?;
        f.world.entities.get_mut(&unit).ok_or("unit")?.hp = SimScalar::from_i32(40);
        f.morph(&[unit], rows.target)?.map_err(|e| format!("{e}"))?;
        assert_eq!(
            f.world.entities[&unit].hp,
            SimScalar::from_i32(20),
            "40 % of 50"
        );
        f.idle(MORPH_UPDATES)?;
        let expected = if heal { 200 } else { 80 };
        assert_eq!(f.world.entities[&unit].hp, SimScalar::from_i32(expected));
        assert_eq!(f.world.entities[&unit].max_hp, SimScalar::from_i32(200));
    }
    Ok(())
}

/// D-5: a cancel returns 75 % rounded down and the supply, and reverts the unit.
#[test]
fn a_cancel_refunds_its_share_and_reverts() -> TestResult {
    let mut f = Field::new()?;
    let rows = f.rows;
    let unit = f.spawn(rows.source, point(10, 10))?;
    let before = f.resources();
    f.morph(&[unit], rows.target)?.map_err(|e| format!("{e}"))?;
    f.world.entities.get_mut(&unit).ok_or("unit")?.hp = SimScalar::from_i32(25);
    f.idle(5)?;
    assert_eq!(
        f.order(&[unit], UnitOrder::CancelMorph)?,
        Ok(GameCommandReceipt::Refunded {
            minerals: 37,
            gas: 56
        })
    );
    let after = f.resources();
    assert_eq!(after.minerals, before.minerals - 50 + 37);
    assert_eq!(after.gas, before.gas - 75 + 56);
    assert_eq!(after.supply_used, before.supply_used);
    assert_eq!(f.kind(unit), rows.source);
    assert!(!f.world.entities[&unit].is_morphing());
    assert_eq!(
        f.world.entities[&unit].hp,
        SimScalar::from_i32(50),
        "half of 50, half of 100"
    );
    Ok(())
}

/// Amendment 1 D-9: a morph with `cancel_kills` dies on cancel after its refund; and D-5: a
/// morphing unit that dies refunds nothing and releases its supply with the reap.
#[test]
fn a_killing_cancel_and_a_death_while_morphing() -> TestResult {
    let mut f = Field::with(|catalog, rows| {
        if let Ok(a) = catalog.get_mut(rows.source) {
            a.capabilities.morphs[0].cancel_kills = true;
            a.capabilities.morphs[0].refund_percent = 100;
        }
    })?;
    let rows = f.rows;
    let unit = f.spawn(rows.source, point(10, 10))?;
    let doomed = f.spawn(rows.source, point(14, 10))?;
    let before = f.resources();
    f.morph(&[unit], rows.target)?.map_err(|e| format!("{e}"))?;
    f.morph(&[doomed], rows.target)?
        .map_err(|e| format!("{e}"))?;
    assert_eq!(
        f.order(&[unit], UnitOrder::CancelMorph)?,
        Ok(GameCommandReceipt::Refunded {
            minerals: 50,
            gas: 75
        })
    );
    assert!(!f.world.entities.contains_key(&unit), "the egg died");
    // The other dies while morphing: nothing returns but its supply.
    f.world.entities.get_mut(&doomed).ok_or("doomed")?.hp = SimScalar::ZERO;
    f.idle(1)?;
    assert!(!f.world.entities.contains_key(&doomed));
    let after = f.resources();
    assert_eq!(after.minerals, before.minerals - 50);
    assert_eq!(after.gas, before.gas - 75);
    assert_eq!(
        Some(after.supply_used),
        before.supply_used.checked_sub(Supply::whole(4)),
        "both units' 2 left"
    );
    Ok(())
}

/// Amendment 1 (V4): one command morphs one of three eligible sources, the others unchanged; a
/// second command morphs the next.
#[test]
fn one_command_morphs_one_source() -> TestResult {
    let mut f = Field::new()?;
    let rows = f.rows;
    let units = [
        f.spawn(rows.source, point(10, 10))?,
        f.spawn(rows.source, point(14, 10))?,
        f.spawn(rows.source, point(18, 10))?,
    ];
    // The movement pipeline's clocks run on in every unit.
    let snapshot = |f: &Field, id: EntityId| {
        let mut entity = f.world.entities[&id].clone();
        entity.cleanroom = sim_core::movement::cleanroom::memory::CleanroomMemory::default();
        format!("{entity:?}")
    };
    let others = [snapshot(&f, units[1]), snapshot(&f, units[2])];
    f.morph(&units, rows.target)?.map_err(|e| format!("{e}"))?;
    assert!(f.world.entities[&units[0]].is_morphing());
    // The two others stood still and idle: they are what they were but for the tick count.
    for (id, before) in units[1..].iter().zip(&others) {
        assert!(!f.world.entities[id].is_morphing());
        assert_eq!(&snapshot(&f, *id), before);
    }
    f.morph(&units, rows.target)?.map_err(|e| format!("{e}"))?;
    assert!(f.world.entities[&units[1]].is_morphing());
    assert!(!f.world.entities[&units[2]].is_morphing());
    Ok(())
}

/// D-6: a structure morph is the queue's last job, closes the queue, keeps the supply it
/// provides, refunds 75 % running and all queued, and switches the structure at its end.
#[test]
fn a_structure_morph_is_the_last_job() -> TestResult {
    let mut f = Field::with(|catalog, rows| {
        if let Ok(product) = catalog.get_mut(rows.product) {
            product.build_time_ticks = 10;
        }
    })?;
    let rows = f.rows;
    let hall = f.hall;
    let start = f.resources();
    assert_eq!(start.supply_max, Supply::whole(20));
    // A training job first, then the morph behind it.
    f.world.try_queue_production(ME, &[hall], rows.product)?;
    let queued = f.resources();
    assert_eq!(
        f.morph(&[hall], rows.hall_target)?,
        Ok(GameCommandReceipt::Accepted { recipients: 1 })
    );
    let queue = &f.world.entities[&hall].production_queue;
    assert_eq!(queue.len(), 2);
    assert_eq!(
        queue.back().map(|job| job.item),
        Some(sim_core::production::ProductionItem::Morph(
            rows.hall_target
        ))
    );
    assert_eq!(f.resources().minerals, queued.minerals - 150);
    assert_eq!(f.resources().gas, queued.gas - 150);
    // Nothing is admitted behind it.
    assert_eq!(
        f.world.try_queue_production(ME, &[hall], rows.product),
        Err(sim_core::production::ProductionAdmissionError::NoEligibleProducer)
    );
    assert_eq!(f.world.entities[&hall].production_queue.len(), 2);
    assert_eq!(
        f.morph(&[hall], rows.hall_target)?,
        Err(MorphAdmissionError::AlreadyMorphing(hall).into())
    );
    // Cancelled while queued, it returns all.
    let before_cancel = f.resources();
    assert_eq!(
        f.order(&[hall], UnitOrder::CancelMorph)?,
        Ok(GameCommandReceipt::Refunded {
            minerals: 150,
            gas: 150
        })
    );
    assert_eq!(f.resources().minerals, before_cancel.minerals + 150);
    // Queued again, it runs once the training job is done; cancelled running, it returns 75 %.
    f.morph(&[hall], rows.hall_target)?
        .map_err(|e| format!("{e}"))?;
    f.idle(10)?;
    let front = f.world.entities[&hall].production_queue.front().copied();
    assert_eq!(
        front.map(|job| (job.item, job.in_production)),
        Some((
            sim_core::production::ProductionItem::Morph(rows.hall_target),
            true
        ))
    );
    assert_eq!(
        f.resources().supply_max,
        Supply::whole(20),
        "the hall still provides its supply"
    );
    assert_eq!(
        f.order(&[hall], UnitOrder::CancelMorph)?,
        Ok(GameCommandReceipt::Refunded {
            minerals: 112,
            gas: 112
        })
    );
    assert_eq!(f.kind(hall), rows.hall);
    // Run to the end: the structure becomes the target, its life by fraction, its start energy.
    f.world.entities.get_mut(&hall).ok_or("hall")?.hp = SimScalar::from_i32(500);
    f.morph(&[hall], rows.hall_target)?
        .map_err(|e| format!("{e}"))?;
    f.idle(MORPH_UPDATES - 2)?;
    assert_eq!(f.kind(hall), rows.hall);
    f.idle(1)?;
    assert_eq!(f.kind(hall), rows.hall_target);
    let hall_now = &f.world.entities[&hall];
    assert!(hall_now.production_queue.is_empty());
    assert_eq!(
        hall_now.hp,
        SimScalar::from_i32(1000),
        "half of 1000, half of 2000"
    );
    assert_eq!(hall_now.energy, SimScalar::from_i32(50));
    assert_eq!(hall_now.captured_supply_provided, Supply::whole(22));
    assert_eq!(f.resources().supply_max, Supply::whole(22));
    Ok(())
}

/// D-5: a cocoon does not attack and takes no attack order, while an unmorphing twin does.
#[test]
fn a_cocoon_does_not_attack() -> TestResult {
    let mut hits = Vec::new();
    for morphing in [false, true] {
        let mut f = Field::with(|catalog, rows| {
            if let Ok(a) = catalog.get_mut(rows.source) {
                // No cocoon: the unit keeps its own weapon while it morphs.
                a.capabilities.morphs[0].via = None;
                a.capabilities.morphs[0].ticks = SimScalar::from_i32(1000);
            }
        })?;
        let rows = f.rows;
        let unit = f.spawn(rows.source, point(10, 10))?;
        let gap = {
            let a = f.world.catalog.get(rows.source)?;
            a.collision_radius * SimScalar::from_i32(2) + SimScalar::from_num(0.25)
        };
        let enemy = f.world.spawn_unit(
            rows.source,
            FOE,
            SimVec2::new(SimScalar::from_i32(10) + gap, SimScalar::from_i32(10)),
        )?;
        f.world.entities.get_mut(&enemy).ok_or("enemy")?.max_hp = SimScalar::from_i32(100_000);
        f.world.entities.get_mut(&enemy).ok_or("enemy")?.hp = SimScalar::from_i32(100_000);
        if morphing {
            f.morph(&[unit], rows.target)?.map_err(|e| format!("{e}"))?;
            assert_eq!(
                f.order(&[unit], UnitOrder::attack(enemy))?,
                Err(GameCommandError::MorphingRecipient(unit))
            );
        } else {
            f.step(vec![PlayerCommand {
                player_id: ME,
                entities: vec![unit],
                order: UnitOrder::attack(enemy),
                queue: false,
            }])?;
        }
        f.idle(100)?;
        hits.push(f.world.entities[&enemy].hp < SimScalar::from_i32(100_000));
    }
    assert_eq!(
        hits,
        [true, false],
        "the twin hits, the morphing unit does not"
    );
    Ok(())
}

/// D-5: a cocoon whose morph lets it walk walks; one whose morph does not refuses the move.
#[test]
fn only_a_mobile_cocoon_walks() -> TestResult {
    for mobile in [true, false] {
        let mut f = Field::with(|catalog, rows| {
            if let Ok(a) = catalog.get_mut(rows.source) {
                a.capabilities.morphs[0].mobile_while_morphing = mobile;
                a.capabilities.morphs[0].ticks = SimScalar::from_i32(1000);
            }
        })?;
        let rows = f.rows;
        let unit = f.spawn(rows.source, point(10, 10))?;
        f.morph(&[unit], rows.target)?.map_err(|e| format!("{e}"))?;
        let start = f.world.entities[&unit].position;
        let outcome = f.step(vec![PlayerCommand {
            player_id: ME,
            entities: vec![unit],
            order: UnitOrder::Move {
                target: point(10, 25),
            },
            queue: false,
        }])?;
        f.idle(40)?;
        let moved = f.world.entities[&unit].position != start;
        assert_eq!(moved, mobile, "mobile {mobile}");
        if !mobile {
            assert_eq!(
                outcome.last().cloned(),
                Some(Err(GameCommandError::MorphingRecipient(unit)))
            );
        }
    }
    Ok(())
}
