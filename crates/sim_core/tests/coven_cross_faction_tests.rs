//! Two creep factions in one match (plan `2026-12-09-nocturne-coven-faction` §6, T-M2).
//!
//! # Responsibility
//! Proves each row of the plan's §6 table on the shipped catalog, with the derived faction (the
//! Coven) and its source (the Swarm) in one world:
//! - creep is one layer: each faction's units are sped on the other's creep;
//! - a Coven structure that requires creep may stand on Swarm creep;
//! - Inject Larva is admitted on the caster's own spawner only, never an enemy's of the other
//!   faction;
//! - a Coven structure off creep decays exactly as its Swarm twin does;
//! - Abduct and Fungal Growth reach a Swarm target;
//! - upgrades are per player and per class: Coven research raises no Swarm player's class;
//! - each faction's town hall spawns its own larva.
//!
//! §6's Transfusion and Neural Parasite rows have no shipped ability to test (neither is in
//! `units.ron`; Neural Parasite's research is deferred), and the simulation has no teams: what
//! "friendly" means is the same player, whatever the faction, which the inject row shows.
//!
//! # How it fits
//! `coven_mirror_tests.rs` proves the Coven plays as the Swarm does against a third faction; this
//! file covers what only a Coven-and-Swarm world can show. Rows are found by `sc2_analogue`
//! within a faction, and the two factions from `faction_derivations.ron`, never by slug (charter
//! §3.3).
//!
//! # Invariants
//! - Setup spawns rows and sets energy; behaviour is reached through `SimWorld::step` and
//!   `PlayerCommand`, and no tick raises a diagnostic.

#[path = "support/twin_map.rs"]
mod support;

use sim_core::catalog::RuntimeCatalogs;
use sim_core::{SimWorld, UnitArchetype, UnitCatalog};
use sim_map::{CliffLevel, GameMap, MapCell};
use sim_types::upgrades::UpgradeEffect;
use sim_types::{
    EntityId, FactionId, PlayerCommand, PlayerId, PlayerSlot, SimScalar, SimVec2, Tick, TickBundle,
    UnitOrder, UnitTypeId,
};
use std::error::Error;
use support::{faction_ids, shipped};

type TestResult = Result<(), Box<dyn Error>>;

/// The Coven's player.
const COVEN_PLAYER: PlayerId = PlayerId(0);
/// The Swarm's player.
const SWARM_PLAYER: PlayerId = PlayerId(1);
/// Side of the flat square map, in cells.
const SIDE: u32 = 64;
/// The Swarm hall's minimum cell (a 5 × 5 footprint), in the west half.
const SWARM_HALL: (u32, u32) = (8, 30);
/// The Coven hall's minimum cell, in the east half.
const COVEN_HALL: (u32, u32) = (50, 30);

/// The analogue of a row: its `sc2_analogue` up to the first " (".
fn analogue(archetype: &UnitArchetype) -> &str {
    archetype
        .sc2_analogue()
        .and_then(|analogue| analogue.split(" (").next())
        .unwrap_or_default()
}

/// The row of `faction` whose analogue is `name`.
fn row(catalog: &UnitCatalog, faction: FactionId, name: &str) -> Result<UnitTypeId, String> {
    catalog
        .archetypes()
        .find(|archetype| archetype.faction == faction && analogue(archetype) == name)
        .map(|archetype| archetype.unit_type_id)
        .ok_or_else(|| format!("no row of {faction:?} with the analogue {name}"))
}

/// The index of `row`'s ability named `name` (ability names are keys a twin inherits).
fn ability(catalog: &UnitCatalog, row: UnitTypeId, name: &str) -> Result<u8, Box<dyn Error>> {
    let index = catalog
        .get(row)?
        .abilities
        .iter()
        .position(|ability| ability.name == name)
        .ok_or_else(|| format!("no ability {name}"))?;
    Ok(u8::try_from(index)?)
}

/// The centre of cell `(x, y)`.
fn centre(x: u32, y: u32) -> Result<SimVec2, Box<dyn Error>> {
    let (x, y) = (i32::try_from(x)?, i32::try_from(y)?);
    Ok(SimVec2::from_i32(x, y) + SimVec2::new(SimScalar::HALF, SimScalar::HALF))
}

/// A flat world on the shipped catalog with a Swarm hall for the Swarm's player and a Coven hall
/// for the Coven's, after one tick.
struct Field {
    world: SimWorld,
    coven: FactionId,
    swarm: FactionId,
    swarm_hall: EntityId,
    coven_hall: EntityId,
}

impl Field {
    fn new() -> Result<Self, Box<dyn Error>> {
        let (catalogs, derivation) = shipped()?;
        let (coven, swarm) = faction_ids(&catalogs, &derivation)?;
        let RuntimeCatalogs { units, upgrades } = catalogs;
        let map = GameMap::new(SIDE, SIDE, MapCell::default_ground(CliffLevel(0)))?;
        let mut world = SimWorld::with_catalogs(map, 3, units, upgrades)?;
        for slot in PlayerSlot::ALL {
            world.player_resources[slot].minerals = 10_000;
            world.player_resources[slot].gas = 10_000;
        }
        let swarm_kind = row(&world.catalog, swarm, "Hatchery")?;
        let coven_kind = row(&world.catalog, coven, "Hatchery")?;
        let swarm_hall =
            world.spawn_structure(swarm_kind, SWARM_PLAYER, SWARM_HALL.0, SWARM_HALL.1)?;
        let coven_hall =
            world.spawn_structure(coven_kind, COVEN_PLAYER, COVEN_HALL.0, COVEN_HALL.1)?;
        let mut field = Self {
            world,
            coven,
            swarm,
            swarm_hall,
            coven_hall,
        };
        field.step(Vec::new());
        Ok(field)
    }

    fn row(&self, faction: FactionId, name: &str) -> Result<UnitTypeId, String> {
        row(&self.world.catalog, faction, name)
    }

    fn spawn(
        &mut self,
        faction: FactionId,
        name: &str,
        owner: PlayerId,
        cell: (u32, u32),
    ) -> Result<EntityId, Box<dyn Error>> {
        let kind = self.row(faction, name)?;
        Ok(self
            .world
            .spawn_unit(kind, owner, centre(cell.0, cell.1)?)?)
    }

    fn step(&mut self, commands: Vec<PlayerCommand>) {
        self.world.step(&TickBundle {
            tick: Tick(self.world.current_tick),
            commands,
            state_checksum: None,
        });
        assert_eq!(self.world.diagnostics(), [], "no diagnostic");
    }

    fn idle(&mut self, ticks: u32) {
        for _ in 0..ticks {
            self.step(Vec::new());
        }
    }

    fn order(&mut self, owner: PlayerId, entity: EntityId, order: UnitOrder) {
        self.step(vec![PlayerCommand {
            player_id: owner,
            entities: vec![entity],
            order,
            queue: false,
        }]);
    }

    fn has_creep(&self, cell: (u32, u32)) -> bool {
        self.world.creep().field().has_creep(cell.0, cell.1)
    }

    fn position(&self, entity: EntityId) -> Result<SimVec2, String> {
        self.world
            .entities
            .get(&entity)
            .map(|entity| entity.position)
            .ok_or_else(|| format!("{entity:?} is gone"))
    }

    fn set_energy(&mut self, entity: EntityId) -> Result<(), Box<dyn Error>> {
        let kind = self
            .world
            .entities
            .get(&entity)
            .ok_or("the caster")?
            .unit_type_id;
        let max = self.world.catalog.get(kind)?.max_energy;
        self.world
            .entities
            .get_mut(&entity)
            .ok_or("the caster")?
            .energy = max;
        Ok(())
    }
}

/// How far a Zergling analogue of `faction` owned by `owner` walks west in 20 ticks from `cell`.
fn walk(
    field: &mut Field,
    faction: FactionId,
    owner: PlayerId,
    cell: (u32, u32),
) -> Result<SimScalar, Box<dyn Error>> {
    let unit = field.spawn(faction, "Zergling", owner, cell)?;
    let start = field.position(unit)?;
    let target = centre(cell.0.saturating_sub(10), cell.1)?;
    field.order(owner, unit, UnitOrder::Move { target });
    field.idle(19);
    Ok(field.position(unit)?.distance(start))
}

/// §6 row 1: creep is one layer, unowned. A Coven unit walks faster on Swarm creep than on bare
/// ground, and a Swarm unit on Coven creep, by the same factor as on its own.
#[test]
fn each_faction_is_sped_on_the_others_creep() -> TestResult {
    let mut field = Field::new()?;
    let (coven, swarm) = (field.coven, field.swarm);
    let on_swarm_creep = (SWARM_HALL.0 + 2, SWARM_HALL.1 - 2);
    let on_coven_creep = (COVEN_HALL.0 + 9, COVEN_HALL.1 - 2);
    let bare = [(30, 4), (40, 8)];
    for cell in [on_swarm_creep, on_coven_creep] {
        assert!(field.has_creep(cell), "{cell:?} is creeped");
    }
    for cell in bare {
        assert!(!field.has_creep(cell), "{cell:?} is bare");
    }
    let coven_on_swarm = walk(&mut field, coven, COVEN_PLAYER, on_swarm_creep)?;
    let coven_bare = walk(&mut field, coven, COVEN_PLAYER, bare[0])?;
    let swarm_on_coven = walk(&mut field, swarm, SWARM_PLAYER, on_coven_creep)?;
    let swarm_bare = walk(&mut field, swarm, SWARM_PLAYER, bare[1])?;
    assert!(
        coven_on_swarm > coven_bare,
        "{coven_on_swarm} > {coven_bare}"
    );
    assert!(
        swarm_on_coven > swarm_bare,
        "{swarm_on_coven} > {swarm_bare}"
    );
    assert_eq!(
        coven_on_swarm, swarm_on_coven,
        "the same speed on either creep"
    );
    assert_eq!(coven_bare, swarm_bare);
    Ok(())
}

/// §6 row 2: placement checks the creep, not its owner. A Coven structure that requires creep
/// may stand on the Swarm's creep, and is refused on bare ground.
#[test]
fn a_coven_structure_may_stand_on_swarm_creep() -> TestResult {
    let mut field = Field::new()?;
    let pool = field.row(field.coven, "Spawning Pool")?;
    // The Coven's player sees the Swarm's creep through a unit beside it.
    let site = (SWARM_HALL.0, SWARM_HALL.1 - 5);
    field.spawn(
        field.coven,
        "Overlord",
        COVEN_PLAYER,
        (site.0 + 1, site.1 - 2),
    )?;
    field.idle(1);
    for x in site.0..site.0 + 3 {
        for y in site.1..site.1 + 3 {
            assert!(field.has_creep((x, y)), "({x}, {y}) is Swarm creep");
        }
    }
    assert_eq!(
        field.world.preview_site(COVEN_PLAYER, pool, site.0, site.1),
        Ok(())
    );
    assert!(
        field.world.preview_site(COVEN_PLAYER, pool, 30, 4).is_err(),
        "bare ground is refused"
    );
    Ok(())
}

/// §6 row 3: Inject Larva targets the caster's own spawner: a Coven Queen analogue's is admitted
/// on its own hall and refused on the Swarm's.
#[test]
fn inject_targets_only_the_casters_own_spawner() -> TestResult {
    let mut field = Field::new()?;
    let queen_kind = field.row(field.coven, "Queen")?;
    let inject = ability(&field.world.catalog, queen_kind, "Inject Larva")?;
    let queen = field.spawn(field.coven, "Queen", COVEN_PLAYER, (32, 32))?;
    field.set_energy(queen)?;
    let accepts = |field: &Field, hall: EntityId| {
        field
            .world
            .would_accept_cast_order(queen, inject, None, Some(hall))
    };
    assert!(accepts(&field, field.coven_hall), "its own hall");
    assert!(!accepts(&field, field.swarm_hall), "never the Swarm's");
    Ok(())
}

/// §6 row 5: a Coven structure off creep decays exactly as its Swarm twin does.
#[test]
fn a_coven_structure_off_creep_decays_as_its_twin() -> TestResult {
    let mut field = Field::new()?;
    let coven_pool = field.row(field.coven, "Spawning Pool")?;
    let swarm_pool = field.row(field.swarm, "Spawning Pool")?;
    let coven = field
        .world
        .spawn_structure(coven_pool, COVEN_PLAYER, 28, 4)?;
    let swarm = field
        .world
        .spawn_structure(swarm_pool, SWARM_PLAYER, 28, 54)?;
    let full = field.world.entities.get(&coven).ok_or("the pool")?.hp;
    for _ in 0..200 {
        field.idle(1);
        let hp = |id: EntityId| field.world.entities.get(&id).map(|entity| entity.hp);
        assert_eq!(hp(coven), hp(swarm), "tick {}", field.world.current_tick);
    }
    let left = field.world.entities.get(&coven).ok_or("the pool")?.hp;
    assert!(
        left < full,
        "off creep, the structure decays: {left} of {full}"
    );
    Ok(())
}

/// §6 row 6: the spells are faction-blind. A Coven Viper analogue's Abduct pulls a Swarm unit,
/// and a Coven Infestor analogue's Fungal Growth damages Swarm units.
#[test]
fn coven_spells_reach_swarm_targets() -> TestResult {
    let mut field = Field::new()?;
    let (coven, swarm) = (field.coven, field.swarm);
    let viper_kind = field.row(coven, "Viper")?;
    let abduct = ability(&field.world.catalog, viper_kind, "Abduct")?;
    let viper = field.spawn(coven, "Viper", COVEN_PLAYER, (30, 10))?;
    field.set_energy(viper)?;
    let roach = field.spawn(swarm, "Roach", SWARM_PLAYER, (30, 16))?;
    // Vision is measured at the end of a tick: the caster sees its target after it.
    field.idle(2);
    let before = field.position(roach)?.distance(field.position(viper)?);
    field.order(
        COVEN_PLAYER,
        viper,
        UnitOrder::CastAbility {
            ability_index: abduct,
            target_pos: None,
            target_entity: Some(roach),
        },
    );
    field.idle(40);
    let after = field.position(roach)?.distance(field.position(viper)?);
    assert!(after < before, "the roach is pulled: {after} < {before}");

    let infestor_kind = field.row(coven, "Infestor")?;
    let fungal = ability(&field.world.catalog, infestor_kind, "Fungal Growth")?;
    let infestor = field.spawn(coven, "Infestor", COVEN_PLAYER, (30, 44))?;
    field.set_energy(infestor)?;
    let target = field.spawn(swarm, "Zergling", SWARM_PLAYER, (30, 50))?;
    field.idle(2);
    let full = field.world.entities.get(&target).ok_or("the target")?.hp;
    field.order(
        COVEN_PLAYER,
        infestor,
        UnitOrder::CastAbility {
            ability_index: fungal,
            target_pos: Some(field.position(target)?),
            target_entity: None,
        },
    );
    field.idle(40);
    let statuses = field.world.effects().statuses_of(target).len();
    let hp = field.world.entities.get(&target).map(|entity| entity.hp);
    assert!(
        hp.is_none_or(|hp| hp < full),
        "the Swarm target is damaged: {hp:?} of {full}"
    );
    assert!(
        hp.is_none() || statuses > 0,
        "the Swarm target carries the spell's status"
    );
    Ok(())
}

/// §6 row 7: upgrades are per player and per class. A Coven weapon research raises the Coven
/// player's Coven class only; the Swarm player's levels stay empty.
#[test]
fn coven_research_raises_no_swarm_class() -> TestResult {
    let mut field = Field::new()?;
    let coven = field.coven;
    let upgrade = field
        .world
        .upgrade_catalog
        .upgrades()
        .find(|upgrade| {
            upgrade.faction == coven
                && upgrade
                    .effects
                    .iter()
                    .any(|effect| matches!(effect, UpgradeEffect::WeaponDamageLevel { .. }))
        })
        .ok_or("a Coven weapon research")?
        .slug
        .clone();
    field.world.research_upgrade(COVEN_PLAYER, &upgrade)?;
    let factions = field.world.catalog.factions();
    let coven_levels = &field.world.player_upgrades[PlayerSlot::ALL[0]].weapon_levels;
    assert!(!coven_levels.is_empty(), "the Coven player gained a level");
    for class in coven_levels.keys() {
        let def = factions.weapon_class(*class).ok_or("a known class")?;
        assert_eq!(def.faction, coven, "only Coven classes rise");
    }
    let swarm_levels = &field.world.player_upgrades[PlayerSlot::ALL[1]].weapon_levels;
    assert!(swarm_levels.is_empty(), "the Swarm player is untouched");
    Ok(())
}

/// §6 row 8: each faction's town hall spawns its own larva.
#[test]
fn each_hall_spawns_its_own_factions_larva() -> TestResult {
    let mut field = Field::new()?;
    let mut factions = Vec::new();
    for hall in [field.coven_hall, field.swarm_hall] {
        let larva = field
            .world
            .spawn_larva(hall)?
            .ok_or("the hall spawns larva")?;
        let kind = field
            .world
            .entities
            .get(&larva)
            .ok_or("the larva")?
            .unit_type_id;
        let hall_kind = field
            .world
            .entities
            .get(&hall)
            .ok_or("the hall")?
            .unit_type_id;
        let faction = field.world.catalog.get(kind)?.faction;
        assert_eq!(faction, field.world.catalog.get(hall_kind)?.faction);
        factions.push(faction);
    }
    assert_eq!(factions, [field.coven, field.swarm]);
    Ok(())
}
