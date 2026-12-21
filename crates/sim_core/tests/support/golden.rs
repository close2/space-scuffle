//! The golden replay driver, shared by `golden_replay_tests.rs` and `boundary_digest_tests.rs`.
//!
//! # Responsibility
//! Owns the four embedded golden fixtures, their decoded script ([`GoldenReplay`]) and the one
//! loop that plays a script through the public tick API ([`replay_with`]): it builds the world
//! (the shipped default arena, or a named shipped start), spawns the script's squads, research
//! and structures, issues each scripted order as a `PlayerCommand` on its tick, steps, rejects
//! any simulation diagnostic, and records the world checksum at every checkpoint. A
//! [`ReplayObserver`] watches each tick and each checkpoint, where it also receives the render
//! snapshot the step wrote.
//!
//! # How it fits
//! `golden_replay_tests.rs` compares the checkpoint checksums with the recorded lists (the
//! cross-platform determinism claim); `boundary_digest_tests.rs` (plan
//! `2026-12-19-gate-boundary-and-sim-split` D-3 section 1) hashes the snapshot and player views at
//! the same checkpoints. Both load this file with `#[path]`, so there is one driver and the
//! digest replays exactly what the golden test replays. Each test file uses part of this module,
//! so it allows `dead_code`.
//!
//! # Invariants
//! - Fixtures and maps are embedded at compile time: the driver reads no file, which is what
//!   lets the golden test run under wasmtime with no preopened directories.
//! - Orders go through `PlayerCommand` only; no entity state is injected.
//! - An observer only reads the world after the populate step; the checksums do not depend on
//!   which observer watches.

#![allow(dead_code)]

use serde::Deserialize;
use sim_core::catalog::{MovementPipeline, MovementRules};
use sim_core::SimWorld;
use sim_map::MapFile;
use sim_types::{
    EntityId, PlayerCommand, PlayerId, RenderSnapshot, SimScalar, SimVec2, Tick, TickBundle,
    UnitOrder,
};
use std::collections::BTreeMap;
use std::error::Error;

/// The long, broad battle fixture.
pub const FIXTURE: &str = include_str!("../fixtures/golden_replay.ron");
/// The phase-order fixture.
pub const ORDERS_FIXTURE: &str = include_str!("../fixtures/golden_replay_orders.ron");
/// The derived faction against its source.
pub const COVEN_FIXTURE: &str = include_str!("../fixtures/golden_replay_coven.ron");
/// The shipped Sylvan Swarm start.
pub const SWARM_FIXTURE: &str = include_str!("../fixtures/golden_replay_swarm.ron");
/// The shipped default arena, the world of a fixture with no `start`.
pub const MAP: &str = include_str!("../../../../assets/maps/default_arena.scmap.ron");
/// The four golden fixtures, by name, in the order the tests replay them.
pub const FIXTURES: [(&str, &str); 4] = [
    ("golden_replay", FIXTURE),
    ("golden_replay_orders", ORDERS_FIXTURE),
    ("golden_replay_coven", COVEN_FIXTURE),
    ("golden_replay_swarm", SWARM_FIXTURE),
];

/// The shipped starts a fixture may name, each with its scenario and map, embedded.
pub const STARTS: [(&str, &str, &str); 1] = [(
    "swarm_skirmish",
    include_str!("../../../../assets/scenarios/swarm_skirmish.ron"),
    include_str!("../../../../assets/maps/showcase_canyon.scmap.ron"),
)];

/// Decoded replay script and its recorded checksums.
#[derive(Debug, Deserialize)]
pub struct GoldenReplay {
    /// The checksum schema the list was recorded with.
    pub checksum_schema: u32,
    /// The shipped start the world is built from ([`STARTS`]); `None` for the default arena,
    /// empty.
    #[serde(default)]
    pub start: Option<String>,
    /// The movement pipeline the replay plays under, replacing the shipped one: `"cleanroom"`
    /// (plan `2026-12-20-cleanroom-movement` WP-C5); `None` for the shipped pipeline.
    #[serde(default)]
    pub pipeline: Option<String>,
    /// The world seed.
    pub seed: u64,
    /// Ticks the replay plays.
    pub total_ticks: u32,
    /// Ticks between two recorded checksums.
    pub checkpoint_interval: u32,
    /// The forces spawned before the first tick.
    pub squads: Vec<Squad>,
    /// Upgrades completed before the first tick.
    pub research: Vec<CompletedResearch>,
    /// Structures placed before the first tick.
    pub structures: Vec<StructureSpawn>,
    /// The scripted orders.
    pub orders: Vec<ScriptedOrder>,
    /// The recorded checksum at each checkpoint.
    pub checksums: Vec<u64>,
}

/// A named rectangular group of identical units.
#[derive(Debug, Deserialize)]
pub struct Squad {
    name: String,
    player: u8,
    slug: String,
    count: u32,
    origin: (i32, i32),
    columns: u32,
}

/// One upgrade completed before the replay starts.
#[derive(Debug, Deserialize)]
pub struct CompletedResearch {
    player: u8,
    upgrade: String,
}

/// One structure placed before the replay starts.
#[derive(Debug, Deserialize)]
pub struct StructureSpawn {
    player: u8,
    slug: String,
    cell: (u32, u32),
}

/// Orders issued to whole squads at a fixed tick.
#[derive(Debug, Deserialize)]
pub struct ScriptedOrder {
    tick: u32,
    squads: Vec<String>,
    order: ScriptedOrderKind,
}

/// The subset of `UnitOrder` the replay exercises, in whole world units.
#[derive(Debug, Clone, Copy, Deserialize)]
pub enum ScriptedOrderKind {
    Move(i32, i32),
    AttackMove(i32, i32),
    HoldPosition,
    Stop,
    UseStim,
    /// Each member casts its first ability that lays a structure at the point (plan
    /// `2026-12-15-swarm-playable` WP7: the Queen analogue's Spawn Creep Tumor).
    LayStructure(i32, i32),
}

impl ScriptedOrderKind {
    /// The order for the squad `members` in `world`; only [`Self::LayStructure`] reads their
    /// archetype, from the first member still in the world.
    fn to_unit_order(
        self,
        world: &SimWorld,
        members: &[EntityId],
    ) -> Result<UnitOrder, Box<dyn Error>> {
        let point = |x, y| SimVec2::from_i32(x, y);
        Ok(match self {
            Self::Move(x, y) => UnitOrder::Move {
                target: point(x, y),
            },
            Self::AttackMove(x, y) => UnitOrder::AttackMove {
                target: point(x, y),
            },
            Self::HoldPosition => UnitOrder::HoldPosition,
            Self::Stop => UnitOrder::Stop,
            Self::UseStim => UnitOrder::UseStim,
            Self::LayStructure(x, y) => {
                let kind = members
                    .iter()
                    .find_map(|id| world.entities.get(id))
                    .map(|entity| entity.unit_type_id)
                    .ok_or("the squad has no member left to lay a structure")?;
                let index = world
                    .catalog
                    .get(kind)?
                    .abilities
                    .iter()
                    .position(|ability| {
                        matches!(
                            ability.effect,
                            sim_types::AbilityEffectSpec::PlaceStructure(_)
                        )
                    })
                    .ok_or("the squad lays no structure")?;
                let centre = SimVec2::new(SimScalar::HALF, SimScalar::HALF);
                UnitOrder::CastAbility {
                    ability_index: u8::try_from(index)?,
                    target_pos: Some(point(x, y) + centre),
                    target_entity: None,
                }
            }
        })
    }
}

/// Owning player and unit identities of each named squad.
pub type SquadRoster = BTreeMap<String, (u8, Vec<EntityId>)>;

/// Spawns the script's forces and returns the unit identities of each named squad.
pub fn populate(
    world: &mut SimWorld,
    replay: &GoldenReplay,
) -> Result<SquadRoster, Box<dyn Error>> {
    let half = SimScalar::HALF;
    let mut squads = BTreeMap::new();
    for squad in &replay.squads {
        let unit_type = world
            .catalog
            .id_by_slug(&squad.slug)
            .ok_or_else(|| format!("unknown fixture unit {}", squad.slug))?;
        let mut members = Vec::new();
        for index in 0..squad.count {
            let column = i32::try_from(index % squad.columns)?;
            let row = i32::try_from(index / squad.columns)?;
            let spawn = SimVec2::from_i32(squad.origin.0 + column, squad.origin.1 + row);
            let spawn = SimVec2::new(spawn.x + half, spawn.y + half);
            members.push(world.spawn_unit(unit_type, PlayerId(squad.player), spawn)?);
        }
        squads.insert(squad.name.clone(), (squad.player, members));
    }
    for research in &replay.research {
        world.research_upgrade(PlayerId(research.player), &research.upgrade)?;
    }
    for structure in &replay.structures {
        let structure_type = world
            .catalog
            .id_by_slug(&structure.slug)
            .ok_or_else(|| format!("unknown fixture structure {}", structure.slug))?;
        world.spawn_structure(
            structure_type,
            PlayerId(structure.player),
            structure.cell.0,
            structure.cell.1,
        )?;
    }
    Ok(squads)
}

/// Watches a replay tick by tick, through the public world state only.
pub trait ReplayObserver {
    /// Called once with the populated world before the first tick; nothing by default.
    fn prepare(&mut self, _world: &mut SimWorld) -> Result<(), Box<dyn Error>> {
        Ok(())
    }
    /// Called with the world as it stands before each tick is stepped.
    fn before_step(&mut self, world: &SimWorld) -> Result<(), Box<dyn Error>>;
    /// Called with the world after each tick, once its diagnostics are known to be empty.
    fn after_step(&mut self, world: &SimWorld) -> Result<(), Box<dyn Error>>;
    /// Called after [`Self::after_step`] on each checkpoint tick, with the number of ticks
    /// played (`tick + 1`) and the render snapshot that tick's step wrote; nothing by default.
    fn at_checkpoint(
        &mut self,
        _ticks_played: u32,
        _world: &SimWorld,
        _snapshot: &RenderSnapshot,
    ) -> Result<(), Box<dyn Error>> {
        Ok(())
    }
}

/// Observer for replays that only compare checksums.
pub struct ChecksumsOnly;

impl ReplayObserver for ChecksumsOnly {
    fn before_step(&mut self, _world: &SimWorld) -> Result<(), Box<dyn Error>> {
        Ok(())
    }

    fn after_step(&mut self, _world: &SimWorld) -> Result<(), Box<dyn Error>> {
        Ok(())
    }
}

/// What a replay left: the checksum at each checkpoint, the final world, and the entities that
/// stood before the first tick.
pub struct Replayed {
    /// The checksum at each checkpoint.
    pub checksums: Vec<u64>,
    /// The world after the last tick.
    pub world: SimWorld,
    /// The entities present before the first tick.
    pub initial: Vec<EntityId>,
}

/// Runs the script under its fixture's pipeline, returning the checksum recorded at each
/// checkpoint.
pub fn replay_checksums(
    replay: &GoldenReplay,
    observer: &mut dyn ReplayObserver,
) -> Result<Replayed, Box<dyn Error>> {
    let rules = match replay.pipeline.as_deref() {
        None => None,
        Some("cleanroom") => Some(rules_for(MovementPipeline::Cleanroom)?),
        Some(other) => return Err(format!("unknown fixture pipeline {other}").into()),
    };
    replay_with(replay, observer, rules, false)
}

/// The shipped movement rules with `pipeline` in place of the shipped pipeline.
pub fn rules_for(pipeline: MovementPipeline) -> Result<MovementRules, Box<dyn Error>> {
    let shipped = sim_fixtures::shipped_catalogs().units.movement_rules();
    let contact = sim_core::catalog::ContactRules {
        pipeline,
        ..shipped.contact()
    };
    Ok(shipped.with_contact(contact)?)
}

/// The script's world before its first tick, with the catalog's movement rules replaced by
/// `rules` when given, and the unit identities of each named squad.
pub fn build(
    replay: &GoldenReplay,
    rules: Option<MovementRules>,
) -> Result<(SimWorld, SquadRoster), Box<dyn Error>> {
    let mut world = match replay.start.as_deref() {
        None => sim_fixtures::world(
            MapFile::from_ron_str(MAP)?.decode()?.to_game_map()?,
            replay.seed,
        ),
        Some(start) => {
            let (_, scenario, map) = STARTS
                .iter()
                .find(|(name, ..)| *name == start)
                .ok_or_else(|| format!("unknown fixture start {start}"))?;
            let manifest = sim_core::scenario::ScenarioManifest::from_ron_str(scenario)?;
            assert_eq!(
                manifest.seed, replay.seed,
                "{start}: the fixture plays the scenario's seed"
            );
            let document = MapFile::from_ron_str(map)?.decode()?;
            sim_fixtures::scenario_world(
                &document,
                &sim_fixtures::shipped_loadouts(),
                &manifest.players,
                manifest.seed,
            )?
        }
    };
    if let Some(rules) = rules {
        world.catalog.set_movement_rules(rules);
    }
    let squads = populate(&mut world, replay)?;
    Ok((world, squads))
}

/// The commands the script gives on `tick`, every squad command split into one single-unit
/// command per member when `split` is true.
pub fn commands_at(
    replay: &GoldenReplay,
    squads: &SquadRoster,
    world: &SimWorld,
    tick: u32,
    split: bool,
) -> Result<Vec<PlayerCommand>, Box<dyn Error>> {
    let mut commands = Vec::new();
    for scripted in replay.orders.iter().filter(|order| order.tick == tick) {
        for name in &scripted.squads {
            let (player, members) = squads
                .get(name)
                .ok_or_else(|| format!("order names unknown squad {name}"))?;
            let selections: Vec<Vec<EntityId>> = if split {
                members.iter().map(|id| vec![*id]).collect()
            } else {
                vec![members.clone()]
            };
            let order = scripted.order.to_unit_order(world, members)?;
            commands.extend(selections.into_iter().map(|entities| PlayerCommand {
                player_id: PlayerId(*player),
                entities,
                order: order.clone(),
                queue: false,
            }));
        }
    }
    Ok(commands)
}

/// Runs the script with the catalog's movement rules replaced by `rules` when given, and with
/// every squad command split into one single-unit command per member when `split` is true.
pub fn replay_with(
    replay: &GoldenReplay,
    observer: &mut dyn ReplayObserver,
    rules: Option<MovementRules>,
    split: bool,
) -> Result<Replayed, Box<dyn Error>> {
    let (mut world, squads) = build(replay, rules)?;
    observer.prepare(&mut world)?;
    let initial: Vec<EntityId> = world.entities.keys().copied().collect();

    let mut checksums = Vec::new();
    for tick in 0..replay.total_ticks {
        let commands = commands_at(replay, &squads, &world, tick, split)?;
        observer.before_step(&world)?;
        let snapshot = world.step(&TickBundle {
            tick: Tick(tick),
            commands,
            state_checksum: None,
        });
        let diagnostics = world.drain_diagnostics().collect::<Vec<_>>();
        if !diagnostics.is_empty() {
            return Err(format!("tick {tick} diagnostics: {diagnostics:?}").into());
        }
        observer.after_step(&world)?;
        if (tick + 1) % replay.checkpoint_interval == 0 {
            checksums.push(world.last_checksum());
            observer.at_checkpoint(tick + 1, &world, &snapshot)?;
        }
    }
    Ok(Replayed {
        checksums,
        world,
        initial,
    })
}

/// The checksum list as a fixture records it, ready to paste over the recorded one.
pub fn render_checksum_list(checksums: &[u64]) -> String {
    let lines: Vec<String> = checksums
        .iter()
        .map(|checksum| format!("        {checksum:#018x},"))
        .collect();
    format!("    checksums: [\n{}\n    ],", lines.join("\n"))
}
