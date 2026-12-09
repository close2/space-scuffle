//! WP5 of plan `2026-12-02-morphs-larva-warpin-power`: power fields and power users (D-12).
//!
//! # Responsibility
//! Proves, on the shipped catalog loaded as the game loads it, that `StarCraft` II 5.0.14's power
//! rules hold:
//! - Reference values (S9, S10): the Pylon analogue's field of radius 6.5 that does not reach
//!   higher ground, its fast field at level 2 behind a fast enabler, the Nexus analogue's enabler
//!   of radius 7 that works under construction and does not reach lower ground, and the 12 power
//!   users of `PowerUserQueue` (the Warp Gate's from WP6). The Nexus, Pylon and
//!   Assimilator analogues need no power.
//! - The field's edge: a point at exactly 6.5 is powered, one just beyond is not, in every
//!   direction; a user's centre decides, both ways across the edge.
//! - Higher ground is unpowered; lower ground is powered.
//! - An unpowered production or research countdown stands and resumes where it stood; an
//!   unpowered producer admits nothing (`ProductionAdmissionError::Unpowered`).
//! - A Pylon dying mid-job pauses the job on the very next update.
//! - An unpowered Photon Cannon analogue neither fires nor detects, and does once powered.
//! - Construction continues while unpowered.
//! - Placement is refused unpowered at admission and at the builder's arrival.
//! - Fast level: the Nexus analogue's enabler (radius 7, also under construction) lifts a Pylon's
//!   field to level 2; an enabler of a lower level, or on higher ground, does not.
//!
//! # How it fits
//! Rows are found by their analogue, never by slug (charter §3.3). Behaviour is reached through
//! `SimWorld::step` and `PlayerCommand`; the derived power is read through
//! `SimWorld::power_level_at`, `SimWorld::user_power` and `SimWorld::is_unpowered`.
//!
//! # Invariants
//! - `validate_supply_ledger` holds and no diagnostic is raised after every step.
//! - Positions are world units; a structure's centre is its footprint's centre.

use sim_core::economy::{GameCommandError, TaskEventKind};
use sim_core::production::construction::BuildRejection;
use sim_core::production::ProductionAdmissionError;
use sim_core::{SimWorld, UnitArchetype, UnitCatalog, UpgradeCatalog};
use sim_map::{CliffLevel, GameMap, MapCell};
use sim_types::{
    CliffReach, EntityId, MoverType, PlayerCommand, PlayerId, PlayerSlot, ShapeKind, SimScalar,
    SimVec2, Tick, TickBundle, UnitOrder, UnitTypeId,
};
use std::error::Error;

type TestResult = Result<(), Box<dyn Error>>;

const ME: PlayerId = PlayerId(0);
const FOE: PlayerId = PlayerId(1);
const SIDE: u32 = 64;
/// The analogues of the 13 shipped power users (plan S9; the Warp Gate is WP6's row).
const USERS: [&str; 13] = [
    "Gateway",
    "Forge",
    "Photon Cannon",
    "Shield Battery",
    "Cybernetics Core",
    "Twilight Council",
    "Stargate",
    "Robotics Facility",
    "Templar Archives",
    "Dark Shrine",
    "Robotics Bay",
    "Fleet Beacon",
    "Warp Gate",
];

/// The analogue of a row: the text of its `sc2_analogue` before any parenthesis.
fn analogue(archetype: &UnitArchetype) -> &str {
    archetype
        .sc2_analogue()
        .and_then(|analogue| analogue.split(" (").next())
        .unwrap_or_default()
}

fn load() -> Result<(UnitCatalog, UpgradeCatalog), Box<dyn Error>> {
    let directory = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/catalog");
    let catalogs = sim_core::catalog::RuntimeCatalogs::load_from_directory(directory)?;
    Ok((catalogs.units, catalogs.upgrades))
}

/// The row whose analogue is `name`.
fn by_analogue(catalog: &UnitCatalog, name: &str) -> Result<UnitTypeId, Box<dyn Error>> {
    Ok(catalog
        .archetypes()
        .find(|archetype| analogue(archetype) == name)
        .ok_or_else(|| format!("an archetype with the analogue {name}"))?
        .unit_type_id)
}

fn point(x: f64, y: f64) -> SimVec2 {
    SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(y))
}

/// A world of the shipped catalogs on a flat map (with an optional raised block), a rich player
/// and a Nexus analogue far from everything for supply.
struct Field {
    world: SimWorld,
}

impl Field {
    fn new() -> Result<Self, Box<dyn Error>> {
        Self::with_map(GameMap::new(
            SIDE,
            SIDE,
            MapCell::default_ground(CliffLevel(0)),
        )?)
    }

    /// A map whose cells with `x ≥ 32` stand on cliff level 1.
    fn with_plateau() -> Result<Self, Box<dyn Error>> {
        let mut map = GameMap::new(SIDE, SIDE, MapCell::default_ground(CliffLevel(0)))?;
        for y in 0..SIDE {
            for x in 32..SIDE {
                map.cell_mut(x, y)?.cliff_level = CliffLevel(1);
            }
        }
        Self::with_map(map)
    }

    fn with_map(map: GameMap) -> Result<Self, Box<dyn Error>> {
        let (units, upgrades) = load()?;
        Self::with_catalogs(map, units, upgrades)
    }

    fn with_catalogs(
        map: GameMap,
        units: UnitCatalog,
        upgrades: UpgradeCatalog,
    ) -> Result<Self, Box<dyn Error>> {
        let mut world = SimWorld::with_catalogs(map, 53, units, upgrades)?;
        let resources = &mut world.player_resources[PlayerSlot::ALL[0]];
        resources.minerals = 20_000;
        resources.gas = 20_000;
        let mut field = Self { world };
        field.structure("Nexus", ME, (2, 56))?;
        Ok(field)
    }

    fn id(&self, name: &str) -> Result<UnitTypeId, Box<dyn Error>> {
        by_analogue(&self.world.catalog, name)
    }

    /// Spawns a completed structure of the analogue `name` for `owner` with its minimum corner
    /// at `cell`.
    fn structure(
        &mut self,
        name: &str,
        owner: PlayerId,
        cell: (u32, u32),
    ) -> Result<EntityId, Box<dyn Error>> {
        let kind = self.id(name)?;
        Ok(self.world.spawn_structure(kind, owner, cell.0, cell.1)?)
    }

    /// Steps one tick with `commands`, checking the ledger and the diagnostics.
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

    /// Steps one tick with `order` from `ME` to `entities`.
    fn order(&mut self, entities: &[EntityId], order: UnitOrder) -> TestResult {
        self.step(vec![PlayerCommand {
            player_id: ME,
            entities: entities.to_vec(),
            order,
            queue: false,
        }])
    }

    /// The last production outcome of the latest tick.
    fn production_result(&self) -> Result<Result<(), ProductionAdmissionError>, Box<dyn Error>> {
        Ok(self
            .world
            .production_outcomes()
            .last()
            .ok_or("a production outcome")?
            .result
            .clone()
            .map(|_| ()))
    }

    /// The last game command outcome of the latest tick, as a unit result.
    fn command_result(&self) -> Result<Result<(), GameCommandError>, Box<dyn Error>> {
        Ok(self
            .world
            .game_command_outcomes()
            .last()
            .ok_or("a game command outcome")?
            .result
            .clone()
            .map(|_| ()))
    }

    /// Kills `id`; the tick's reap removes it.
    fn kill(&mut self, id: EntityId) -> TestResult {
        self.world.entities.get_mut(&id).ok_or("a live entity")?.hp = SimScalar::ZERO;
        Ok(())
    }

    /// The front job's remaining updates of `producer`.
    fn remaining(&self, producer: EntityId) -> Option<u32> {
        self.world.entities[&producer]
            .production_queue
            .front()
            .map(|job| job.remaining_ticks)
    }

    fn level(&self, name: &str, at: SimVec2) -> Result<u8, Box<dyn Error>> {
        let network = self
            .world
            .catalog
            .power_network(name)
            .ok_or("a shipped network")?;
        Ok(self.world.power_level_at(ME, network, at))
    }
}

/// S9, S10: the shipped power data follows `StarCraft` II 5.0.14.
#[test]
fn the_shipped_power_rows_follow_starcraft() -> TestResult {
    let (catalog, _) = load()?;
    let power = catalog.power_network("power").ok_or("the power network")?;
    let fast = catalog
        .power_network("fast_enabler")
        .ok_or("the fast enabler network")?;
    let pylon = catalog.get(by_analogue(&catalog, "Pylon")?)?;
    let [plain, quick] = pylon.capabilities.power_sources.as_slice() else {
        return Err("the Pylon analogue provides two fields".into());
    };
    let six_and_a_half = SimScalar::from_num(6.5);
    // PowerSource: libertymulti BehaviorData:18-20 (radius 6.5), swarm :740-743 (not higher).
    assert_eq!(
        (plain.network, plain.radius, plain.level, plain.reach),
        (power, six_and_a_half, 1, CliffReach::NotHigher)
    );
    assert!(plain.requires.is_none() && !plain.while_under_construction);
    // PowerSourceFast: void BehaviorData:1116-1176, behind FastEnablerPowerUser level 2.
    assert_eq!(
        (quick.network, quick.radius, quick.level, quick.reach),
        (power, six_and_a_half, 2, CliffReach::NotHigher)
    );
    let requirement = quick.requires.ok_or("the fast field needs an enabler")?;
    assert_eq!((requirement.network, requirement.level), (fast, 2));
    // FastEnablerPowerSourceNexus: radius 7, level 2, not lower, under construction.
    let nexus = catalog.get(by_analogue(&catalog, "Nexus")?)?;
    let [enabler] = nexus.capabilities.power_sources.as_slice() else {
        return Err("the Nexus analogue provides one field".into());
    };
    assert_eq!(
        (
            enabler.network,
            enabler.radius,
            enabler.level,
            enabler.reach
        ),
        (fast, SimScalar::from_i32(7), 2, CliffReach::NotLower)
    );
    assert!(enabler.while_under_construction && enabler.requires.is_none());
    for name in ["Nexus", "Pylon", "Assimilator"] {
        let row = catalog.get(by_analogue(&catalog, name)?)?;
        assert!(
            row.capabilities.power_user.is_none(),
            "{name} needs no power"
        );
    }
    for name in USERS {
        let row = catalog.get(by_analogue(&catalog, name)?)?;
        let user = row
            .capabilities
            .power_user
            .ok_or_else(|| format!("{name} is a power user"))?;
        assert_eq!(
            (user.network, user.place_level, user.min_level),
            (power, 1, 1),
            "{name}: PowerUserQueue, PlacementMinPowerLevel 1 (liberty BehaviorData:890-966)"
        );
    }
    let users = catalog
        .archetypes()
        .filter(|a| a.capabilities.power_user.is_some())
        .count();
    assert_eq!(users, USERS.len(), "no other row uses power");
    Ok(())
}

/// The field reaches exactly 6.5 from the Pylon's centre in every direction, and no further; a
/// user's centre decides, both ways across the edge.
#[test]
fn the_field_ends_at_radius_six_and_a_half_both_ways() -> TestResult {
    let mut f = Field::new()?;
    // The 2×2 Pylon at cells 20-21: centre (21, 21).
    let pylon = f.structure("Pylon", ME, (20, 20))?;
    f.idle(1)?;
    let edge = 6.5;
    let beyond = 6.5 + 1.0 / 1024.0;
    for (dx, dy) in [(1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)] {
        assert_eq!(
            f.level("power", point(21.0 + dx * edge, 21.0 + dy * edge))?,
            1
        );
        assert_eq!(
            f.level("power", point(21.0 + dx * beyond, 21.0 + dy * beyond))?,
            0
        );
    }
    // Two 2×2 Photon Cannon analogues: one centred 6 from the Pylon, one 7.
    let near = f.structure("Photon Cannon", ME, (26, 20))?;
    let far = f.structure("Photon Cannon", ME, (20, 27))?;
    f.idle(1)?;
    assert_eq!(f.world.user_power(near).map(|p| p.level), Some(1));
    assert!(!f.world.is_unpowered(near));
    assert_eq!(f.world.user_power(far).map(|p| p.level), Some(0));
    assert!(f.world.is_unpowered(far), "a centre 7 away is unpowered");
    // Back across the edge: a second Pylon reaches the far cannon, then dies.
    let second = f.structure("Pylon", ME, (20, 31))?;
    f.idle(1)?;
    assert!(!f.world.is_unpowered(far), "powered by the second Pylon");
    f.kill(second)?;
    f.idle(1)?;
    assert!(f.world.is_unpowered(far), "unpowered once it is gone");
    assert!(f.world.entities.contains_key(&pylon));
    Ok(())
}

/// The Pylon's field does not reach higher ground (`CliffLevelFlags Higher 0`), and does reach
/// lower ground.
#[test]
fn higher_ground_is_unpowered() -> TestResult {
    let mut f = Field::with_plateau()?;
    // A Pylon below the plateau's edge (x < 32) and a cannon on it, centres 5 apart.
    f.structure("Pylon", ME, (28, 10))?;
    let above = f.structure("Photon Cannon", ME, (33, 10))?;
    // A Pylon on the plateau and a cannon below it, centres 5 apart.
    f.structure("Pylon", ME, (33, 40))?;
    let below = f.structure("Photon Cannon", ME, (28, 40))?;
    f.idle(1)?;
    assert!(f.world.is_unpowered(above), "higher ground is unpowered");
    assert!(!f.world.is_unpowered(below), "lower ground is powered");
    assert_eq!(f.level("power", point(34.0, 11.0))?, 0);
    assert_eq!(f.level("power", point(29.0, 41.0))?, 1);
    Ok(())
}

/// The first unit the Gateway analogue trains that needs nothing else.
fn gateway_unit(f: &Field, gateway: UnitTypeId) -> Result<(UnitTypeId, u32), Box<dyn Error>> {
    let catalog = &f.world.catalog;
    let row = catalog.get(gateway)?;
    row.trains_units
        .iter()
        .filter_map(|slug| catalog.get_by_slug(slug))
        .find(|unit| unit.requires_structures.is_empty())
        .map(|unit| (unit.unit_type_id, unit.build_time_ticks))
        .ok_or_else(|| "a Gateway unit with no requirement".into())
}

/// Production: an unpowered Gateway's countdown stands from the update after its Pylon dies,
/// it admits nothing, and it resumes where it stood under a new Pylon.
#[test]
fn an_unpowered_production_countdown_stands_and_resumes() -> TestResult {
    let mut f = Field::new()?;
    let gateway_type = f.id("Gateway")?;
    let (unit, build) = gateway_unit(&f, gateway_type)?;
    let pylon = f.structure("Pylon", ME, (20, 20))?;
    let gateway = f.structure("Gateway", ME, (24, 20))?;
    f.idle(1)?;
    f.order(&[gateway], UnitOrder::Produce { unit_type: unit })?;
    f.production_result()??;
    f.idle(9)?;
    let stood = build - 10;
    assert_eq!(f.remaining(gateway), Some(stood), "ten updates counted");
    // The Pylon dies (as if in the previous update's weapon phase): nothing counts from now on.
    f.kill(pylon)?;
    f.idle(41)?;
    assert_eq!(f.remaining(gateway), Some(stood), "the countdown stands");
    assert!(f.world.is_unpowered(gateway));
    f.order(&[gateway], UnitOrder::Produce { unit_type: unit })?;
    assert_eq!(
        f.production_result()?,
        Err(ProductionAdmissionError::Unpowered(gateway)),
        "an unpowered producer admits nothing"
    );
    assert_eq!(f.world.entities[&gateway].production_queue.len(), 1);
    // A new Pylon: the countdown resumes where it stood and the unit arrives.
    f.structure("Pylon", ME, (20, 24))?;
    f.idle(1)?;
    assert_eq!(f.remaining(gateway), Some(stood - 1), "resumed");
    let trained = |f: &Field| {
        f.world
            .entities
            .values()
            .filter(|e| e.unit_type_id == unit && e.owner == ME)
            .count()
    };
    f.idle(stood - 2)?;
    assert_eq!(trained(&f), 0);
    f.idle(1)?;
    assert_eq!(
        trained(&f),
        1,
        "the unit arrives after exactly its remaining time"
    );
    Ok(())
}

/// Research: an unpowered Forge's research stands and resumes; the upgrade lands only after its
/// whole research time has been counted under power.
#[test]
fn an_unpowered_research_countdown_stands_and_resumes() -> TestResult {
    let mut f = Field::new()?;
    let forge_type = f.id("Forge")?;
    let slug = f.world.catalog.get(forge_type)?.slug.clone();
    let (upgrade, ticks, upgrade_slug) = f
        .world
        .upgrade_catalog
        .upgrades()
        .find(|def| {
            def.researched_at == slug && def.requires_structures.is_empty() && def.level <= 1
        })
        .map(|def| (def.upgrade_id, def.research_ticks, def.slug.clone()))
        .ok_or("a first-tier Forge research")?;
    let pylon = f.structure("Pylon", ME, (20, 20))?;
    let forge = f.structure("Forge", ME, (24, 20))?;
    f.idle(1)?;
    f.order(&[forge], UnitOrder::Research { upgrade })?;
    f.production_result()??;
    f.idle(4)?;
    let stood = ticks - 5;
    assert_eq!(f.remaining(forge), Some(stood), "five updates counted");
    f.kill(pylon)?;
    f.idle(100)?;
    assert_eq!(f.remaining(forge), Some(stood), "the research stands");
    f.structure("Pylon", ME, (20, 24))?;
    f.idle(stood - 1)?;
    let researched = |f: &Field| {
        f.world.player_upgrades[PlayerSlot::ALL[0]]
            .completed_upgrade_slugs
            .contains(&upgrade_slug)
    };
    assert!(!researched(&f));
    f.idle(1)?;
    assert!(researched(&f), "researched once its whole time has counted");
    Ok(())
}

/// A Pylon dying mid-job pauses the job on the next update; the job does not count on any later
/// update while no field covers the producer.
#[test]
fn a_pylon_dying_mid_job_pauses_at_once() -> TestResult {
    let mut f = Field::new()?;
    let gateway_type = f.id("Gateway")?;
    let (unit, _) = gateway_unit(&f, gateway_type)?;
    let pylon = f.structure("Pylon", ME, (20, 20))?;
    let gateway = f.structure("Gateway", ME, (24, 20))?;
    f.idle(1)?;
    f.order(&[gateway], UnitOrder::Produce { unit_type: unit })?;
    f.idle(20)?;
    let before = f.remaining(gateway);
    // Killed between updates, as a death in an update's weapon phase leaves it: the very next
    // update's power phase drops its field before production counts.
    f.kill(pylon)?;
    f.idle(1)?;
    assert!(!f.world.entities.contains_key(&pylon), "reaped");
    assert_eq!(
        f.remaining(gateway),
        before,
        "paused on the first update after the death"
    );
    assert!(f.world.is_unpowered(gateway));
    Ok(())
}

/// A plain armed ground unit row, chosen by its data.
fn plain_armed_unit(catalog: &UnitCatalog) -> Result<UnitTypeId, Box<dyn Error>> {
    Ok(catalog
        .archetypes()
        .find(|a| {
            !matches!(a.shape, ShapeKind::BuildingDome { .. })
                && a.default_locomotion.mover_type == MoverType::Ground
                && a.ground_weapon.is_some()
                && a.selectable
                && a.capabilities.hangar.is_none()
                && a.capabilities.death_spawn.is_none()
                && a.modes.is_empty()
                && a.abilities.is_empty()
        })
        .ok_or("a plain armed ground unit")?
        .unit_type_id)
}

/// An unpowered Photon Cannon analogue neither fires nor detects; powered, it does both.
#[test]
fn an_unpowered_cannon_neither_fires_nor_detects() -> TestResult {
    let mut f = Field::new()?;
    // The 2×2 cannon at cells 30-31, centre (31, 31).
    let cannon = f.structure("Photon Cannon", ME, (30, 30))?;
    let kind = plain_armed_unit(&f.world.catalog)?;
    let enemy = f.world.spawn_unit(kind, FOE, point(35.0, 31.0))?;
    // Neither side can kill the other within the test.
    for id in [enemy, cannon] {
        let entity = f.world.entities.get_mut(&id).ok_or("a combatant")?;
        entity.max_hp = SimScalar::from_i32(1_000_000);
        entity.hp = SimScalar::from_i32(1_000_000);
    }
    f.step(vec![PlayerCommand {
        player_id: FOE,
        entities: vec![enemy],
        order: UnitOrder::HoldPosition,
        queue: false,
    }])?;
    let whole = f.world.entities[&enemy].hp;
    let detected = |f: &Field| -> Result<bool, Box<dyn Error>> {
        let (x, y) = f.world.map.world_to_cell(point(31.0, 34.0))?;
        Ok(f.world.vision_maps[PlayerSlot::ALL[0]].is_detected(x, y))
    };
    f.idle(100)?;
    assert!(f.world.is_unpowered(cannon));
    assert_eq!(
        f.world.entities[&enemy].hp, whole,
        "an unpowered cannon does not fire"
    );
    assert!(!detected(&f)?, "an unpowered cannon does not detect");
    f.structure("Pylon", ME, (26, 30))?;
    f.idle(100)?;
    assert!(!f.world.is_unpowered(cannon));
    assert!(detected(&f)?, "a powered cannon detects");
    assert!(
        f.world.entities[&enemy].hp < whole,
        "a powered cannon fires at the enemy in range"
    );
    Ok(())
}

/// A builder of the Enclave and its row, found by data.
fn spawn_builder(f: &mut Field, at: SimVec2) -> Result<EntityId, Box<dyn Error>> {
    let probe = f.id("Probe")?;
    Ok(f.world.spawn_unit(probe, ME, at)?)
}

fn build(structure_type: UnitTypeId, cell: (u32, u32)) -> UnitOrder {
    UnitOrder::Build {
        structure_type,
        cell_x: cell.0,
        cell_y: cell.1,
    }
}

/// Construction continues while its site loses power: the foundation completes on time, and
/// only then is the structure unpowered.
#[test]
fn construction_continues_while_unpowered() -> TestResult {
    let mut f = Field::new()?;
    let gateway_type = f.id("Gateway")?;
    let pylon = f.structure("Pylon", ME, (20, 20))?;
    let probe = spawn_builder(&mut f, point(22.0, 26.0))?;
    f.idle(1)?;
    f.order(&[probe], build(gateway_type, (24, 20)))?;
    f.command_result()??;
    let foundation = |f: &Field| {
        f.world
            .entities
            .values()
            .find(|e| e.unit_type_id == gateway_type)
            .map(|e| (e.id, e.is_completed))
    };
    for _ in 0..400 {
        if foundation(&f).is_some() {
            break;
        }
        f.idle(1)?;
    }
    let (id, completed) = foundation(&f).ok_or("a Gateway foundation")?;
    assert!(!completed);
    f.kill(pylon)?;
    f.idle(1)?;
    assert!(!f.world.is_unpowered(id), "a foundation is never unpowered");
    let build_time = f.world.catalog.get(gateway_type)?.build_time_ticks;
    for _ in 0..=build_time {
        if f.world.entities[&id].is_completed {
            break;
        }
        f.idle(1)?;
    }
    assert!(f.world.entities[&id].is_completed, "construction continued");
    f.idle(1)?;
    assert!(f.world.is_unpowered(id), "unpowered once completed");
    Ok(())
}

/// Placement needs power, at admission and on the builder's arrival.
#[test]
fn placement_is_refused_unpowered_at_admission_and_arrival() -> TestResult {
    let mut f = Field::new()?;
    let gateway_type = f.id("Gateway")?;
    let probe = spawn_builder(&mut f, point(6.0, 30.0))?;
    f.idle(1)?;
    f.order(&[probe], build(gateway_type, (40, 30)))?;
    assert_eq!(
        f.command_result()?,
        Err(GameCommandError::Build(BuildRejection::Unpowered)),
        "refused at admission"
    );
    let pylon = f.structure("Pylon", ME, (36, 30))?;
    f.idle(1)?;
    f.order(&[probe], build(gateway_type, (40, 30)))?;
    f.command_result()??;
    // The Pylon dies while the builder walks.
    f.kill(pylon)?;
    let mut abandoned = None;
    for _ in 0..400 {
        f.idle(1)?;
        abandoned = f
            .world
            .task_events()
            .iter()
            .find_map(|event| match &event.kind {
                TaskEventKind::BuildAbandoned(reason) if event.entity == probe => {
                    Some(reason.clone())
                }
                _ => None,
            });
        if abandoned.is_some() {
            break;
        }
    }
    assert_eq!(
        abandoned,
        Some(BuildRejection::Unpowered),
        "refused on arrival"
    );
    assert!(
        f.world
            .entities
            .values()
            .all(|e| e.unit_type_id != gateway_type),
        "no foundation was laid"
    );
    Ok(())
}

/// The Nexus, Pylon and Assimilator analogues need no power: a builder raises the first two
/// with no field anywhere, and the Nexus trains its worker unpowered.
#[test]
fn the_nexus_pylon_and_assimilator_need_no_power() -> TestResult {
    let mut f = Field::new()?;
    let assimilator = f.world.catalog.get(f.id("Assimilator")?)?;
    assert!(assimilator.capabilities.power_user.is_none());
    let probe = spawn_builder(&mut f, point(30.0, 30.0))?;
    f.idle(1)?;
    for (name, cell) in [("Pylon", (34, 30)), ("Nexus", (40, 20))] {
        let kind = f.id(name)?;
        f.order(&[probe], build(kind, cell))?;
        assert_eq!(
            f.command_result()?,
            Ok(()),
            "{name} is admitted without power"
        );
    }
    let nexus_type = f.id("Nexus")?;
    let nexus = f
        .world
        .entities
        .values()
        .find(|e| e.is_completed && e.unit_type_id == nexus_type)
        .map(|e| e.id)
        .ok_or("the starting Nexus")?;
    assert!(!f.world.is_unpowered(nexus));
    let worker = f.id("Probe")?;
    f.order(&[nexus], UnitOrder::Produce { unit_type: worker })?;
    assert_eq!(f.production_result()?, Ok(()), "the Nexus trains unpowered");
    Ok(())
}

/// Fast level: within 7 of the Nexus analogue a Pylon's field is level 2; beyond it, level 1; a
/// Nexus foundation under construction already enables; a Nexus on higher ground does not reach
/// a Pylon below it.
#[test]
fn fast_level_fields_follow_the_nexus_enabler() -> TestResult {
    let mut f = Field::with_plateau()?;
    // The Nexus analogue (5×5) at cells 10-14, centre (12.5, 12.5). A Pylon centred (19, 15),
    // 6.96 away, and one centred (20, 18), 9.3 away.
    f.structure("Nexus", ME, (10, 10))?;
    f.structure("Pylon", ME, (18, 14))?;
    f.structure("Pylon", ME, (19, 17))?;
    f.idle(1)?;
    assert_eq!(
        f.level("power", point(19.0, 15.0))?,
        2,
        "the near Pylon is fast"
    );
    assert_eq!(
        f.level("power", point(25.0, 20.0))?,
        1,
        "the far Pylon is not"
    );
    // A Pylon centred (19, 35), then a Nexus foundation centred (12.5, 32.5), 6.96 away.
    f.structure("Pylon", ME, (18, 34))?;
    f.idle(1)?;
    assert_eq!(f.level("power", point(19.0, 35.0))?, 1);
    let nexus_type = f.id("Nexus")?;
    let probe = spawn_builder(&mut f, point(8.0, 26.0))?;
    f.idle(1)?;
    f.order(&[probe], build(nexus_type, (10, 30)))?;
    f.command_result()??;
    let mut enabled_under_construction = false;
    for _ in 0..400 {
        f.idle(1)?;
        let foundation = f
            .world
            .entities
            .values()
            .any(|e| e.unit_type_id == nexus_type && !e.is_completed);
        if foundation {
            f.idle(1)?;
            enabled_under_construction = f.level("power", point(19.0, 35.0))? == 2;
            break;
        }
    }
    assert!(
        enabled_under_construction,
        "a Nexus under construction enables"
    );
    // A Nexus on the plateau, centre (36.5, 42.5), and a Pylon below it, centre (30, 42),
    // 6.52 apart: not enabled.
    f.structure("Nexus", ME, (34, 40))?;
    f.structure("Pylon", ME, (29, 41))?;
    f.idle(1)?;
    assert_eq!(
        f.level("power", point(30.0, 42.0))?,
        1,
        "the enabler does not reach lower ground"
    );
    Ok(())
}

/// An enabler of level 1 does not meet the fast field's requirement of level 2.
#[test]
fn a_lower_level_enabler_is_ignored() -> TestResult {
    let (mut units, upgrades) = load()?;
    let nexus_type = by_analogue(&units, "Nexus")?;
    let mut nexus = units.get(nexus_type)?.clone();
    for source in &mut nexus.capabilities.power_sources {
        source.level = 1;
    }
    units.register(nexus);
    let map = GameMap::new(SIDE, SIDE, MapCell::default_ground(CliffLevel(0)))?;
    let mut f = Field::with_catalogs(map, units, upgrades)?;
    f.structure("Nexus", ME, (10, 10))?;
    f.structure("Pylon", ME, (18, 14))?;
    f.idle(1)?;
    assert_eq!(f.level("fast_enabler", point(19.0, 15.0))?, 1);
    assert_eq!(
        f.level("power", point(19.0, 15.0))?,
        1,
        "level 1 enables nothing"
    );
    Ok(())
}
