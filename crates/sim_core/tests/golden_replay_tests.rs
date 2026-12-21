//! Golden cross-platform replays: per-checkpoint `SimWorld` checksums.
//!
//! # Responsibility
//! Replays each embedded fixture through the public tick API on the shipped default arena
//! and compares the full-state checksum at every checkpoint with the recorded list:
//! - `fixtures/golden_replay.ron`: a long, broad battle (stim, structures, hold, stop).
//! - `fixtures/golden_replay_orders.ron`: a short script that pins two phase orders of
//!   `SimWorld::step_into` the broad battle does not: vision before target acquisition, and
//!   route upkeep before the arrival decision (Phase 9 §9 gap 4). Swapping either pair makes
//!   it diverge at a named checkpoint.
//! - `fixtures/golden_replay_coven.ron`: the derived faction against its source, two creep
//!   factions in one world (plan `2026-12-09-nocturne-coven-faction` T-M4).
//! - `fixtures/golden_replay_swarm.ron`: the shipped Sylvan Swarm start, `swarm_skirmish` on
//!   `showcase_canyon` (plan `2026-12-15-swarm-playable` D-7, WP7), with its natural larva, a
//!   Queen analogue laying a creep tumor that burrows and opens its footprint (D-8), and a fight.
//!   A fixture may name such a shipped start (`start`); its world is the scenario's, built from
//!   the embedded scenario, map and loadouts, before the fixture's own forces are added.
//!
//! # How it fits
//! This is the charter's cross-platform determinism claim made executable. CI runs this
//! same test file on Linux, Windows, macOS ARM64 and `wasm32-wasip1`, in debug and release,
//! so a divergence between targets or build profiles fails with the first differing tick.
//!
//! # Invariants
//! - Fixtures and map are embedded at compile time: the test has no filesystem access,
//!   which is what lets it run under wasmtime with no preopened directories.
//! - Orders go through `PlayerCommand` only; no entity state is injected.
//! - Every replay must contain a real fight, so a script that stops exercising combat fails
//!   rather than passing with a trivially stable checksum: some entity present before the first
//!   tick is gone at the end.
//! - The recorded schema must equal `CHECKSUM_SCHEMA_VERSION`, so a schema bump cannot pass
//!   without the fixtures being deliberately re-recorded.
//! - The phase-order fixture must keep containing the situation each order decides, observed
//!   from the replay itself, so an edit to the script cannot quietly drop it.

use serde::Deserialize;
use sim_core::catalog::{MovementPipeline, MovementRules};
use sim_core::checksum::CHECKSUM_SCHEMA_VERSION;
use sim_core::{Entity, SimWorld};
use sim_fixtures::trace::first_difference::{first_difference, Lockstep};
use sim_map::MapFile;
use sim_types::{
    EntityId, PlayerCommand, PlayerId, PlayerSlot, SimScalar, SimVec2, Tick, TickBundle, UnitOrder,
    VisibilityState,
};
use std::collections::BTreeMap;
use std::error::Error;

const FIXTURE: &str = include_str!("fixtures/golden_replay.ron");
const ORDERS_FIXTURE: &str = include_str!("fixtures/golden_replay_orders.ron");
const COVEN_FIXTURE: &str = include_str!("fixtures/golden_replay_coven.ron");
const SWARM_FIXTURE: &str = include_str!("fixtures/golden_replay_swarm.ron");
const CLEANROOM_FIXTURE: &str = include_str!("fixtures/golden_replay_cleanroom.ron");
const MAP: &str = include_str!("../../../assets/maps/default_arena.scmap.ron");
/// The shipped starts a fixture may name, each with its scenario and map, embedded.
const STARTS: [(&str, &str, &str); 1] = [(
    "swarm_skirmish",
    include_str!("../../../assets/scenarios/swarm_skirmish.ron"),
    include_str!("../../../assets/maps/showcase_canyon.scmap.ron"),
)];

/// Decoded replay script and its recorded checksums.
#[derive(Debug, Deserialize)]
struct GoldenReplay {
    checksum_schema: u32,
    /// The shipped start the world is built from ([`STARTS`]); `None` for the default arena,
    /// empty.
    #[serde(default)]
    start: Option<String>,
    /// The movement pipeline the replay plays under, replacing the shipped one: `"cleanroom"`
    /// (plan `2026-12-20-cleanroom-movement` WP-C5); `None` for the shipped pipeline.
    #[serde(default)]
    pipeline: Option<String>,
    seed: u64,
    total_ticks: u32,
    checkpoint_interval: u32,
    squads: Vec<Squad>,
    research: Vec<CompletedResearch>,
    structures: Vec<StructureSpawn>,
    orders: Vec<ScriptedOrder>,
    checksums: Vec<u64>,
}

/// A named rectangular group of identical units.
#[derive(Debug, Deserialize)]
struct Squad {
    name: String,
    player: u8,
    slug: String,
    count: u32,
    origin: (i32, i32),
    columns: u32,
}

/// One upgrade completed before the replay starts.
#[derive(Debug, Deserialize)]
struct CompletedResearch {
    player: u8,
    upgrade: String,
}

/// One structure placed before the replay starts.
#[derive(Debug, Deserialize)]
struct StructureSpawn {
    player: u8,
    slug: String,
    cell: (u32, u32),
}

/// Orders issued to whole squads at a fixed tick.
#[derive(Debug, Deserialize)]
struct ScriptedOrder {
    tick: u32,
    squads: Vec<String>,
    order: ScriptedOrderKind,
}

/// The subset of `UnitOrder` the replay exercises, in whole world units.
#[derive(Debug, Clone, Copy, Deserialize)]
enum ScriptedOrderKind {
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
type SquadRoster = BTreeMap<String, (u8, Vec<EntityId>)>;

/// Spawns the script's forces and returns the unit identities of each named squad.
fn populate(world: &mut SimWorld, replay: &GoldenReplay) -> Result<SquadRoster, Box<dyn Error>> {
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
trait ReplayObserver {
    /// Called once with the populated world before the first tick; nothing by default.
    fn prepare(&mut self, _world: &mut SimWorld) -> Result<(), Box<dyn Error>> {
        Ok(())
    }
    /// Called with the world as it stands before each tick is stepped.
    fn before_step(&mut self, world: &SimWorld) -> Result<(), Box<dyn Error>>;
    /// Called with the world after each tick, once its diagnostics are known to be empty.
    fn after_step(&mut self, world: &SimWorld) -> Result<(), Box<dyn Error>>;
}

/// Observer for replays that only compare checksums.
struct ChecksumsOnly;

impl ReplayObserver for ChecksumsOnly {
    fn before_step(&mut self, _world: &SimWorld) -> Result<(), Box<dyn Error>> {
        Ok(())
    }

    fn after_step(&mut self, _world: &SimWorld) -> Result<(), Box<dyn Error>> {
        Ok(())
    }
}

/// One entity as it stood before a tick, as far as the phase-order evidence needs it.
#[derive(Debug, Clone, Copy)]
struct Glimpse {
    /// Target the entity was engaging.
    target: Option<EntityId>,
    /// Bit `n` is set when player slot `n` had the entity's cell `Visible`.
    seen_by: u8,
    /// Position in world units.
    position: SimVec2,
    /// Goal of the `Move` order at the front of its queue, in world units.
    move_goal: Option<SimVec2>,
    /// Number of waypoints left in its stored route.
    route_len: usize,
}

impl Glimpse {
    fn of(world: &SimWorld, entity: &Entity) -> Result<Self, Box<dyn Error>> {
        let (x, y) = world.map.world_to_cell(entity.position)?;
        let mut seen_by = 0_u8;
        for slot in PlayerSlot::ALL {
            if world.vision_maps[slot].visibility_at(x, y) == VisibilityState::Visible {
                seen_by |= 1 << slot.index();
            }
        }
        Ok(Self {
            target: entity.current_target,
            seen_by,
            position: entity.position,
            move_goal: move_goal(entity),
            route_len: entity.current_funnel_waypoints.len(),
        })
    }

    fn seen_by(self, player: PlayerId) -> bool {
        player
            .slot()
            .is_some_and(|slot| self.seen_by & (1 << slot.index()) != 0)
    }
}

/// Goal of the `Move` order at the front of `entity`'s queue, in world units.
fn move_goal(entity: &Entity) -> Option<SimVec2> {
    match entity.order_queue.front() {
        Some(UnitOrder::Move { target }) => Some(*target),
        _ => None,
    }
}

/// Evidence, read from the replay itself, that the phase-order fixture still contains the
/// situations its two pinned orders decide.
///
/// - **Reveal acquisitions.** A unit that holds a new target after a tick, where that target's
///   cell was not `Visible` to the unit's owner before the tick, can only have acquired it
///   because this tick's vision update ran first. With acquisition before vision the unit
///   acquires one tick later, when the snapshot taken before that tick already shows the
///   target, so nothing is counted: this check is itself order-specific.
/// - **Mid-route repaths.** A unit still walking the same `Move` order whose stored route was
///   empty before the tick (dropped after a stall in a crowd) and holds a new route after it,
///   while still more than [`MID_ROUTE_DISTANCE`] from its goal. Route upkeep running before
///   the arrival decision is what re-routes such a unit; in the other order the arrival
///   decision sees the empty route as a last leg and may end the order beside a settled
///   friend. This check only proves the situation occurs; that the fixture diverges when the
///   order is swapped is proved by the mutation runs recorded with WP5.
#[derive(Debug, Default)]
struct PhaseOrderEvidence {
    before: BTreeMap<EntityId, Glimpse>,
    /// Acquisitions of a target its owner first saw during the same tick.
    reveal_acquisitions: u32,
    /// Units re-routed, mid-order and away from their goal, after their route was dropped.
    mid_route_repaths: u32,
}

/// Distance from its goal, in world units, beyond which a re-routed unit counts as mid-route.
const MID_ROUTE_DISTANCE: i32 = 2;

impl ReplayObserver for PhaseOrderEvidence {
    fn before_step(&mut self, world: &SimWorld) -> Result<(), Box<dyn Error>> {
        self.before.clear();
        for (id, entity) in &world.entities {
            self.before.insert(*id, Glimpse::of(world, entity)?);
        }
        Ok(())
    }

    fn after_step(&mut self, world: &SimWorld) -> Result<(), Box<dyn Error>> {
        for (id, entity) in &world.entities {
            let Some(was) = self.before.get(id) else {
                continue;
            };
            if let Some(target) = entity.current_target {
                let newly_hidden_target = was.target != Some(target)
                    && self
                        .before
                        .get(&target)
                        .is_some_and(|glimpse| !glimpse.seen_by(entity.owner));
                if newly_hidden_target {
                    self.reveal_acquisitions += 1;
                }
            }
            if let (Some(goal), Some(still)) = (was.move_goal, move_goal(entity)) {
                let rerouted = goal == still
                    && was.route_len == 0
                    && !entity.current_funnel_waypoints.is_empty()
                    && was.position.distance(goal) > SimScalar::from_num(MID_ROUTE_DISTANCE);
                if rerouted {
                    self.mid_route_repaths += 1;
                }
            }
        }
        Ok(())
    }
}

/// What a replay left: the checksum at each checkpoint, the final world, and the entities that
/// stood before the first tick.
struct Replayed {
    checksums: Vec<u64>,
    world: SimWorld,
    initial: Vec<EntityId>,
}

/// Runs the script, returning the checksum recorded at each checkpoint.
fn replay_checksums(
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
fn rules_for(pipeline: MovementPipeline) -> Result<MovementRules, Box<dyn Error>> {
    let shipped = sim_fixtures::shipped_catalogs().units.movement_rules();
    let contact = sim_core::catalog::ContactRules {
        pipeline,
        ..shipped.contact()
    };
    Ok(shipped.with_contact(contact)?)
}

/// The script's world before its first tick, with the catalog's movement rules replaced by
/// `rules` when given, and the unit identities of each named squad.
fn build(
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
fn commands_at(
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
fn replay_with(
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
        world.step(&TickBundle {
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
        }
    }
    Ok(Replayed {
        checksums,
        world,
        initial,
    })
}

fn render_checksum_list(checksums: &[u64]) -> String {
    let lines: Vec<String> = checksums
        .iter()
        .map(|checksum| format!("        {checksum:#018x},"))
        .collect();
    format!("    checksums: [\n{}\n    ],", lines.join("\n"))
}

/// Replays `source` and asserts every invariant shared by all fixtures: the schema, each
/// checkpoint's checksum, the checkpoint count, and a real fight. `name` labels the failure
/// messages. Returns the final world for fixture-specific checks.
fn assert_reproduces(
    name: &str,
    source: &str,
    observer: &mut dyn ReplayObserver,
) -> Result<SimWorld, Box<dyn Error>> {
    let replay: GoldenReplay = ron::from_str(source)?;
    assert_eq!(
        replay.checksum_schema, CHECKSUM_SCHEMA_VERSION,
        "{name}: checksum schema changed: re-record the fixture in the commit that explains why"
    );

    let Replayed {
        checksums: actual,
        world,
        initial,
    } = replay_checksums(&replay, observer)?;
    let first_difference = actual
        .iter()
        .zip(&replay.checksums)
        .position(|(left, right)| left != right)
        .or_else(|| {
            (actual.len() != replay.checksums.len())
                .then(|| actual.len().min(replay.checksums.len()))
        });
    let interval = u64::from(replay.checkpoint_interval);
    let last_tick_of_first_difference = first_difference
        .map(|index| u64::try_from(index + 1).map(|checkpoint| checkpoint * interval))
        .transpose()?;
    assert!(
        actual == replay.checksums,
        "{name} diverged at checkpoint {first_difference:?} (ticks up to \
         {last_tick_of_first_difference:?}, interval {interval}).\n\
         A deliberate simulation change must explain itself in the commit that replaces \
         the list below. An unexplained change, or one on a single target, is a determinism \
         defect.\n{}",
        render_checksum_list(&actual),
    );

    let expected_checkpoints = replay.total_ticks / replay.checkpoint_interval;
    assert_eq!(actual.len(), usize::try_from(expected_checkpoints)?);

    // A replay in which nothing dies would stay green while proving little about combat.
    assert!(
        initial.iter().any(|id| !world.entities.contains_key(id)),
        "{name} must contain real combat: every entity present before the first tick survived"
    );
    Ok(world)
}

#[test]
fn golden_replay_reproduces_every_checkpoint() -> Result<(), Box<dyn Error>> {
    assert_reproduces("golden_replay", FIXTURE, &mut ChecksumsOnly)?;
    Ok(())
}

#[test]
fn golden_replay_coven_reproduces_every_checkpoint() -> Result<(), Box<dyn Error>> {
    assert_reproduces("golden_replay_coven", COVEN_FIXTURE, &mut ChecksumsOnly)?;
    Ok(())
}

/// Plan `2026-12-20-cleanroom-movement` WP-C5 (§4.2, §10): the clean-room pipeline reproduces
/// every checkpoint of its own replay on every target the determinism jobs run, with no
/// diagnostic (every order of the script is one WP-C5 builds).
#[test]
fn golden_replay_cleanroom_reproduces_every_checkpoint() -> Result<(), Box<dyn Error>> {
    let world = assert_reproduces(
        "golden_replay_cleanroom",
        CLEANROOM_FIXTURE,
        &mut ChecksumsOnly,
    )?;
    assert!(
        world
            .catalog
            .movement_rules()
            .contact()
            .pipeline
            .runs_cleanroom(),
        "golden_replay_cleanroom must play under the clean-room pipeline"
    );
    Ok(())
}

/// Plan `2026-12-15-swarm-playable` WP7: the Swarm start reproduces every checkpoint, and its
/// tumor burrowed and opened its footprint, so schema 93's open footprint is in the record.
#[test]
fn golden_replay_swarm_reproduces_every_checkpoint() -> Result<(), Box<dyn Error>> {
    let world = assert_reproduces("golden_replay_swarm", SWARM_FIXTURE, &mut ChecksumsOnly)?;
    assert!(
        world
            .map
            .structures()
            .values()
            .any(|placed| placed.ground_open),
        "golden_replay_swarm must hold a tumor whose footprint opened"
    );
    Ok(())
}

#[test]
fn golden_replay_orders_reproduces_every_checkpoint() -> Result<(), Box<dyn Error>> {
    let mut evidence = PhaseOrderEvidence::default();
    assert_reproduces("golden_replay_orders", ORDERS_FIXTURE, &mut evidence)?;
    assert!(
        evidence.reveal_acquisitions > 0,
        "golden_replay_orders must contain a same-tick reveal and acquisition: no unit acquired \
         a target its owner could not see before that tick"
    );
    assert!(
        evidence.mid_route_repaths > 0,
        "golden_replay_orders must contain a mid-route repath: no unit walking a Move order \
         had its dropped route searched again away from its goal"
    );
    Ok(())
}

/// Turns on the shadow search (plan `2026-12-17-b154-visit-cap-cost` §3.5, Q0244 (c)) with the
/// visit cap lifted, after checking that a fresh world has none.
struct LiftedCapShadow;

impl ReplayObserver for LiftedCapShadow {
    fn prepare(&mut self, world: &mut SimWorld) -> Result<(), Box<dyn Error>> {
        assert_eq!(
            world.pathfinder.search_shadow(),
            None,
            "a world must start with the shadow search off"
        );
        world
            .pathfinder
            .set_search_shadow(Some(sim_map::SearchShadow::new(u8::MAX)?));
        Ok(())
    }

    fn before_step(&mut self, _world: &SimWorld) -> Result<(), Box<dyn Error>> {
        Ok(())
    }

    fn after_step(&mut self, _world: &SimWorld) -> Result<(), Box<dyn Error>> {
        Ok(())
    }
}

/// The shadow search is a measurement instrument only (Q0244 (c)): with its candidate, TA*
/// with the visit cap lifted, run beside every pass, every fixture still reproduces every
/// recorded checkpoint, and the shadow did run.
#[test]
fn golden_replays_reproduce_every_checkpoint_under_the_search_shadow() -> Result<(), Box<dyn Error>>
{
    for (name, source) in [
        ("golden_replay", FIXTURE),
        ("golden_replay_orders", ORDERS_FIXTURE),
        ("golden_replay_coven", COVEN_FIXTURE),
        ("golden_replay_swarm", SWARM_FIXTURE),
    ] {
        let world = assert_reproduces(name, source, &mut LiftedCapShadow)?;
        let report = world
            .pathfinder
            .search_shadow_report()
            .ok_or_else(|| format!("{name}: the shadow search was cleared"))?;
        assert!(
            report.passes > 0,
            "{name}: no TA* pass ran under the shadow"
        );
    }
    Ok(())
}

#[test]
fn golden_replay_is_stable_within_one_process() -> Result<(), Box<dyn Error>> {
    for source in [FIXTURE, ORDERS_FIXTURE, COVEN_FIXTURE, SWARM_FIXTURE] {
        let mut replay: GoldenReplay = ron::from_str(source)?;
        replay.total_ticks = replay.checkpoint_interval * 4;
        let first = replay_checksums(&replay, &mut ChecksumsOnly)?.checksums;
        let second = replay_checksums(&replay, &mut ChecksumsOnly)?.checksums;
        assert_eq!(first, second, "replaying the same script must not diverge");
    }
    Ok(())
}

/// Records the world checksum after every tick.
struct EveryTick(Vec<u64>);

impl ReplayObserver for EveryTick {
    fn before_step(&mut self, _world: &SimWorld) -> Result<(), Box<dyn Error>> {
        Ok(())
    }

    fn after_step(&mut self, world: &SimWorld) -> Result<(), Box<dyn Error>> {
        self.0.push(world.last_checksum());
        Ok(())
    }
}

/// Group routing G-3 (plan `2026-11-10-group-routing`): at tolerance 0 the orders fixture's
/// squad commands give the same checksum on every tick as the same commands split into
/// single-unit commands, which is per-unit routing.
#[test]
fn golden_orders_at_tolerance_zero_equal_single_unit_commands() -> Result<(), Box<dyn Error>> {
    let replay: GoldenReplay = ron::from_str(ORDERS_FIXTURE)?;
    let mut sums = Vec::new();
    for split in [false, true] {
        let mut every = EveryTick(Vec::new());
        replay_with(&replay, &mut every, Some(MovementRules::PER_UNIT), split)?;
        sums.push(every.0);
    }
    assert_eq!(sums[0], sums[1]);
    assert_eq!(sums[0].len(), usize::try_from(replay.total_ticks)?);
    Ok(())
}

/// P-8 of plan `2026-12-16-per-faction-creep` (§6): whose creep each cell is, hashed in this
/// test and never in the checksum, is the same on every determinism target. P-4's world: two
/// creep-spreading town halls of different factions (chosen by their data) whose creep
/// overlaps; the older dies at tick 5, so its overlap passes to the younger and its lone cells
/// recede in its faction (its source stops by tick 8). Each checkpoint's digest of the faction bitsets (`xxh64` over each
/// faction's ID and words, little-endian) equals the recorded one.
#[test]
fn creep_attribution_is_identical_on_every_target() -> Result<(), Box<dyn Error>> {
    const CHECKPOINTS: [(u32, u64); 4] = [
        (1, 0x4bc4_4d15_a7bd_2df5),
        (8, 0x2b64_ab39_d6b5_40de),
        (60, 0x8eb3_4f85_925c_f3cb),
        (240, 0xa279_ac1f_d335_f840),
    ];
    let side = 64_u32;
    let cells =
        vec![sim_map::MapCell::default_ground(sim_map::CliffLevel(0)); (side * side) as usize];
    let map = sim_map::GameMap::from_cells(side, side, cells, Vec::new(), Vec::new())?;
    let mut world = sim_fixtures::try_world(map, 29)?;
    let mut halls: BTreeMap<sim_types::FactionId, sim_types::UnitTypeId> = BTreeMap::new();
    for arch in world.catalog.archetypes() {
        if arch.capabilities.creep_source.is_some()
            && matches!(arch.shape, sim_types::ShapeKind::BuildingDome { .. })
            && arch
                .placement_excludes
                .has(sim_types::PlacementFlag::NearResources)
        {
            halls.entry(arch.faction).or_insert(arch.unit_type_id);
        }
    }
    let mut rows = halls.values().copied();
    let (Some(older_row), Some(younger_row)) = (rows.next(), rows.next()) else {
        return Err("two factions with a creep-spreading town hall".into());
    };
    let older = world.spawn_structure(older_row, PlayerId(0), 20, 24)?;
    world.spawn_structure(younger_row, PlayerId(1), 32, 24)?;
    let mut digests = Vec::new();
    for tick in 0..240_u32 {
        if tick == 5 {
            if let Some(hall) = world.entities.get_mut(&older) {
                hall.hp = SimScalar::ZERO;
            }
        }
        world.step(&TickBundle {
            tick: Tick(tick),
            commands: Vec::new(),
            state_checksum: None,
        });
        if CHECKPOINTS.iter().any(|(at, _)| *at == tick + 1) {
            let mut bytes = Vec::new();
            for (faction, words) in world.creep().attribution().factions() {
                bytes.push(faction.0);
                for word in words {
                    bytes.extend(word.to_le_bytes());
                }
            }
            digests.push((tick + 1, xxhash_rust::xxh64::xxh64(&bytes, 0)));
        }
    }
    assert_eq!(
        digests, CHECKPOINTS,
        "the attribution digests at P-4's checkpoints"
    );
    Ok(())
}

/// A fixture script played one tick at a time, for the first-difference trace.
struct ScriptPlay<'a> {
    replay: &'a GoldenReplay,
    world: SimWorld,
    squads: SquadRoster,
    tick: u32,
}

impl<'a> ScriptPlay<'a> {
    /// The script of `replay` under `pipeline`, before its first tick.
    fn new(replay: &'a GoldenReplay, pipeline: MovementPipeline) -> Result<Self, Box<dyn Error>> {
        let (world, squads) = build(replay, Some(rules_for(pipeline)?))?;
        Ok(Self {
            replay,
            world,
            squads,
            tick: 0,
        })
    }
}

impl Lockstep for ScriptPlay<'_> {
    fn world(&self) -> &SimWorld {
        &self.world
    }

    fn advance(&mut self) -> Result<bool, String> {
        if self.tick >= self.replay.total_ticks {
            return Ok(false);
        }
        let commands = commands_at(self.replay, &self.squads, &self.world, self.tick, false)
            .map_err(|error| error.to_string())?;
        self.world.step(&TickBundle {
            tick: Tick(self.tick),
            commands,
            state_checksum: None,
        });
        let diagnostics = self.world.drain_diagnostics().collect::<Vec<_>>();
        if !diagnostics.is_empty() {
            return Err(format!("tick {}: diagnostics {diagnostics:?}", self.tick));
        }
        self.tick += 1;
        Ok(true)
    }
}

/// Plan `2026-12-20-cleanroom-movement` Amendment 24 (b) B-6: the first-difference trace of every
/// fixture between the retiring pipeline (`Horizon`, left) and the new default (`Cleanroom`,
/// right), both selected explicitly so the trace reads the same before and after the switch.
/// Each trace is printed (run with `--nocapture`; WP-C8d copies it into the evidence with the
/// deciding layer) before it is checked: the play under the fixture's own pipeline (its
/// `pipeline` override, else the shipped one) reproduces the recorded checkpoints, so the traced
/// plays are the golden plays; and the fixtures differ between the pipelines, each from a named
/// tick. Not run on `wasm32`: it measures two pipelines, not the cross-target claim.
#[cfg(not(target_family = "wasm"))]
#[test]
fn golden_fixtures_first_difference_horizon_against_cleanroom() -> Result<(), Box<dyn Error>> {
    let shipped = sim_fixtures::shipped_catalogs()
        .units
        .movement_rules()
        .contact()
        .pipeline;
    for (name, source) in [
        ("golden_replay", FIXTURE),
        ("golden_replay_orders", ORDERS_FIXTURE),
        ("golden_replay_coven", COVEN_FIXTURE),
        ("golden_replay_swarm", SWARM_FIXTURE),
        ("golden_replay_cleanroom", CLEANROOM_FIXTURE),
    ] {
        let replay: GoldenReplay = ron::from_str(source)?;
        let mut horizon = ScriptPlay::new(&replay, MovementPipeline::Horizon)?;
        let mut cleanroom = ScriptPlay::new(&replay, MovementPipeline::Cleanroom)?;
        let trace = first_difference(&mut horizon, &mut cleanroom, replay.total_ticks)?;
        eprintln!(
            "=== first difference: {name} ===\n{}=== end {name} ===",
            trace.markdown(name, "Horizon", "Cleanroom")
        );
        let own = match replay.pipeline.as_deref() {
            Some("cleanroom") => MovementPipeline::Cleanroom,
            _ => shipped,
        };
        let interval = usize::try_from(replay.checkpoint_interval)?;
        let checkpoints: Vec<Option<u64>> = trace
            .checksums
            .iter()
            .skip(interval - 1)
            .step_by(interval)
            .map(|&(left, right)| {
                if own == MovementPipeline::Cleanroom {
                    right
                } else {
                    left
                }
            })
            .collect();
        let recorded: Vec<Option<u64>> = replay.checksums.iter().copied().map(Some).collect();
        assert_eq!(
            checkpoints, recorded,
            "{name}: the {own:?} play of the trace is the golden play"
        );
        assert_eq!(trace.checksums.len(), usize::try_from(replay.total_ticks)?);
        assert!(
            trace.first_tick.is_some(),
            "{name}: Horizon and Cleanroom play the fixture identically"
        );
    }
    Ok(())
}
