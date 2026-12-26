//! The Nexus analogue's Time Surge (5.0.14 Chrono Boost, `ChronoBoostEnergyCost`) and the
//! production rate of a status behind it, on the shipped catalogs.
//!
//! # Responsibility
//! - The authored values: 50 energy, the whole map, 500 ticks at rate 1.5.
//! - A queue of units, a research and a warp gate's recharge under it, to the tick: a boost that
//!   starts and ends inside an item, one that spans items, and one cast again while it runs.
//! - The refused targets: another player's, unfinished, one that produces nothing, and a caster
//!   without the energy; each costs nothing.
//!
//! # How it fits
//! Rows are found by their `sc2_analogue`, never by slug (charter §3.3). Every cast goes through
//! `SimWorld::step` as a `PlayerCommand`.

use sim_core::{SimWorld, UnitArchetype};
use sim_map::{CliffLevel, GameMap, MapCell};
use sim_types::{
    AbilityEffectSpec, EntityId, PlayerCommand, PlayerId, PlayerSlot, PlayerView, SimScalar,
    SimVec2, Tick, TickBundle, UnitOrder, UnitTypeId,
};
use std::error::Error;

type Outcome<T> = Result<T, Box<dyn Error>>;
type TestResult = Outcome<()>;

const ME: PlayerId = PlayerId(0);
const FOE: PlayerId = PlayerId(1);
/// Ticks one cast lasts: 28 Normal seconds.
const BOOST: u32 = 500;

fn analogue(archetype: &UnitArchetype) -> &str {
    archetype
        .sc2_analogue()
        .and_then(|analogue| analogue.split(" (").next())
        .unwrap_or_default()
}

/// A flat world with a rich player's Nexus analogue, full of energy, and a Pylon analogue.
struct Field {
    world: SimWorld,
    nexus: EntityId,
}

impl Field {
    fn new() -> Outcome<Self> {
        let directory =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/catalog");
        let catalogs = sim_core::catalog::RuntimeCatalogs::load_from_directory(directory)?;
        let map = GameMap::new(64, 64, MapCell::default_ground(CliffLevel(0)))?;
        let world = SimWorld::with_catalogs(map, 11, catalogs.units, catalogs.upgrades)?;
        let mut field = Self {
            world,
            nexus: EntityId(0),
        };
        let resources = &mut field.world.player_resources[PlayerSlot::ALL[0]];
        resources.minerals = 20_000;
        resources.gas = 20_000;
        field.nexus = field.structure("Nexus", ME, (4, 4))?;
        field.structure("Pylon", ME, (30, 30))?;
        field.fill_energy(200)?;
        field.idle(1)?;
        Ok(field)
    }

    fn id(&self, name: &str) -> Outcome<UnitTypeId> {
        Ok(self
            .world
            .catalog
            .archetypes()
            .find(|archetype| analogue(archetype) == name)
            .ok_or_else(|| format!("an archetype with the analogue {name}"))?
            .unit_type_id)
    }

    fn structure(&mut self, name: &str, owner: PlayerId, cell: (u32, u32)) -> Outcome<EntityId> {
        let kind = self.id(name)?;
        Ok(self.world.spawn_structure(kind, owner, cell.0, cell.1)?)
    }

    fn fill_energy(&mut self, energy: i32) -> TestResult {
        let nexus = self.world.entities.get_mut(&self.nexus).ok_or("a Nexus")?;
        nexus.energy = SimScalar::from_i32(energy);
        Ok(())
    }

    fn step(&mut self, commands: Vec<PlayerCommand>) -> TestResult {
        self.world.step(&TickBundle {
            tick: Tick(self.world.current_tick + 1),
            commands,
            state_checksum: None,
        });
        self.world.validate_supply_ledger()?;
        assert_eq!(self.world.diagnostics(), [], "no diagnostic");
        Ok(())
    }

    fn idle(&mut self, updates: u32) -> TestResult {
        for _ in 0..updates {
            self.step(Vec::new())?;
        }
        Ok(())
    }

    fn order(&mut self, entity: EntityId, order: UnitOrder) -> TestResult {
        self.step(vec![PlayerCommand {
            player_id: ME,
            entities: vec![entity],
            order,
            queue: false,
        }])
    }

    /// Casts the Nexus's one ability on `target`.
    fn boost(&mut self, target: EntityId) -> TestResult {
        self.order(
            self.nexus,
            UnitOrder::CastAbility {
                ability_index: 0,
                target_pos: None,
                target_entity: Some(target),
            },
        )
    }

    fn is_boosted(&self, id: EntityId) -> bool {
        self.world.entities[&id]
            .status_modifiers()
            .production_rate_factor
            > SimScalar::ONE
    }

    fn queue_len(&self, id: EntityId) -> usize {
        self.world.entities[&id].production_queue.len()
    }

    /// Steps until `id`'s queue is empty and returns the updates that took.
    fn drain(&mut self, id: EntityId) -> Outcome<u32> {
        let mut updates = 0;
        while self.queue_len(id) > 0 {
            self.idle(1)?;
            updates += 1;
            assert!(updates < 20_000, "the queue ends");
        }
        Ok(updates)
    }

    /// A Forge analogue by the Pylon with its first upgrade queued, and the ticks it takes.
    fn researching_forge(&mut self) -> Outcome<(EntityId, u32)> {
        let forge = self.structure("Forge", ME, (33, 30))?;
        self.idle(1)?;
        let slug = self
            .world
            .catalog
            .get(self.id("Forge")?)?
            .researches_upgrades[0]
            .clone();
        let upgrade = self
            .world
            .upgrade_catalog
            .get_by_slug(&slug)
            .ok_or("the upgrade")?
            .upgrade_id;
        self.world.try_queue_research(ME, &[forge], upgrade)?;
        let total = self.world.entities[&forge].production_queue[0].total_ticks;
        assert!(total > 3 * BOOST, "longer than the boosts of these tests");
        Ok((forge, total))
    }
}

#[test]
fn the_values_follow_chrono_boost() -> TestResult {
    let field = Field::new()?;
    let nexus = field.world.catalog.get(field.id("Nexus")?)?;
    let [ability] = nexus.abilities.as_slice() else {
        return Err("one ability".into());
    };
    assert_eq!(ability.energy_cost, SimScalar::from_i32(50));
    assert_eq!(ability.cooldown_ticks, 0);
    assert_eq!(ability.cast_range, SimScalar::from_i32(500));
    let AbilityEffectSpec::Effect(name) = &ability.effect else {
        return Err("an effect".into());
    };
    let spells = field.world.catalog.spells();
    let status = spells.status_id(name).ok_or("the status")?;
    let spec = &spells.status(status).ok_or("the status")?.spec;
    // 28 Normal seconds of 25 / 1.4 ticks.
    assert_eq!(spec.duration_ticks, SimScalar::from_i32(500));
    assert_eq!(spec.production_rate_factor, SimScalar::from_num(1.5));
    Ok(())
}

/// Five workers under a boost that never ends take two thirds of their plain time in all: no item
/// loses the half tick its end cuts.
#[test]
fn a_boosted_queue_loses_no_fraction_between_its_items() -> TestResult {
    let mut field = Field::new()?;
    let nexus = field.nexus;
    let probe = field.id("Probe")?;
    field.boost(nexus)?;
    assert!(field.is_boosted(nexus));
    let mut plain = 0;
    for _ in 0..5 {
        field.world.try_queue_production(ME, &[nexus], probe)?;
    }
    for job in &field.world.entities[&nexus].production_queue {
        plain += job.total_ticks;
    }
    let each = plain / 5;
    assert_ne!(each * 2 % 3, 0, "an item ends inside a tick");
    let mut ends = Vec::new();
    for update in 1..=plain {
        let before = field.queue_len(nexus);
        if update % 400 == 0 {
            field.fill_energy(200)?;
            field.boost(nexus)?;
        } else {
            field.idle(1)?;
        }
        if field.queue_len(nexus) < before {
            ends.push(update);
        }
    }
    let expected: Vec<u32> = (1..=5).map(|n| (n * each * 2).div_ceil(3)).collect();
    assert_eq!(ends, expected);
    Ok(())
}

/// A boost that starts and ends inside one research saves half its own length, to the tick; two
/// casts one after the other save twice that.
#[test]
fn a_boost_inside_a_research_saves_half_its_length() -> TestResult {
    for casts in 0..3 {
        let mut field = Field::new()?;
        let (forge, total) = field.researching_forge()?;
        field.idle(101)?;
        for _ in 0..casts {
            field.boost(forge)?;
            assert!(field.is_boosted(forge));
            field.idle(BOOST - 1)?;
        }
        field.idle(2)?;
        assert!(!field.is_boosted(forge), "it has ended");
        let left = field.world.entities[&forge].production_queue[0].remaining_ticks;
        let elapsed = 101 + casts * BOOST + 2;
        assert_eq!(total - left, elapsed + casts * BOOST / 2, "{casts} casts");
        assert_eq!(field.drain(forge)?, left);
    }
    Ok(())
}

/// A second cast while the first runs costs its energy and starts the 500 ticks anew; the rate
/// stays 1.5.
#[test]
fn a_second_cast_refreshes_and_does_not_stack() -> TestResult {
    let mut field = Field::new()?;
    let (forge, total) = field.researching_forge()?;
    field.boost(forge)?;
    field.idle(199)?;
    let energy = field.world.entities[&field.nexus].energy;
    field.boost(forge)?;
    assert!(field.world.entities[&field.nexus].energy < energy - SimScalar::from_i32(49));
    assert_eq!(
        field.world.entities[&forge]
            .status_modifiers()
            .production_rate_factor,
        SimScalar::from_num(1.5)
    );
    field.idle(BOOST + 1)?;
    assert!(!field.is_boosted(forge));
    let left = field.world.entities[&forge].production_queue[0].remaining_ticks;
    let elapsed = 200 + 1 + BOOST + 1;
    let boosted = 200 + BOOST;
    assert_eq!(total - left, elapsed + boosted / 2);
    Ok(())
}

/// 5.0.14's `RateMultiplierArray` `Charge`: the gate recharges at the rate too.
#[test]
fn a_boosted_warp_gate_recharges_faster() -> TestResult {
    let mut field = Field::new()?;
    let gate = field.structure("Warp Gate", ME, (33, 30))?;
    field.idle(1)?;
    let product = field.id("Zealot")?;
    let at = SimVec2::new(SimScalar::from_num(28.5), SimScalar::from_num(28.5));
    field.boost(gate)?;
    field.order(gate, UnitOrder::WarpIn { product, point: at })?;
    let full = field.world.entities[&gate].warp_charge().remaining;
    assert!(full > SimScalar::from_i32(400), "{full}");
    field.idle(100)?;
    let left = field.world.entities[&gate].warp_charge().remaining;
    assert_eq!(full - left, SimScalar::from_i32(150));
    Ok(())
}

#[test]
fn refused_targets_cost_nothing() -> TestResult {
    let mut field = Field::new()?;
    let gateway = field.structure("Gateway", ME, (33, 30))?;
    let pylon = field.structure("Pylon", ME, (40, 40))?;
    let cannon = field.structure("Photon Cannon", ME, (26, 30))?;
    let enemy = field.structure("Gateway", FOE, (20, 8))?;
    let unfinished = field.structure("Gateway", ME, (33, 34))?;
    field
        .world
        .entities
        .get_mut(&unfinished)
        .ok_or("a Gateway")?
        .is_completed = false;
    let probe = field.id("Probe")?;
    let worker = field
        .world
        .spawn_unit(probe, ME, SimVec2::from_i32(14, 14))?;
    for (target, what) in [
        (pylon, "produces nothing"),
        (cannon, "produces nothing"),
        (enemy, "another player's"),
        (unfinished, "unfinished"),
        (worker, "no building"),
    ] {
        field.fill_energy(100)?;
        field.boost(target)?;
        assert!(!field.is_boosted(target), "{what}");
        let energy = field.world.entities[&field.nexus].energy;
        assert!(energy >= SimScalar::from_i32(100), "{what}: nothing paid");
    }
    field.fill_energy(49)?;
    field.boost(gateway)?;
    assert!(!field.is_boosted(gateway), "no energy");
    field.fill_energy(50)?;
    field.boost(gateway)?;
    assert!(field.is_boosted(gateway), "the same target with the energy");
    assert!(field.world.entities[&field.nexus].energy < SimScalar::ONE);
    Ok(())
}

/// The command panel counts a boost down: its owner's view gives the ticks left until the very tick
/// it ends, a second boost starts them again, and the other player's view tells nothing.
#[test]
fn the_owners_view_counts_the_boost_down() -> TestResult {
    let mut field = Field::new()?;
    let nexus = field.nexus;
    let view = |field: &Field, viewer| {
        let mut view = PlayerView::default();
        field.world.write_player_view(viewer, &mut view);
        view
    };
    let left = |field: &Field| {
        let mine = view(field, ME);
        let times = mine.status_times_of(nexus).to_vec();
        times.first().map(|time| time.remaining_ticks)
    };
    assert_eq!(left(&field), None);
    field.boost(nexus)?;
    let first = left(&field).ok_or("the boost is listed")?;
    assert!(first <= BOOST && first + 1 >= BOOST, "{first}");
    field.idle(100)?;
    assert_eq!(left(&field), Some(first - 100));
    assert_eq!(view(&field, FOE).status_times, []);
    field.boost(nexus)?;
    assert_eq!(left(&field), Some(first), "refreshed");
    field.idle(first - 1)?;
    assert_eq!((left(&field), field.is_boosted(nexus)), (Some(1), true));
    field.idle(1)?;
    assert_eq!((left(&field), field.is_boosted(nexus)), (None, false));
    Ok(())
}
