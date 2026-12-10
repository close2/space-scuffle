//! Mirror equivalence of the derived faction (plan `2026-12-09-nocturne-coven-faction` T-M1).
//!
//! # Responsibility
//! Plays one scripted 1,500-tick match twice on the shipped catalog: once with the derivation's
//! source faction (the Swarm) against the Automaton Directorate, and once with the derived
//! faction (the Coven) in its place, every other input the same. After every tick the two
//! worlds' state, with the Swarm world's identities rewritten to their Coven twins
//! ([`TwinMap`]), must be equal: every entity's whole state (position, velocity, facing, vitals,
//! cooldowns, orders, modes, morphs), the projectiles, each player's resources, supply and
//! upgrades, the creep and the match state. This shows the derivation changed nothing
//! mechanical.
//!
//! The script exercises the Swarm's distinct mechanics: larva and their eggs, the Queen
//! analogue's inject and creep tumor, a Zergling pair, the Baneling morph, a Lurker morph and
//! burrow, creep spread from a hall and a tumor, research, and broodlings from a structure the
//! Automaton's Marine analogues destroy.
//!
//! # How it fits
//! `coven_catalog_tests.rs` compares the rows; this test compares their behaviour through
//! `SimWorld::step` and `PlayerCommand` alone. The same script code runs in both worlds and finds
//! its rows by `sc2_analogue` within the faction under test, never by slug (charter §3.3).
//!
//! # Invariants
//! - Setup spawns rows and sets the Queen analogue's energy; afterwards the worlds change only
//!   through `TickBundle` commands, and every command must be accepted with no diagnostic.
//! - The script decides from the world it reads, as a player reads the screen, so both worlds
//!   receive the same commands under their own identities.

#[path = "support/twin_map.rs"]
mod support;

use sim_core::catalog::RuntimeCatalogs;
use sim_core::upgrades::UpgradeCatalog;
use sim_core::{SimWorld, UnitArchetype, UnitCatalog};
use sim_map::{CliffLevel, GameMap, MapCell};
use sim_types::{
    AbilityEffectSpec, AttackOrigin, EntityId, FactionId, ModeDirection, PlayerCommand, PlayerId,
    PlayerSlot, PlayerUpgradeState, SimScalar, SimVec2, Tick, TickBundle, UnitOrder, UnitTypeId,
};
use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use support::{faction_ids, first_difference, shipped, TwinMap};

type TestResult = Result<(), Box<dyn Error>>;

/// The player of the faction under test.
const ME: PlayerId = PlayerId(0);
/// The Automaton Directorate's player.
const ENEMY: PlayerId = PlayerId(1);
/// Side of the flat square map, in cells.
const SIDE: u32 = 64;
/// Length of the match, in ticks.
const TICKS: u32 = 1_500;
/// Tick at which the Marine analogues are ordered onto the Spawning Pool analogue.
const ASSAULT_TICK: u32 = 300;
/// Number of Marine analogues.
const MARINES: i32 = 24;
const SEED: u64 = 1_009;

/// The analogue of a row: its `sc2_analogue` up to the first " (".
fn analogue(archetype: &UnitArchetype) -> &str {
    archetype
        .sc2_analogue()
        .and_then(|analogue| analogue.split(" (").next())
        .unwrap_or_default()
}

/// The row of `faction` (any faction when `None`) whose analogue is `name`; it must be unique.
fn by_analogue(
    catalog: &UnitCatalog,
    faction: Option<FactionId>,
    name: &str,
) -> Result<UnitTypeId, String> {
    let mut rows = catalog.archetypes().filter(|archetype| {
        analogue(archetype) == name && faction.is_none_or(|faction| archetype.faction == faction)
    });
    let row = rows
        .next()
        .ok_or_else(|| format!("no row with the analogue {name}"))?;
    if rows.next().is_some() {
        return Err(format!("two rows with the analogue {name}"));
    }
    Ok(row.unit_type_id)
}

/// The index of the first ability of `row` that `wanted` accepts.
fn ability(
    catalog: &UnitCatalog,
    row: UnitTypeId,
    wanted: impl Fn(&sim_types::AbilitySpec) -> bool,
) -> Result<u8, Box<dyn Error>> {
    let index = catalog
        .get(row)?
        .abilities
        .iter()
        .position(wanted)
        .ok_or("the ability")?;
    Ok(u8::try_from(index)?)
}

/// The rows, abilities and upgrade the script uses, found in the faction under test.
struct Rows {
    hatchery: UnitTypeId,
    lair: UnitTypeId,
    pool: UnitTypeId,
    nest: UnitTypeId,
    den: UnitTypeId,
    evolution: UnitTypeId,
    overlord: UnitTypeId,
    queen: UnitTypeId,
    drone: UnitTypeId,
    zergling: UnitTypeId,
    baneling: UnitTypeId,
    hydralisk: UnitTypeId,
    lurker: UnitTypeId,
    broodling: UnitTypeId,
    tumor: UnitTypeId,
    marine: UnitTypeId,
    inject: u8,
    place_tumor: u8,
    burrow: u8,
    /// The quickest upgrade researched at one of the spawned structures with no other
    /// requirement, and the structure.
    upgrade: (u32, UnitTypeId),
}

impl Rows {
    fn of(
        units: &UnitCatalog,
        upgrades: &UpgradeCatalog,
        faction: FactionId,
    ) -> Result<Self, Box<dyn Error>> {
        let row = |name: &str| by_analogue(units, Some(faction), name);
        let queen = row("Queen")?;
        let lurker = row("Lurker")?;
        let tumor = row("Creep Tumor")?;
        let tumor_slug = units.get(tumor)?.slug.clone();
        let spawned = [
            row("Hatchery")?,
            row("Lair")?,
            row("Spawning Pool")?,
            row("Baneling Nest")?,
            row("Lurker Den")?,
            row("Evolution Chamber")?,
        ];
        let slug_of = |id: UnitTypeId| units.get(id).map(|a| a.slug.clone());
        let spawned_slugs = spawned
            .iter()
            .map(|id| slug_of(*id))
            .collect::<Result<BTreeSet<_>, _>>()?;
        let upgrade = upgrades
            .upgrades()
            .filter(|u| u.faction == faction && spawned_slugs.contains(&u.researched_at))
            .filter(|u| {
                u.requires_structures
                    .iter()
                    .all(|s| spawned_slugs.contains(s))
            })
            .min_by_key(|u| (u.research_ticks, u.upgrade_id))
            .ok_or("a researchable upgrade")?;
        let lab = units
            .get_by_slug(&upgrade.researched_at)
            .ok_or("the research structure")?
            .unit_type_id;
        Ok(Self {
            hatchery: spawned[0],
            lair: spawned[1],
            pool: spawned[2],
            nest: spawned[3],
            den: spawned[4],
            evolution: spawned[5],
            overlord: row("Overlord")?,
            queen,
            drone: row("Drone")?,
            zergling: row("Zergling")?,
            baneling: row("Baneling")?,
            hydralisk: row("Hydralisk")?,
            lurker,
            broodling: row("Broodling")?,
            tumor,
            marine: by_analogue(units, None, "Marine")?,
            inject: ability(units, queen, |a| a.name == "Inject Larva")?,
            place_tumor: ability(
                units,
                queen,
                |a| matches!(&a.effect, AbilityEffectSpec::PlaceStructure(spec) if spec.structure == tumor_slug),
            )?,
            burrow: ability(units, lurker, |a| {
                matches!(a.effect, AbilityEffectSpec::SwitchMode { .. })
            })?,
            upgrade: (upgrade.upgrade_id, lab),
        })
    }
}

fn centre(x: i32, y: i32) -> SimVec2 {
    SimVec2::from_i32(x, y) + SimVec2::new(SimScalar::HALF, SimScalar::HALF)
}

/// One world playing the script for the faction under test.
struct Match {
    world: SimWorld,
    rows: Rows,
    hatchery: EntityId,
    pool: EntityId,
    lab: EntityId,
    queen: EntityId,
    hydralisk: EntityId,
    marines: Vec<EntityId>,
    morphed_baneling: bool,
    burrowed: bool,
    /// Every unit kind that existed after some tick.
    seen: BTreeSet<UnitTypeId>,
}

impl Match {
    fn new(catalogs: RuntimeCatalogs, faction: FactionId) -> Result<Self, Box<dyn Error>> {
        let rows = Rows::of(&catalogs.units, &catalogs.upgrades, faction)?;
        let map = GameMap::new(SIDE, SIDE, MapCell::default_ground(CliffLevel(0)))?;
        let mut world = SimWorld::with_catalogs(map, SEED, catalogs.units, catalogs.upgrades)?;
        let resources = &mut world.player_resources[PlayerSlot::ALL[0]];
        resources.minerals = 10_000;
        resources.gas = 10_000;
        let hatchery = world.spawn_structure(rows.hatchery, ME, 20, 20)?;
        let pool = world.spawn_structure(rows.pool, ME, 10, 28)?;
        let mut structures = BTreeMap::from([(rows.hatchery, hatchery), (rows.pool, pool)]);
        let others = [
            (rows.lair, (36, 20)),
            (rows.nest, (28, 12)),
            (rows.den, (12, 12)),
            (rows.evolution, (28, 28)),
        ];
        for (kind, cell) in others {
            structures.insert(kind, world.spawn_structure(kind, ME, cell.0, cell.1)?);
        }
        let lab = *structures
            .get(&rows.upgrade.1)
            .ok_or("the research structure stands")?;
        for _ in 0..3 {
            world
                .spawn_larva(hatchery)?
                .ok_or("the hall spawns larva")?;
        }
        for spot in [(18, 34), (26, 34)] {
            world.spawn_unit(rows.overlord, ME, centre(spot.0, spot.1))?;
        }
        let queen = world.spawn_unit(rows.queen, ME, centre(22, 27))?;
        if let Some(entity) = world.entities.get_mut(&queen) {
            entity.energy = SimScalar::from_num(75);
        }
        let hydralisk = world.spawn_unit(rows.hydralisk, ME, centre(30, 50))?;
        world.spawn_unit(rows.hydralisk, ME, centre(32, 50))?;
        let mut marines = Vec::new();
        for index in 0..MARINES {
            let at = centre(50 + index % 6, 40 + index / 6);
            marines.push(world.spawn_unit(rows.marine, ENEMY, at)?);
        }
        Ok(Self {
            world,
            rows,
            hatchery,
            pool,
            lab,
            queen,
            hydralisk,
            marines,
            morphed_baneling: false,
            burrowed: false,
            seen: BTreeSet::new(),
        })
    }

    /// The first entity of `kind` owned by `ME`, in id order.
    fn first_of(&self, kind: UnitTypeId) -> Option<EntityId> {
        self.world
            .entities
            .values()
            .find(|entity| entity.unit_type_id == kind && entity.owner == ME)
            .map(|entity| entity.id)
    }

    /// This tick's commands.
    fn commands(&mut self) -> Vec<PlayerCommand> {
        let mine = |entity: EntityId, order: UnitOrder| PlayerCommand {
            player_id: ME,
            entities: vec![entity],
            order,
            queue: false,
        };
        let rows = &self.rows;
        let mut commands = Vec::new();
        match self.world.current_tick {
            1 => commands.push(mine(
                self.queen,
                UnitOrder::CastAbility {
                    ability_index: rows.inject,
                    target_pos: None,
                    target_entity: Some(self.hatchery),
                },
            )),
            2 => commands.push(mine(
                self.hatchery,
                UnitOrder::Produce {
                    unit_type: rows.zergling,
                },
            )),
            3 => commands.push(mine(
                self.hatchery,
                UnitOrder::Produce {
                    unit_type: rows.drone,
                },
            )),
            4 => commands.push(mine(
                self.lab,
                UnitOrder::Research {
                    upgrade: rows.upgrade.0,
                },
            )),
            5 => commands.push(mine(self.hydralisk, UnitOrder::Morph { into: rows.lurker })),
            40 => commands.push(mine(
                self.queen,
                UnitOrder::CastAbility {
                    ability_index: rows.place_tumor,
                    target_pos: Some(centre(22, 30)),
                    target_entity: None,
                },
            )),
            ASSAULT_TICK => commands.push(PlayerCommand {
                player_id: ENEMY,
                entities: self.marines.clone(),
                order: UnitOrder::AttackTarget {
                    target: self.pool,
                    origin: AttackOrigin::Explicit,
                },
                queue: false,
            }),
            _ => {}
        }
        if !self.morphed_baneling {
            if let Some(zergling) = self.first_of(rows.zergling) {
                self.morphed_baneling = true;
                commands.push(mine(
                    zergling,
                    UnitOrder::Morph {
                        into: rows.baneling,
                    },
                ));
            }
        }
        if !self.burrowed {
            if let Some(lurker) = self.first_of(rows.lurker) {
                self.burrowed = true;
                commands.push(mine(
                    lurker,
                    UnitOrder::SwitchMode {
                        ability_index: rows.burrow,
                        direction: ModeDirection::Enter,
                        target: None,
                    },
                ));
            }
        }
        commands
    }

    /// Steps one tick of the script; every command must be accepted with no diagnostic.
    fn step(&mut self) -> TestResult {
        let commands = self.commands();
        self.world.step(&TickBundle {
            tick: Tick(self.world.current_tick),
            commands,
            state_checksum: None,
        });
        assert_eq!(self.world.diagnostics(), [], "no diagnostic");
        self.world.validate_supply_ledger()?;
        for outcome in self.world.game_command_outcomes() {
            assert!(outcome.result.is_ok(), "refused: {outcome:?}");
        }
        self.seen.extend(
            self.world
                .entities
                .values()
                .map(|entity| entity.unit_type_id),
        );
        Ok(())
    }

    /// The world's state as one `Debug` text, identities rewritten by `map`. Upgrade states are
    /// rebuilt under `map` first, because their maps are keyed by slugs whose order the
    /// rewrite need not keep.
    fn state(&self, map: &TwinMap) -> String {
        let world = &self.world;
        let upgrades: Vec<String> = PlayerSlot::ALL
            .iter()
            .map(|slot| upgrade_state(&world.player_upgrades[*slot], map))
            .collect();
        let resources: Vec<_> = PlayerSlot::ALL
            .iter()
            .map(|slot| world.player_resources[*slot])
            .collect();
        let text = format!(
            "tick {} entities {:?} projectiles {:?} resources {:?} creep {:?} match {:?}",
            world.current_tick,
            world.entities,
            world.projectiles,
            resources,
            world.creep(),
            world.match_state,
        );
        format!("{} upgrades {upgrades:?}", map.apply(&text))
    }
}

/// `state` under `map`, its slug-keyed collections re-sorted by their rewritten keys.
fn upgrade_state(state: &PlayerUpgradeState, map: &TwinMap) -> String {
    let slugs: BTreeSet<&str> = state
        .completed_upgrade_slugs
        .iter()
        .map(|slug| map.slug(slug))
        .collect();
    let modifiers: BTreeMap<&str, String> = state
        .unit_stat_modifiers
        .iter()
        .map(|(slug, deltas)| (map.slug(slug), map.apply(&format!("{deltas:?}"))))
        .collect();
    let abilities: BTreeMap<&str, &BTreeSet<String>> = state
        .unlocked_abilities
        .iter()
        .map(|(slug, names)| (map.slug(slug), names))
        .collect();
    let levels = map.apply(&format!(
        "{:?} {:?} {}",
        state.weapon_levels, state.armor_levels, state.shield_level
    ));
    format!("{levels} {slugs:?} {modifiers:?} {abilities:?}")
}

/// T-M1: the Coven plays the Swarm's match tick for tick, identities aside.
#[test]
fn the_derived_faction_mirrors_its_source_tick_for_tick() -> TestResult {
    let (swarm_catalogs, derivation) = shipped()?;
    let (coven, swarm) = faction_ids(&swarm_catalogs, &derivation)?;
    let map = TwinMap::new(&swarm_catalogs, &derivation)?.with_all_weapon_names(&derivation)?;
    let identity = TwinMap::default();
    let (coven_catalogs, _) = shipped()?;
    let mut source = Match::new(swarm_catalogs, swarm)?;
    let mut derived = Match::new(coven_catalogs, coven)?;
    for _ in 0..TICKS {
        source.step()?;
        derived.step()?;
        let expected = source.state(&map);
        let actual = derived.state(&identity);
        assert!(
            expected == actual,
            "tick {}: the derived world left its source's:\n{}",
            source.world.current_tick,
            first_difference(&expected, &actual)
        );
    }
    let rows = &source.rows;
    for (kind, what) in [
        (rows.baneling, "a Baneling analogue"),
        (rows.lurker, "a Lurker analogue"),
        (rows.tumor, "a creep tumor"),
        (rows.broodling, "broodlings from the destroyed structure"),
    ] {
        assert!(
            source.seen.contains(&kind),
            "the script must produce {what}"
        );
    }
    assert!(source.burrowed, "the Lurker analogue was ordered to burrow");
    assert!(
        !source.world.entities.contains_key(&source.pool),
        "the Marine analogues destroy the structure"
    );
    let upgrades = &source.world.player_upgrades[PlayerSlot::ALL[0]];
    assert!(
        !upgrades.completed_upgrade_slugs.is_empty(),
        "the research completes"
    );
    let marines_alive = source
        .marines
        .iter()
        .filter(|marine| source.world.entities.contains_key(marine))
        .count();
    assert!(
        marines_alive < source.marines.len(),
        "the match must contain a real fight: no Marine analogue died"
    );
    Ok(())
}
