//! The scripted skirmish of `full_match_tests.rs`: one home player gathers, builds, trains and
//! destroys the other, from shipped data and through player commands alone.
//!
//! # Responsibility
//! Owns the match driver (the home player's [`Script`], [`advance`] and [`play`]) so that more
//! than one test binary can play the same match. `sim_core`'s `full_match_tests.rs` checks the
//! game loop with it; `asset_baker`'s `published_actions_match_tests.rs` holds the
//! publishable-actions rule to every state the match shows (plan
//! `2026-12-19-gate-boundary-and-sim-split` §6.3, WP-P1).
//!
//! # How it fits
//! Each test binary includes this file with `#[path = ".../support/full_match.rs"] mod
//! full_match;`. Each uses part of it, so it allows `dead_code`.
//!
//! # Invariants
//! - Scenario, map, loadouts and catalogs are the shipped files, embedded at compile time.
//! - After setup the world changes only through `TickBundle` commands. The script reads the
//!   world to decide what to do next, as a player reads the screen, and writes nothing.
//! - Every command the script issues must be accepted, and no tick may raise a diagnostic.

#![allow(dead_code)]

use sim_core::economy::TaskEventKind;
use sim_core::production::ProductionItem;
use sim_core::scenario::{build_world_with_catalogs, ScenarioManifest, StartLoadoutCatalog};
use sim_core::{SimWorld, UnitCatalog, UpgradeCatalog};
use sim_map::MapFile;
use sim_types::{
    AnimState, EntityId, PlayerCommand, PlayerId, PlayerSlot, RenderSnapshot, ResourceKind,
    ResourceNodeId, SimScalar, SimVec2, Tick, TickBundle, UnitOrder, UnitTypeId,
};
use std::collections::BTreeSet;
use std::error::Error;

pub const SCENARIO: &str = include_str!("../../../../assets/scenarios/skirmish.ron");
pub const MAP: &str = include_str!("../../../../assets/maps/showcase_canyon.scmap.ron");
pub const LOADOUTS: &str = include_str!("../../../../assets/catalog/start_loadouts.ron");
pub const UNITS: &str = include_str!("../../../../assets/catalog/units.ron");
pub const STRUCTURES: &str = include_str!("../../../../assets/catalog/structures.ron");
pub const UPGRADES: &str = include_str!("../../../../assets/catalog/upgrades.ron");
pub const PLACEMENT_RULES: &str = include_str!("../../../../assets/catalog/placement_rules.ron");

pub const HOME: PlayerId = PlayerId(0);
pub const AWAY: PlayerId = PlayerId(1);
pub const ARMY_SIZE: usize = 6;
pub const TICK_LIMIT: u32 = 12_000;

/// Minimum-corner cells of the home player's buildings, on open plateau clear of its nodes.
// (12, 2): plan `2026-11-20-resource-footprints` Amendment 2 puts a geyser's 3×3 at (0..2, 0..2),
// under the former site (2, 2).
pub const TRAINING_SITE: (u32, u32) = (12, 2);
pub const MODULE_SITE: (u32, u32) = (2, 7);
/// The home gas node the tech path takes: (10, 1), behind the base (re-laid by plan
/// `2026-11-20-resource-footprints` D-10; it was (15, 6), moved from (14, 6) by plan
/// `2026-11-19-footprint-flags` D-8).
pub const GAS_CELL: (u32, u32) = (10, 1);
/// A 3x3 extractor here is centred on [`GAS_CELL`].
pub const EXTRACTOR_SITE: (u32, u32) = (GAS_CELL.0 - 1, GAS_CELL.1 - 1);

/// The shipped units and structures with the shipped placement rules: the world places its
/// resource nodes by their footprints (plan `2026-11-20-resource-footprints` D-4).
pub fn units() -> Result<UnitCatalog, Box<dyn Error>> {
    let mut units =
        UnitCatalog::from_ron_str_bundle(&sim_fixtures::shipped_factions(), UNITS, STRUCTURES)?;
    units.set_placement_rules(sim_core::catalog::PlacementRules::from_ron_str(
        PLACEMENT_RULES,
    )?);
    Ok(units)
}

pub fn skirmish(seed: u64) -> Result<SimWorld, Box<dyn Error>> {
    let manifest = ScenarioManifest::from_ron_str(SCENARIO)?;
    let document = MapFile::from_ron_str(MAP)?.decode()?;
    let loadouts = StartLoadoutCatalog::from_ron_str(LOADOUTS)?;
    Ok(build_world_with_catalogs(
        &document,
        &loadouts,
        &manifest.players,
        seed,
        units()?,
        UpgradeCatalog::from_ron_str(&sim_fixtures::shipped_factions(), UPGRADES)?,
    )?)
}

pub fn type_of(world: &SimWorld, slug: &str) -> Result<UnitTypeId, Box<dyn Error>> {
    Ok(world.catalog.id_by_slug(slug).ok_or(slug.to_owned())?)
}

pub fn command(entities: Vec<EntityId>, order: UnitOrder) -> PlayerCommand {
    PlayerCommand {
        player_id: HOME,
        entities,
        order,
        queue: false,
    }
}

pub fn build_order(unit_type: UnitTypeId, (cell_x, cell_y): (u32, u32)) -> UnitOrder {
    UnitOrder::Build {
        structure_type: unit_type,
        cell_x,
        cell_y,
    }
}

/// What the home player has decided, in the order it plays.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Stage {
    OpenMining,
    RaiseTraining,
    RaiseExtractor,
    MineGas,
    RaiseModule,
    Research,
    TrainArmy,
    March,
    Assault,
}

/// The home player's script: reads the world, and answers with commands.
pub struct Script {
    pub stage: Stage,
    /// Whether to take the gas and research path before training.
    pub tech: bool,
    pub army_size: usize,
    pub workers: Vec<EntityId>,
    pub training: UnitTypeId,
    pub module: UnitTypeId,
    pub extractor: UnitTypeId,
    pub soldier: UnitTypeId,
    pub stim_upgrade: u32,
}

impl Script {
    pub fn new(world: &SimWorld, tech: bool) -> Result<Self, Box<dyn Error>> {
        let upgrade = world
            .upgrade_catalog
            .get_by_slug("overclock_stim")
            .ok_or("shipped upgrade")?;
        Ok(Self {
            stage: Stage::OpenMining,
            tech,
            army_size: if tech { 1 } else { ARMY_SIZE },
            workers: world
                .entities
                .values()
                .filter(|e| e.owner == HOME && !e.is_immobile)
                .map(|e| e.id)
                .collect(),
            training: type_of(world, "assembly_bay_dome")?,
            module: type_of(world, "tech_module_pod")?,
            extractor: type_of(world, "plasma_siphon_dome")?,
            soldier: type_of(world, "pulse_bot")?,
            stim_upgrade: upgrade.upgrade_id,
        })
    }

    pub fn own_building(world: &SimWorld, unit_type: UnitTypeId) -> Option<EntityId> {
        world
            .entities
            .values()
            .find(|e| e.owner == HOME && e.unit_type_id == unit_type)
            .map(|e| e.id)
    }

    pub fn finished(world: &SimWorld, unit_type: UnitTypeId) -> Option<EntityId> {
        Self::own_building(world, unit_type).filter(|id| world.entities[id].is_completed)
    }

    pub fn afford(world: &SimWorld, unit_type: UnitTypeId) -> bool {
        world.catalog.get(unit_type).is_ok_and(|arch| {
            let bank = &world.player_resources[PlayerSlot::ALL[0]];
            bank.minerals >= arch.mineral_cost && bank.gas >= arch.gas_cost
        })
    }

    pub fn home_nodes(world: &SimWorld, kind: ResourceKind) -> Vec<ResourceNodeId> {
        (0_u32..)
            .zip(world.map.resources())
            .filter(|(_, node)| node.kind == kind && node.cell.0 < 32 && node.cell.1 < 32)
            .map(|(index, _)| ResourceNodeId(index))
            .collect()
    }

    pub fn soldiers(&self, world: &SimWorld) -> Vec<EntityId> {
        world
            .entities
            .values()
            .filter(|e| e.owner == HOME && e.unit_type_id == self.soldier)
            .map(|e| e.id)
            .collect()
    }

    pub fn enemy_hall(world: &SimWorld) -> Option<(EntityId, SimVec2)> {
        world
            .entities
            .values()
            .find(|e| e.owner == AWAY && world.map.structures().contains_key(&e.id))
            .map(|e| (e.id, e.position))
    }

    pub fn research_done(world: &SimWorld) -> bool {
        world.player_upgrades[PlayerSlot::ALL[0]]
            .completed_upgrade_slugs
            .contains("overclock_stim")
    }

    #[expect(
        clippy::too_many_lines,
        reason = "one player's build order, read top to bottom"
    )]
    pub fn commands(&mut self, world: &SimWorld) -> Vec<PlayerCommand> {
        match self.stage {
            Stage::OpenMining => {
                let nodes = Self::home_nodes(world, ResourceKind::Mineral);
                self.stage = Stage::RaiseTraining;
                self.workers
                    .iter()
                    .zip(&nodes)
                    .map(|(worker, node)| {
                        command(vec![*worker], UnitOrder::Harvest { target: *node })
                    })
                    .collect()
            }
            Stage::RaiseTraining => {
                if Self::own_building(world, self.training).is_some() {
                    return Vec::new();
                }
                if !Self::afford(world, self.training) {
                    return Vec::new();
                }
                self.stage = if self.tech {
                    Stage::RaiseExtractor
                } else {
                    Stage::TrainArmy
                };
                vec![
                    command(
                        vec![self.workers[0]],
                        build_order(self.training, TRAINING_SITE),
                    ),
                    PlayerCommand {
                        queue: true,
                        ..command(
                            vec![self.workers[0]],
                            UnitOrder::Harvest {
                                target: Self::home_nodes(world, ResourceKind::Mineral)[0],
                            },
                        )
                    },
                ]
            }
            Stage::RaiseExtractor => {
                if Self::finished(world, self.training).is_none()
                    || !Self::afford(world, self.extractor)
                {
                    return Vec::new();
                }
                self.stage = Stage::MineGas;
                vec![command(
                    vec![self.workers[0]],
                    build_order(self.extractor, EXTRACTOR_SITE),
                )]
            }
            Stage::MineGas => {
                if Self::finished(world, self.extractor).is_none() {
                    return Vec::new();
                }
                self.stage = Stage::RaiseModule;
                let gas = Self::home_nodes(world, ResourceKind::Gas)
                    .into_iter()
                    .find(|node| world.map.resources()[node.0 as usize].cell == GAS_CELL);
                gas.map_or_else(Vec::new, |target| {
                    vec![command(
                        self.workers[..3].to_vec(),
                        UnitOrder::Harvest { target },
                    )]
                })
            }
            Stage::RaiseModule => {
                if !Self::afford(world, self.module) {
                    return Vec::new();
                }
                self.stage = Stage::Research;
                vec![
                    command(vec![self.workers[3]], build_order(self.module, MODULE_SITE)),
                    PlayerCommand {
                        queue: true,
                        ..command(
                            vec![self.workers[3]],
                            UnitOrder::Harvest {
                                target: Self::home_nodes(world, ResourceKind::Mineral)[3],
                            },
                        )
                    },
                ]
            }
            Stage::Research => {
                let barracks = Self::finished(world, self.training);
                if self.soldiers(world).is_empty() {
                    // Train the proof subject first: the queue is first in, first out.
                    let idle = barracks
                        .filter(|id| world.entities[id].production_queue.is_empty())
                        .filter(|_| Self::afford(world, self.soldier));
                    return idle.map_or_else(Vec::new, |id| {
                        vec![command(
                            vec![id],
                            UnitOrder::Produce {
                                unit_type: self.soldier,
                            },
                        )]
                    });
                }
                let (Some(lab), Some(_)) = (
                    Self::finished(world, self.training),
                    Self::finished(world, self.module),
                ) else {
                    return Vec::new();
                };
                let cost = world.upgrade_catalog.get_by_id(self.stim_upgrade);
                let bank = &world.player_resources[PlayerSlot::ALL[0]];
                if !cost.is_some_and(|c| bank.minerals >= c.mineral_cost && bank.gas >= c.gas_cost)
                {
                    return Vec::new();
                }
                self.stage = Stage::TrainArmy;
                vec![command(
                    vec![lab],
                    UnitOrder::Research {
                        upgrade: self.stim_upgrade,
                    },
                )]
            }
            Stage::TrainArmy => {
                let soldiers = self.soldiers(world).len();
                let Some(barracks) = Self::finished(world, self.training) else {
                    return Vec::new();
                };
                let queued = world.entities[&barracks]
                    .production_queue
                    .iter()
                    .filter(|job| matches!(job.item, ProductionItem::Unit(_)))
                    .count();
                if soldiers >= self.army_size {
                    if !self.tech {
                        self.stage = Stage::March;
                    } else if Self::research_done(world) {
                        self.stage = Stage::Assault;
                    }
                    return Vec::new();
                }
                if soldiers + queued < self.army_size
                    && queued < 2
                    && Self::afford(world, self.soldier)
                {
                    return vec![command(
                        vec![barracks],
                        UnitOrder::Produce {
                            unit_type: self.soldier,
                        },
                    )];
                }
                Vec::new()
            }
            Stage::March => {
                self.stage = Stage::Assault;
                let Some((_, hall)) = Self::enemy_hall(world) else {
                    return Vec::new();
                };
                let target = SimVec2::new(hall.x - SimScalar::from_num(6), hall.y);
                vec![command(
                    self.soldiers(world),
                    UnitOrder::AttackMove { target },
                )]
            }
            Stage::Assault if self.tech => {
                vec![command(self.soldiers(world), UnitOrder::UseStim)]
            }
            Stage::Assault => {
                let Some((hall_id, hall)) = Self::enemy_hall(world) else {
                    return Vec::new();
                };
                let soldiers = self.soldiers(world);
                let near = soldiers
                    .iter()
                    .any(|id| world.entities[id].position.distance(hall) < SimScalar::from_num(9));
                let on_target = soldiers.iter().all(|id| {
                    matches!(
                        world.entities[id].order_queue.front(),
                        Some(UnitOrder::AttackTarget { target, .. }) if *target == hall_id
                    )
                });
                // Clear the defenders first: a focused army does not answer them.
                let defended = world
                    .entities
                    .values()
                    .any(|e| e.owner == AWAY && !e.is_immobile);
                if near && !on_target && !defended {
                    vec![command(soldiers, UnitOrder::attack(hall_id))]
                } else {
                    Vec::new()
                }
            }
        }
    }
}

/// Everything a finished game leaves behind for comparison.
pub struct Played {
    pub world: SimWorld,
    pub last: RenderSnapshot,
    pub checksums: Vec<u64>,
    /// Every `(identity, animation state)` any snapshot of the match showed.
    pub published: BTreeSet<(UnitTypeId, AnimState)>,
}

/// A home player's script: what it orders this tick, and where it stands, for a stall report.
pub trait Plays {
    fn commands(&mut self, world: &SimWorld) -> Vec<PlayerCommand>;
    fn stage(&self) -> String;
}

impl Plays for Script {
    fn commands(&mut self, world: &SimWorld) -> Vec<PlayerCommand> {
        Self::commands(self, world)
    }

    fn stage(&self) -> String {
        format!("{:?}", self.stage)
    }
}

/// Plays one tick of the script and holds the world to the rules of this test.
pub fn advance(
    world: &mut SimWorld,
    script: &mut dyn Plays,
    last: &mut RenderSnapshot,
) -> Result<(), String> {
    if world.current_tick >= TICK_LIMIT {
        return Err(format!(
            "stalled at {} with {:?}",
            script.stage(),
            world.player_resources[PlayerSlot::ALL[0]]
        ));
    }
    let bundle = TickBundle {
        tick: Tick(world.current_tick),
        commands: script.commands(world),
        state_checksum: None,
    };
    world.step_into(&bundle, last);
    if !world.diagnostics().is_empty() {
        return Err(format!(
            "tick {}: {:?}",
            world.current_tick,
            world.diagnostics()
        ));
    }
    for outcome in world.game_command_outcomes() {
        outcome
            .result
            .as_ref()
            .map_err(|e| format!("{outcome:?}: {e}"))?;
    }
    for outcome in world.production_outcomes() {
        outcome
            .result
            .as_ref()
            .map_err(|e| format!("{outcome:?}: {e}"))?;
    }
    for outcome in world.movement_outcomes() {
        outcome
            .result
            .as_ref()
            .map_err(|e| format!("{outcome:?}: {e}"))?;
    }
    for event in world.task_events() {
        if !matches!(event.kind, TaskEventKind::StructureCompleted { .. }) {
            return Err(format!("{event:?}"));
        }
    }
    Ok(())
}

pub fn play(seed: u64) -> Result<Played, String> {
    let mut world = skirmish(seed).map_err(|e| e.to_string())?;
    let mut script = Script::new(&world, false).map_err(|e| e.to_string())?;
    let mut last = RenderSnapshot::default();
    let mut checksums = Vec::new();
    let mut published = BTreeSet::new();
    while !world.match_state.result.is_over() {
        advance(&mut world, &mut script, &mut last)?;
        published.extend(
            last.bubbles
                .iter()
                .map(|bubble| (bubble.unit_type, bubble.anim_state)),
        );
        if world.current_tick.is_multiple_of(250) {
            checksums.push(world.last_checksum());
        }
    }
    checksums.push(world.last_checksum());
    Ok(Played {
        world,
        last,
        checksums,
        published,
    })
}

/// Plays each seed twice, in parallel, since one match takes half a minute in a debug build.
pub fn play_pairs(seeds: &[u64]) -> Result<Vec<(Played, Played)>, Box<dyn Error>> {
    let pairs = std::thread::scope(|scope| {
        let runs: Vec<_> = seeds
            .iter()
            .map(|&seed| {
                (
                    scope.spawn(move || play(seed)),
                    scope.spawn(move || play(seed)),
                )
            })
            .collect();
        runs.into_iter()
            .map(|(first, second)| {
                let join = |run: std::thread::ScopedJoinHandle<'_, Result<Played, String>>| {
                    run.join().map_err(|_| "match thread panicked".to_owned())?
                };
                Ok::<_, String>((join(first)?, join(second)?))
            })
            .collect::<Result<Vec<_>, String>>()
    })?;
    Ok(pairs)
}
