//! The `orders` set: every order the clean-room pipeline answers since WP-C7b, played on the
//! shipped catalog under `Cleanroom` and `Horizon` (plan `2026-12-20-cleanroom-movement`
//! Amendment 19 (e)).
//!
//! # Responsibility
//! Builds and plays the ten scenes of A19 (e) — `o_harvest`, `o_build`, `o_transport`,
//! `o_cast`, `o_switch`, `o_stun`, `o_windup`, `o_larva`, `o_fog`, `o_embedded` — on a flat
//! shipped-catalog world under one pipeline, and returns each scene's measures ([`OrdersResult`]):
//! resources delivered, the ticks structures are begun, passengers loaded and unloaded, the tick
//! each cast or switch happens, displacement while locked or winding up, creep kept by larva,
//! where a fog-lost order ends, and how an embedded unit's order ends. [`judge`] compares a
//! scene's two results by the criteria O-2 to O-6 and [`report`] prints both and the verdicts.
//!
//! # How it fits
//! The movement harness binary runs it with `--cleanroom orders`; the integration test
//! `crates/sim_core/tests/cleanroom_order_scenes_tests.rs` asserts the verdicts. Units are picked
//! **by capability** (a harvester, a builder that is released by its foundation, a transport, a
//! caster of each targeted kind, a mode switcher, a wind-up weapon, a creep-bound larva body),
//! never by slug (charter §3.3).
//!
//! # Invariants
//! - A scene's result is a function of (scene, pipeline): the world seed is fixed.
//! - Behaviour is driven through `PlayerCommand`s; setup alone places entities, sets resources,
//!   and (in `o_stun`) puts the walker under an action lock as a status would.

use crate::harness::HarnessError;
use sim_core::catalog::{ContactRules, MovementPipeline};
use sim_core::economy::TaskEventKind;
use sim_core::movement::cleanroom::CleanroomError;
use sim_core::movement::{MovementInvariant, RouteOutcomeKind};
use sim_core::{SimWorld, SimulationDiagnostic, UnitArchetype};
use sim_map::{CellFlags, CliffLevel, GameMap, MapCell, ResourceKind, ResourceNode};
use sim_types::{
    AbilityEffectSpec, AbilityTargetKind, AllowedMovement, AttackOrigin, EntityId, FollowKind,
    ModeDirection, MoverType, PeonRule, PlayerCommand, PlayerId, PlayerSlot, ShapeKind, SimScalar,
    SimVec2, Tick, TickBundle, UnitOrder, UnitTypeId, VisibilityState,
};
use std::fmt::Write as _;

/// The scenes of A19 (e), in report order.
pub const SCENES: [&str; 10] = [
    "o_harvest",
    "o_build",
    "o_transport",
    "o_cast",
    "o_switch",
    "o_stun",
    "o_windup",
    "o_larva",
    "o_fog",
    "o_embedded",
];

/// The world seed of every orders scene.
pub const ORDERS_SEED: u64 = 19_700_301;

const ME: PlayerId = PlayerId(0);
const FOE: PlayerId = PlayerId(1);

/// One scene's measures under one pipeline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrdersResult {
    /// The scene.
    pub scene: &'static str,
    /// `cleanroom` or `horizon`.
    pub pipeline: &'static str,
    /// Named measures in a fixed order; a tick is `-` when the event never happened.
    pub measures: Vec<(String, String)>,
    /// Clean-room `Unsupported` diagnostics seen (O-1).
    pub unsupported: u32,
    /// Every other movement diagnostic seen.
    pub diagnostics: u32,
}

impl OrdersResult {
    /// The measure named `key`, if recorded.
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&str> {
        self.measures
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }

    /// The measure named `key` as a number, if recorded and numeric.
    #[must_use]
    pub fn number(&self, key: &str) -> Option<i64> {
        self.get(key).and_then(|v| v.parse().ok())
    }

    /// The scene's line: its measures and diagnostic counts.
    #[must_use]
    pub fn line(&self) -> String {
        let mut text = format!("{:<12} {:<9}", self.scene, self.pipeline);
        for (k, v) in &self.measures {
            let _ = write!(text, " {k}={v}");
        }
        let _ = write!(
            text,
            " unsupported={} diagnostics={}",
            self.unsupported, self.diagnostics
        );
        text
    }
}

/// A scene world under play: its world, the tick, the diagnostics counted so far.
struct Play {
    world: SimWorld,
    unsupported: u32,
    diagnostics: u32,
    measures: Vec<(String, String)>,
}

impl Play {
    fn new(
        side: u32,
        nodes: Vec<ResourceNode>,
        pipeline: MovementPipeline,
    ) -> Result<Self, HarnessError> {
        let cells = vec![MapCell::default_ground(CliffLevel(0)); (side * side) as usize];
        Self::with_cells(side, cells, nodes, pipeline)
    }

    fn with_cells(
        side: u32,
        cells: Vec<MapCell>,
        nodes: Vec<ResourceNode>,
        pipeline: MovementPipeline,
    ) -> Result<Self, HarnessError> {
        let map = GameMap::from_cells(side, side, cells, nodes, Vec::new()).map_err(fail)?;
        let mut world = crate::world(map, ORDERS_SEED);
        let rules = world.catalog.movement_rules();
        let rules = rules
            .with_contact(ContactRules {
                pipeline,
                ..rules.contact()
            })
            .map_err(fail)?;
        world.catalog.set_movement_rules(rules);
        for slot in [PlayerSlot::ALL[0], PlayerSlot::ALL[1]] {
            world.player_resources[slot].minerals = 0;
            world.player_resources[slot].gas = 0;
        }
        Ok(Self {
            world,
            unsupported: 0,
            diagnostics: 0,
            measures: Vec::new(),
        })
    }

    fn tick(&self) -> u32 {
        self.world.current_tick
    }

    fn step(&mut self, commands: Vec<PlayerCommand>) {
        let tick = self.world.current_tick;
        self.world.step(&TickBundle {
            tick: Tick(tick),
            commands,
            state_checksum: None,
        });
        for d in self.world.diagnostics() {
            match d {
                SimulationDiagnostic::MovementInvariant {
                    source: MovementInvariant::Cleanroom(CleanroomError::Unsupported { .. }),
                    ..
                } => self.unsupported += 1,
                SimulationDiagnostic::MovementInvariant { .. } => self.diagnostics += 1,
                _ => {}
            }
        }
    }

    fn idle(&mut self, ticks: u32) {
        for _ in 0..ticks {
            self.step(Vec::new());
        }
    }

    fn order(&mut self, player: PlayerId, ids: &[EntityId], order: UnitOrder, queue: bool) {
        self.step(vec![PlayerCommand {
            player_id: player,
            entities: ids.to_vec(),
            order,
            queue,
        }]);
    }

    fn measure(&mut self, key: &str, value: impl std::fmt::Display) {
        self.measures.push((key.to_owned(), value.to_string()));
    }

    fn position(&self, id: EntityId) -> Option<SimVec2> {
        self.world.entities.get(&id).map(|e| e.position)
    }

    fn finish(self, scene: &'static str, pipeline: MovementPipeline) -> OrdersResult {
        OrdersResult {
            scene,
            pipeline: if pipeline.runs_cleanroom() {
                "cleanroom"
            } else {
                "horizon"
            },
            measures: self.measures,
            unsupported: self.unsupported,
            diagnostics: self.diagnostics,
        }
    }
}

/// `value` in thousandths of a world unit, rounded toward zero.
fn milli(value: SimScalar) -> i64 {
    i64::try_from((i128::from(value.raw()) * 1000) >> 32).unwrap_or(i64::MAX)
}

/// `value` in whole world units, rounded down.
fn whole(value: SimScalar) -> i32 {
    i32::try_from(value.raw() >> 32).unwrap_or(i32::MAX)
}

fn fail(error: impl std::fmt::Display) -> HarnessError {
    HarnessError::Io(format!("orders scene: {error}"))
}

fn at(x: i32, y: i32) -> SimVec2 {
    SimVec2::new(
        SimScalar::from_num(x) + SimScalar::HALF,
        SimScalar::from_num(y) + SimScalar::HALF,
    )
}

fn node(kind: ResourceKind, cell: (u32, u32), remaining: u32) -> ResourceNode {
    ResourceNode {
        pos: SimVec2::new(
            SimScalar::from_num(cell.0) + SimScalar::HALF,
            SimScalar::from_num(cell.1) + SimScalar::HALF,
        ),
        kind,
        remaining,
        cell,
        placed: None,
    }
}

/// A tick as a measure: `-` when it never came.
fn tick_text(tick: Option<u32>) -> String {
    tick.map_or_else(|| "-".to_owned(), |t| t.to_string())
}

/// The first archetype matching `pick`, lowest id first.
fn pick(
    world: &SimWorld,
    what: &str,
    pick: impl Fn(&UnitArchetype) -> bool,
) -> Result<UnitTypeId, HarnessError> {
    world
        .catalog
        .archetypes()
        .filter(|a| pick(a))
        .map(|a| a.unit_type_id)
        .min()
        .ok_or_else(|| fail(format!("the shipped catalog has no {what}")))
}

fn mobile_ground(a: &UnitArchetype) -> bool {
    a.default_locomotion.mover_type == MoverType::Ground
        && a.default_locomotion.max_speed > SimScalar::ZERO
}

fn footprint(a: &UnitArchetype) -> Option<(u32, u32)> {
    match a.shape {
        ShapeKind::BuildingDome {
            footprint_w,
            footprint_h,
            ..
        } => Some((u32::from(footprint_w), u32::from(footprint_h))),
        ShapeKind::UnitSphere => None,
    }
}

/// Plays `scene` under `pipeline`.
///
/// # Errors
/// [`HarnessError`] when the catalog lacks a capability the scene needs or setup is refused.
pub fn run_scene(scene: &str, pipeline: MovementPipeline) -> Result<OrdersResult, HarnessError> {
    let (name, play) = match scene {
        "o_harvest" => ("o_harvest", harvest(pipeline)?),
        "o_build" => ("o_build", build(pipeline)?),
        "o_transport" => ("o_transport", transport(pipeline)?),
        "o_cast" => ("o_cast", cast(pipeline)?),
        "o_switch" => ("o_switch", switch(pipeline)?),
        "o_stun" => ("o_stun", stun(pipeline)?),
        "o_windup" => ("o_windup", windup(pipeline)?),
        "o_larva" => ("o_larva", larva(pipeline)?),
        "o_fog" => ("o_fog", fog(pipeline)?),
        "o_embedded" => ("o_embedded", embedded(pipeline)?),
        _ => return Err(HarnessError::Usage(format!("unknown orders scene {scene}"))),
    };
    Ok(play.finish(name, pipeline))
}

/// `o_harvest`: one depot, 12 harvesters, 8 mineral nodes and one gas with its extractor,
/// 3,000 ticks. Measures minerals and gas delivered and `Unreachable` task events.
fn harvest(pipeline: MovementPipeline) -> Result<Play, HarnessError> {
    let minerals: Vec<(u32, u32)> = vec![
        (14, 17),
        (14, 19),
        (14, 21),
        (14, 23),
        (14, 25),
        (15, 27),
        (15, 15),
        (16, 29),
    ];
    let mut nodes: Vec<ResourceNode> = minerals
        .iter()
        .map(|&c| node(ResourceKind::Mineral, c, 5_000))
        .collect();
    nodes.push(node(ResourceKind::Gas, (31, 23), 5_000));
    let mut play = Play::new(48, nodes, pipeline)?;
    let world = &play.world;
    let worker = pick(world, "harvester", |a| {
        a.harvester.is_some() && mobile_ground(a)
    })?;
    let faction = world.catalog.get(worker).map_err(fail)?.faction;
    let depot = pick(world, "depot", |a| {
        a.is_resource_dropoff && a.requires_structures.is_empty() && a.faction == faction
    })?;
    let extractor = pick(world, "extractor", |a| {
        a.capabilities.is_gas_extractor && a.faction == faction
    })?;
    play.world
        .spawn_structure(depot, ME, 20, 20)
        .map_err(fail)?;
    play.world
        .spawn_structure(extractor, ME, 30, 22)
        .map_err(fail)?;
    let mut workers = Vec::new();
    for i in 0..12 {
        let row: i32 = i;
        let id = play
            .world
            .spawn_unit(worker, ME, at(18 + row % 3, 14 + row / 3 * 2))
            .map_err(fail)?;
        workers.push(id);
    }
    for (i, &id) in workers.iter().enumerate() {
        let target = if i < 9 { i % 8 } else { 8 };
        let target = sim_types::ResourceNodeId(u32::try_from(target).map_err(fail)?);
        play.order(ME, &[id], UnitOrder::Harvest { target }, false);
    }
    let mut unreachable = 0_u32;
    for _ in 0..3_000 {
        play.step(Vec::new());
        unreachable += u32::try_from(
            play.world
                .task_events()
                .iter()
                .filter(|e| e.kind == TaskEventKind::Unreachable)
                .count(),
        )
        .map_err(fail)?;
    }
    let resources = play.world.player_resources[PlayerSlot::ALL[0]];
    play.measure("minerals", resources.minerals);
    play.measure("gas", resources.gas);
    play.measure("unreachable", unreachable);
    Ok(play)
}

/// `o_build`: one builder its foundation releases lays four structures in turn. Measures the
/// tick each foundation is begun.
fn build(pipeline: MovementPipeline) -> Result<Play, HarnessError> {
    let mut play = Play::new(48, Vec::new(), pipeline)?;
    let world = &play.world;
    let builder = pick(world, "released builder", |a| {
        mobile_ground(a)
            && a.capabilities
                .builder
                .is_some_and(|b| b.peon == PeonRule::Released)
    })?;
    let faction = world.catalog.get(builder).map_err(fail)?.faction;
    let structure = world
        .catalog
        .archetypes()
        .filter(|a| {
            a.faction == faction
                && a.requires_structures.is_empty()
                && !a.is_resource_dropoff
                && !a.capabilities.is_gas_extractor
        })
        .filter_map(|a| footprint(a).map(|f| (f.0 * f.1, a.unit_type_id)))
        .min()
        .map(|(_, id)| id)
        .ok_or_else(|| fail("no plain structure of the builder's faction"))?;
    play.world.player_resources[PlayerSlot::ALL[0]].minerals = 10_000;
    play.world.player_resources[PlayerSlot::ALL[0]].gas = 10_000;
    let depot = pick(&play.world, "depot", |a| {
        a.is_resource_dropoff && a.requires_structures.is_empty() && a.faction == faction
    })?;
    play.world.spawn_structure(depot, ME, 2, 2).map_err(fail)?;
    let id = play
        .world
        .spawn_unit(builder, ME, at(12, 12))
        .map_err(fail)?;
    let sites = [(20_u32, 10_u32), (30, 30), (10, 34), (36, 14)];
    for (i, &(x, y)) in sites.iter().enumerate() {
        let order = UnitOrder::Build {
            structure_type: structure,
            cell_x: x,
            cell_y: y,
        };
        play.order(ME, &[id], order, i > 0);
    }
    let mut begun: Vec<Option<u32>> = vec![None; sites.len()];
    for _ in 0..2_000 {
        play.step(Vec::new());
        let laid = play
            .world
            .entities
            .values()
            .filter(|e| e.unit_type_id == structure)
            .count();
        for slot in begun.iter_mut().take(laid) {
            slot.get_or_insert(play.tick());
        }
    }
    for (i, tick) in begun.iter().enumerate() {
        play.measure(&format!("begun{i}"), tick_text(*tick));
    }
    Ok(play)
}

/// `o_transport`: eight passengers load into a transport, which travels 30 units and unloads at
/// a point; then the eight load again and the standing carrier unloads all. Measures loaded and
/// unloaded counts and the tick each unload ends.
fn transport(pipeline: MovementPipeline) -> Result<Play, HarnessError> {
    let mut play = Play::new(64, Vec::new(), pipeline)?;
    let world = &play.world;
    let carrier = pick(world, "transport", |a| {
        a.capabilities
            .transport
            .as_ref()
            .is_some_and(|t| t.max_cargo_count >= 8 && t.cargo_space >= 8)
            && a.default_locomotion.max_speed > SimScalar::ZERO
    })?;
    let room = world
        .catalog
        .get(carrier)
        .map_err(fail)?
        .capabilities
        .transport
        .as_ref()
        .map_or(0, |t| t.max_cargo_size.min(t.cargo_space / 8));
    let passenger = pick(world, "passenger", |a| {
        mobile_ground(a) && a.cargo_size >= 1 && a.cargo_size <= room
    })?;
    let ship = play
        .world
        .spawn_unit(carrier, ME, at(12, 32))
        .map_err(fail)?;
    let mut riders = Vec::new();
    for i in 0..8 {
        let row: i32 = i;
        riders.push(
            play.world
                .spawn_unit(passenger, ME, at(6 + row % 2 * 2, 26 + row / 2 * 3))
                .map_err(fail)?,
        );
    }
    play.order(ME, &riders, UnitOrder::Load { carrier: ship }, false);
    let loaded = wait_until(&mut play, 600, |w| count_loaded(w, &riders) == 8);
    play.measure("loaded1", tick_text(loaded));
    play.order(
        ME,
        &[ship],
        UnitOrder::UnloadAt { target: at(42, 32) },
        false,
    );
    let start = play.tick();
    let unloaded = wait_until(&mut play, 1_200, |w| count_loaded(w, &riders) == 0);
    play.measure("unload1", tick_text(unloaded.map(|t| t - start)));
    play.order(ME, &riders, UnitOrder::Load { carrier: ship }, false);
    let loaded = wait_until(&mut play, 600, |w| count_loaded(w, &riders) == 8);
    play.measure("loaded2", tick_text(loaded));
    play.order(ME, &[ship], UnitOrder::UnloadAll, false);
    let start = play.tick();
    let unloaded = wait_until(&mut play, 600, |w| count_loaded(w, &riders) == 0);
    play.measure("unload2", tick_text(unloaded.map(|t| t - start)));
    play.measure("aboard", count_loaded(&play.world, &riders));
    Ok(play)
}

fn count_loaded(world: &SimWorld, ids: &[EntityId]) -> usize {
    ids.iter()
        .filter(|id| {
            world
                .entities
                .get(id)
                .is_some_and(sim_core::Entity::is_loaded_in_transport)
        })
        .count()
}

/// Steps until `done` holds or `limit` ticks pass; the tick it held at.
fn wait_until(play: &mut Play, limit: u32, done: impl Fn(&SimWorld) -> bool) -> Option<u32> {
    for _ in 0..limit {
        if done(&play.world) {
            return Some(play.tick());
        }
        play.step(Vec::new());
    }
    done(&play.world).then(|| play.tick())
}

/// The targeted casts of mobile ground casters: (caster type, ability index, target kind,
/// cast range), one per (caster, kind), lowest caster id first, at most four.
fn casters(world: &SimWorld) -> Vec<(UnitTypeId, u8, AbilityTargetKind, SimScalar)> {
    let mut out = Vec::new();
    for a in world.catalog.archetypes().filter(|a| mobile_ground(a)) {
        for (i, ability) in a.abilities.iter().enumerate() {
            let kind = ability.target_kind;
            let targeted = matches!(
                kind,
                AbilityTargetKind::TargetPosition | AbilityTargetKind::TargetEntity
            ) && matches!(ability.effect, AbilityEffectSpec::Effect(_));
            let fresh = !out
                .iter()
                .any(|&(t, _, k, _)| t == a.unit_type_id && k == kind);
            if let (true, true, Ok(index)) = (targeted, fresh, u8::try_from(i)) {
                out.push((a.unit_type_id, index, kind, ability.cast_range));
            }
        }
    }
    out.sort_by_key(|&(t, i, _, _)| (t, i));
    out.truncate(4);
    out
}

/// `o_cast`: each caster kind casts at a target 10 units beyond its range. Measures, per cast,
/// the tick its order left the queue and whether energy was spent.
fn cast(pipeline: MovementPipeline) -> Result<Play, HarnessError> {
    let mut play = Play::new(64, Vec::new(), pipeline)?;
    let list = casters(&play.world);
    if list.is_empty() {
        return Err(fail("no targeted caster in the catalog"));
    }
    let target_type = pick(&play.world, "cast target", mobile_ground)?;
    for (n, &(caster, index, kind, range)) in list.iter().enumerate() {
        let row = 8 + 12 * i32::try_from(n).map_err(fail)?;
        let id = play
            .world
            .spawn_unit(caster, ME, at(8, row))
            .map_err(fail)?;
        if let Some(e) = play.world.entities.get_mut(&id) {
            e.energy = SimScalar::from_num(200);
        }
        let reach = whole(range) + 10;
        let (target_pos, target_entity) = match kind {
            AbilityTargetKind::TargetEntity => {
                let foe = play
                    .world
                    .spawn_unit(target_type, FOE, at(8 + reach, row))
                    .map_err(fail)?;
                (None, Some(foe))
            }
            _ => (Some(at(8 + reach, row)), None),
        };
        let before = play.world.entities.get(&id).map(|e| e.energy);
        play.order(
            ME,
            &[id],
            UnitOrder::CastAbility {
                ability_index: index,
                target_pos,
                target_entity,
            },
            false,
        );
        let cast_at = wait_until(&mut play, 400, |w| {
            w.entities.get(&id).is_none_or(|e| {
                !matches!(e.order_queue.front(), Some(UnitOrder::CastAbility { .. }))
            })
        });
        let spent = play.world.entities.get(&id).map(|e| e.energy) != before;
        play.measure(&format!("cast{n}"), tick_text(cast_at));
        play.measure(&format!("spent{n}"), spent);
    }
    Ok(play)
}

/// A mobile ground archetype with an immobile mode its own switch ability enters: its type,
/// the ability index and the mode name.
fn switcher(world: &SimWorld) -> Result<(UnitTypeId, u8, String), HarnessError> {
    for a in world.catalog.archetypes().filter(|a| mobile_ground(a)) {
        for (i, ability) in a.abilities.iter().enumerate() {
            let AbilityEffectSpec::SwitchMode { mode_name } = &ability.effect else {
                continue;
            };
            let immobile = a
                .modes
                .iter()
                .any(|m| &m.mode_name == mode_name && m.is_immobile);
            if let (true, Ok(index)) = (immobile, u8::try_from(i)) {
                return Ok((a.unit_type_id, index, mode_name.clone()));
            }
        }
    }
    Err(fail("no mobile unit with an immobile mode switch"))
}

/// `o_switch`: an attack on a far enemy with the switch in and out queued behind it; then a
/// switch out while not in the mode (refused, dropped). Measures the tick the mode is entered
/// and left and whether the refused switch left the queue.
fn switch(pipeline: MovementPipeline) -> Result<Play, HarnessError> {
    let mut play = Play::new(64, Vec::new(), pipeline)?;
    let (kind, index, mode) = switcher(&play.world)?;
    let foe_type = pick(&play.world, "foe", mobile_ground)?;
    let id = play.world.spawn_unit(kind, ME, at(10, 32)).map_err(fail)?;
    let foe = play
        .world
        .spawn_unit(foe_type, FOE, at(40, 32))
        .map_err(fail)?;
    play.order(
        ME,
        &[id],
        UnitOrder::AttackTarget {
            target: foe,
            origin: AttackOrigin::Explicit,
        },
        false,
    );
    for direction in [ModeDirection::Enter, ModeDirection::Leave] {
        let order = UnitOrder::SwitchMode {
            ability_index: index,
            direction,
            target: None,
        };
        play.order(ME, &[id], order, true);
    }
    let in_mode = |w: &SimWorld| {
        w.entities
            .get(&id)
            .is_some_and(|e| e.active_mode.as_deref() == Some(mode.as_str()))
    };
    let foe_gone = wait_until(&mut play, 1_500, |w| {
        !w.entities.get(&foe).is_some_and(sim_core::Entity::is_alive)
    });
    play.measure("foe_gone", tick_text(foe_gone));
    let entered = wait_until(&mut play, 400, in_mode);
    play.measure("entered", tick_text(entered));
    let left = wait_until(&mut play, 600, |w| !in_mode(w));
    play.measure("left", tick_text(left));
    play.idle(30);
    play.order(
        ME,
        &[id],
        UnitOrder::SwitchMode {
            ability_index: index,
            direction: ModeDirection::Leave,
            target: None,
        },
        false,
    );
    play.idle(5);
    let dropped = play
        .world
        .entities
        .get(&id)
        .is_some_and(|e| !matches!(e.order_queue.front(), Some(UnitOrder::SwitchMode { .. })));
    play.measure("refused_dropped", dropped);
    Ok(play)
}

/// `o_stun`: a walker is put under an action lock for 50 ticks mid-walk. Measures its
/// displacement while locked (in 1/1000 world units) and whether its move order was kept.
fn stun(pipeline: MovementPipeline) -> Result<Play, HarnessError> {
    let mut play = Play::new(48, Vec::new(), pipeline)?;
    let kind = pick(&play.world, "walker", mobile_ground)?;
    let id = play.world.spawn_unit(kind, ME, at(6, 24)).map_err(fail)?;
    play.order(ME, &[id], UnitOrder::Move { target: at(42, 24) }, false);
    play.idle(25);
    if let Some(e) = play.world.entities.get_mut(&id) {
        e.cast_lock_ticks = 50;
    }
    let start = play.position(id).unwrap_or(SimVec2::ZERO);
    let mut moved = SimScalar::ZERO;
    for _ in 0..40 {
        play.step(Vec::new());
        let now = play.position(id).unwrap_or(start);
        moved = moved.max((now - start).length());
    }
    let kept = play
        .world
        .entities
        .get(&id)
        .is_some_and(|e| matches!(e.order_queue.front(), Some(UnitOrder::Move { .. })));
    play.measure("locked_moved_milli", milli(moved));
    play.measure("order_kept", kept);
    let arrived = wait_until(&mut play, 800, |w| {
        w.entities
            .get(&id)
            .is_some_and(|e| e.order_queue.is_empty())
    });
    play.measure("arrived", tick_text(arrived));
    Ok(play)
}

/// `o_windup`: a unit whose weapon does not fire while moving attacks an enemy in range while a
/// move order is queued behind the attack. Measures its displacement during its swings (in
/// 1/1000 world units) and the ticks it spent winding up.
fn windup(pipeline: MovementPipeline) -> Result<Play, HarnessError> {
    let mut play = Play::new(48, Vec::new(), pipeline)?;
    let shooter = pick(&play.world, "wind-up weapon", |a| {
        mobile_ground(a)
            && a.weapon.as_ref().is_some_and(|w| {
                w.allowed_movement == AllowedMovement::Stopped
                    && w.max_range >= SimScalar::from_num(4)
            })
    })?;
    let foe_type = pick(&play.world, "foe", mobile_ground)?;
    let id = play
        .world
        .spawn_unit(shooter, ME, at(20, 24))
        .map_err(fail)?;
    let foe = play
        .world
        .spawn_unit(foe_type, FOE, at(23, 24))
        .map_err(fail)?;
    play.order(
        ME,
        &[id],
        UnitOrder::AttackTarget {
            target: foe,
            origin: AttackOrigin::Explicit,
        },
        false,
    );
    play.order(ME, &[id], UnitOrder::Move { target: at(40, 24) }, true);
    let (mut swing_ticks, mut swing_moved) = (0_u32, SimScalar::ZERO);
    for _ in 0..300 {
        let before = play.position(id).unwrap_or(SimVec2::ZERO);
        let winding = play
            .world
            .entities
            .get(&id)
            .is_some_and(|e| matches!(e.weapon_phase, sim_core::WeaponPhase::Windup { .. }));
        play.step(Vec::new());
        if winding {
            swing_ticks += 1;
            swing_moved += (play.position(id).unwrap_or(before) - before).length();
        }
    }
    play.measure("swing_ticks", swing_ticks);
    play.measure("swing_moved_milli", milli(swing_moved));
    Ok(play)
}

/// `o_larva`: a larva spawner's larva wander for 1,500 ticks beside a crowd of the spawner's
/// own larva pushed by a walker passing through. Measures larva alive at the end and ticks any
/// larva stood off creep (its death test's reach).
fn larva(pipeline: MovementPipeline) -> Result<Play, HarnessError> {
    let mut play = Play::new(48, Vec::new(), pipeline)?;
    let spawner = pick(&play.world, "larva spawner", |a| {
        a.capabilities.larva.is_some()
    })?;
    let hatchery = play
        .world
        .spawn_structure(spawner, ME, 20, 20)
        .map_err(fail)?;
    let mut larva = Vec::new();
    for _ in 0..3 {
        if let Some(id) = play.world.spawn_larva(hatchery).map_err(fail)? {
            larva.push(id);
        }
    }
    play.idle(1_500);
    let alive = larva
        .iter()
        .filter(|id| {
            play.world
                .entities
                .get(id)
                .is_some_and(sim_core::Entity::is_alive)
        })
        .count();
    play.measure("larva", larva.len());
    play.measure("alive", alive);
    Ok(play)
}

/// `o_fog`: an explicit attack and a follow lose their enemy target to fog when it walks away
/// fast. Measures where each order ends (its position in 1/1000 world units) and when, then
/// plays the scene again with each target moved far away on the first tick it is out of sight
/// and measures whether the pursuers' trajectories stayed the same (O-5: no decision reads an
/// unseen target's position).
fn fog(pipeline: MovementPipeline) -> Result<Play, HarnessError> {
    let (mut play, still) = fog_play(pipeline, false)?;
    let (moved_play, moved) = fog_play(pipeline, true)?;
    play.measure("lost", still.lost);
    play.measure("relocated", moved.relocated);
    play.measure(
        "trajectory_kept",
        moved.relocated > 0 && moved.track == still.track,
    );
    play.unsupported += moved_play.unsupported;
    play.diagnostics += moved_play.diagnostics;
    Ok(play)
}

/// What one play of `o_fog` records beside its measures.
struct FogTrack {
    /// The pursuers' positions after every tick.
    track: Vec<(SimVec2, SimVec2)>,
    /// Targets that left the pursuers' player's sight.
    lost: u32,
    /// Targets moved far away on the tick they were lost.
    relocated: u32,
}

/// One play of `o_fog`; with `relocate`, each target is moved to a far fogged corner on the first
/// tick its cell is not visible to the pursuers' player.
fn fog_play(pipeline: MovementPipeline, relocate: bool) -> Result<(Play, FogTrack), HarnessError> {
    let mut play = Play::new(96, Vec::new(), pipeline)?;
    let slow = pick(&play.world, "pursuer", |a| {
        mobile_ground(a) && a.weapon.is_some()
    })?;
    let fast = play
        .world
        .catalog
        .archetypes()
        .filter(|a| mobile_ground(a))
        .max_by_key(|a| {
            (
                a.default_locomotion.max_speed,
                std::cmp::Reverse(a.unit_type_id),
            )
        })
        .map(|a| a.unit_type_id)
        .ok_or_else(|| fail("no fast walker"))?;
    let hunter = play.world.spawn_unit(slow, ME, at(10, 30)).map_err(fail)?;
    let follower = play.world.spawn_unit(slow, ME, at(10, 60)).map_err(fail)?;
    let prey_a = play.world.spawn_unit(fast, FOE, at(18, 30)).map_err(fail)?;
    let prey_b = play.world.spawn_unit(fast, FOE, at(18, 60)).map_err(fail)?;
    play.order(
        ME,
        &[hunter],
        UnitOrder::AttackTarget {
            target: prey_a,
            origin: AttackOrigin::Explicit,
        },
        false,
    );
    play.order(
        ME,
        &[follower],
        UnitOrder::Follow {
            target: prey_b,
            kind: FollowKind::Move,
        },
        false,
    );
    play.order(
        FOE,
        &[prey_a],
        UnitOrder::Move { target: at(90, 20) },
        false,
    );
    play.order(
        FOE,
        &[prey_b],
        UnitOrder::Move { target: at(90, 75) },
        false,
    );
    let mut record = FogTrack {
        track: Vec::new(),
        lost: 0,
        relocated: 0,
    };
    let preys = [(prey_a, at(93, 2)), (prey_b, at(93, 93))];
    let mut out_of_sight = [false; 2];
    let done = |w: &SimWorld| {
        [hunter, follower]
            .iter()
            .all(|id| w.entities.get(id).is_none_or(|e| e.order_queue.is_empty()))
    };
    let mut ended = None;
    for _ in 0..1_200 {
        if done(&play.world) {
            ended = Some(play.tick());
            break;
        }
        play.step(Vec::new());
        let pursuer = |id| play.position(id).unwrap_or(SimVec2::ZERO);
        record.track.push((pursuer(hunter), pursuer(follower)));
        for (i, &(prey, corner)) in preys.iter().enumerate() {
            if out_of_sight[i] || seen_by(&play.world, ME, prey) {
                continue;
            }
            out_of_sight[i] = true;
            record.lost += 1;
            if relocate {
                if let Some(e) = play.world.entities.get_mut(&prey) {
                    e.position = corner;
                    record.relocated += 1;
                }
            }
        }
    }
    let ended = ended.or_else(|| done(&play.world).then(|| play.tick()));
    play.measure("ended", tick_text(ended));
    for (label, id) in [("hunter", hunter), ("follower", follower)] {
        let p = play.position(id).unwrap_or(SimVec2::ZERO);
        play.measure(
            &format!("{label}_at"),
            format!("{},{}", milli(p.x), milli(p.y)),
        );
    }
    Ok((play, record))
}

/// Whether `id`'s cell is visible to `player` now (a dead or absent entity is not).
fn seen_by(world: &SimWorld, player: PlayerId, id: EntityId) -> bool {
    let (Some(map), Some(e)) = (world.vision_maps.get(player), world.entities.get(&id)) else {
        return false;
    };
    e.position.x >= SimScalar::ZERO
        && e.position.y >= SimScalar::ZERO
        && map.visibility_at(whole_cell(e.position.x), whole_cell(e.position.y))
            == VisibilityState::Visible
}

/// A non-negative world coordinate's cell index.
fn whole_cell(value: SimScalar) -> u32 {
    u32::try_from(whole(value)).unwrap_or(0)
}

/// `o_embedded` (B-419): a unit spawned inside true rock and ordered to move, and a unit inside
/// the footprint of a structure that has died, which its player still remembers. Measures how
/// each order ends (`arrived`, `noprogress`, `ended_short` or `open`) and the tick, whether the
/// dead structure was still remembered when the second unit was placed in it, and the first tick
/// that unit stood outside the footprint.
fn embedded(pipeline: MovementPipeline) -> Result<Play, HarnessError> {
    let side = 48_u32;
    let mut cells = vec![MapCell::default_ground(CliffLevel(0)); (side * side) as usize];
    for y in 20..24 {
        for x in 8..12 {
            if let Some(cell) = cells.get_mut((y * side + x) as usize) {
                cell.flags.remove(CellFlags::GROUND_PATHABLE);
            }
        }
    }
    let mut play = Play::with_cells(side, cells, Vec::new(), pipeline)?;
    let kind = pick(&play.world, "walker", mobile_ground)?;
    let rock = play.world.spawn_unit(kind, ME, at(4, 4)).map_err(fail)?;
    if let Some(e) = play.world.entities.get_mut(&rock) {
        e.position = SimVec2::new(SimScalar::from_num(10), SimScalar::from_num(22));
    }
    play.order(ME, &[rock], UnitOrder::Move { target: at(40, 22) }, false);
    // The clean-room movement sets it beside the rock at once, 30 units from its goal.
    let (outcome, tick) = walk_outcome(&mut play, rock, at(40, 22), 400);
    play.measure("rock", outcome);
    play.measure("rock_tick", tick_text(tick));
    remembered_footprint(&mut play, kind)?;
    Ok(play)
}

/// The second half of `o_embedded`: a structure of the other player is seen by a scout, which
/// then leaves; the structure dies out of sight, and a walker placed at its footprint's centre is
/// ordered out. The walker's own sight clears the stale memory, so its route must walk once the
/// belief updates (A19-9), never end as arrived while embedded.
fn remembered_footprint(play: &mut Play, kind: UnitTypeId) -> Result<(), HarnessError> {
    let structure_type = play
        .world
        .catalog
        .archetypes()
        .filter_map(|a| footprint(a).map(|f| (f, a.unit_type_id)))
        .filter(|&((w, h), _)| w >= 3 && h >= 3)
        .map(|(_, id)| id)
        .min()
        .ok_or_else(|| fail("no structure with a 3x3 footprint"))?;
    let (width_cells, height_cells) = play
        .world
        .catalog
        .get(structure_type)
        .ok()
        .and_then(footprint)
        .ok_or_else(|| fail("the structure lost its footprint"))?;
    let (left, top) = (30_u32, 34_u32);
    let structure = play
        .world
        .spawn_structure(structure_type, FOE, left, top)
        .map_err(fail)?;
    play.world.spawn_unit(kind, FOE, at(46, 2)).map_err(fail)?;
    let scout = play.world.spawn_unit(kind, ME, at(30, 31)).map_err(fail)?;
    play.idle(4);
    if let Some(e) = play.world.entities.get_mut(&scout) {
        e.position = at(2, 2);
    }
    play.idle(2);
    if let Some(e) = play.world.entities.get_mut(&structure) {
        e.hp = SimScalar::ZERO;
    }
    play.idle(2);
    let width = side_of(&play.world);
    let remembered = play.world.known_blocked_cells.get(ME).is_some_and(|known| {
        (top..top + height_cells).any(|y| {
            (left..left + width_cells).any(|x| known.get((y * width + x) as usize) == Some(&true))
        })
    });
    let gone = !play.world.entities.contains_key(&structure);
    play.measure("belief_remembered", remembered && gone);
    let centre = SimVec2::new(
        SimScalar::from_num(left) + SimScalar::from_num(width_cells) * SimScalar::HALF,
        SimScalar::from_num(top) + SimScalar::from_num(height_cells) * SimScalar::HALF,
    );
    let walker = play.world.spawn_unit(kind, ME, at(2, 46)).map_err(fail)?;
    if let Some(e) = play.world.entities.get_mut(&walker) {
        e.position = centre;
    }
    let goal = at(44, 44);
    let start = play.tick();
    play.order(ME, &[walker], UnitOrder::Move { target: goal }, false);
    let span = |start: u32, len: u32| {
        let from = i32::try_from(start).unwrap_or(0);
        from..from + i32::try_from(len).unwrap_or(0)
    };
    let (columns, rows) = (span(left, width_cells), span(top, height_cells));
    let inside = |p: SimVec2| columns.contains(&whole(p.x)) && rows.contains(&whole(p.y));
    let mut left_at = None;
    let (outcome, tick) = walk_outcome_with(play, walker, goal, 200, |p, tick| {
        if left_at.is_none() && p.is_some_and(|p| !inside(p)) {
            left_at = Some(tick);
        }
    });
    play.measure("belief", outcome);
    play.measure("belief_tick", tick_text(tick.map(|t| t - start)));
    play.measure("belief_left", tick_text(left_at.map(|t| t - start)));
    Ok(())
}

/// The map's width in cells.
fn side_of(world: &SimWorld) -> u32 {
    world.map.width()
}

/// Steps until `id`'s order ends or reports `NoProgress`, at most `limit` ticks; how it ended
/// (`arrived` within 2 units of `goal`, `ended_short`, `noprogress` or `open`) and the tick.
fn walk_outcome(
    play: &mut Play,
    id: EntityId,
    goal: SimVec2,
    limit: u32,
) -> (&'static str, Option<u32>) {
    walk_outcome_with(play, id, goal, limit, |_, _| {})
}

/// [`walk_outcome`], calling `each` with `id`'s position and the tick after every step.
fn walk_outcome_with(
    play: &mut Play,
    id: EntityId,
    goal: SimVec2,
    limit: u32,
    mut each: impl FnMut(Option<SimVec2>, u32),
) -> (&'static str, Option<u32>) {
    for _ in 0..limit {
        play.step(Vec::new());
        each(play.position(id), play.tick());
        let no_progress = play
            .world
            .route_outcomes()
            .iter()
            .any(|o| o.entity == id && o.kind == RouteOutcomeKind::NoProgress);
        if no_progress {
            return ("noprogress", Some(play.tick()));
        }
        if play
            .world
            .entities
            .get(&id)
            .is_some_and(|e| e.order_queue.is_empty())
        {
            let near = play
                .position(id)
                .is_some_and(|p| (p - goal).length() < SimScalar::from_num(2));
            return (
                if near { "arrived" } else { "ended_short" },
                Some(play.tick()),
            );
        }
    }
    ("open", None)
}

/// The verdict of one scene by the criteria of A19 (e): `None` when it passes, else why not.
#[must_use]
pub fn judge(cleanroom: &OrdersResult, horizon: &OrdersResult) -> Option<String> {
    if cleanroom.unsupported > 0 {
        return Some(format!("O-1: {} unsupported", cleanroom.unsupported));
    }
    let n = |r: &OrdersResult, k: &str| r.number(k);
    let within = |c: Option<i64>, h: Option<i64>, permille: i64| match (c, h) {
        (Some(c), Some(h)) => c * 1000 <= h * permille,
        (None, None) => true,
        _ => false,
    };
    match cleanroom.scene {
        "o_harvest" => {
            for key in ["minerals", "gas"] {
                let (c, h) = (n(cleanroom, key).unwrap_or(0), n(horizon, key).unwrap_or(0));
                if (c - h).abs() * 100 > h * 5 || h == 0 {
                    return Some(format!("O-2: {key} {c} vs {h}"));
                }
            }
            (n(cleanroom, "unreachable") != Some(0) || n(horizon, "unreachable") != Some(0))
                .then(|| "O-2: unreachable task events".to_owned())
        }
        "o_build" => (0..4).find_map(|i| {
            let key = format!("begun{i}");
            (!within(n(cleanroom, &key), n(horizon, &key), 1150) || n(cleanroom, &key).is_none())
                .then(|| format!("O-2: {key}"))
        }),
        "o_transport" => ["unload1", "unload2"].iter().find_map(|key| {
            (!within(n(cleanroom, key), n(horizon, key), 1150)).then(|| format!("O-2: {key}"))
        }),
        "o_cast" => (0..4).find_map(|i| {
            let key = format!("cast{i}");
            let spent = format!("spent{i}");
            ((!within(n(cleanroom, &key), n(horizon, &key), 1150))
                || cleanroom.get(&spent) != horizon.get(&spent))
            .then(|| format!("O-3: {key}"))
        }),
        "o_switch" => ["entered", "left"]
            .iter()
            .find_map(|key| {
                (!within(n(cleanroom, key), n(horizon, key), 1150)).then(|| format!("O-3: {key}"))
            })
            .or_else(|| {
                (cleanroom.get("refused_dropped") != Some("true"))
                    .then(|| "O-3: refused switch kept".to_owned())
            }),
        "o_stun" => (n(cleanroom, "locked_moved_milli") != Some(0)
            || cleanroom.get("order_kept") != Some("true"))
        .then(|| "O-4: a locked walker moved or lost its order".to_owned()),
        "o_windup" => (n(cleanroom, "swing_moved_milli") > n(horizon, "swing_moved_milli"))
            .then(|| "O-4: moved more through its swings than under Horizon".to_owned()),
        "o_larva" => (cleanroom.get("alive") != cleanroom.get("larva"))
            .then(|| "O-4: a larva left creep".to_owned()),
        "o_fog" => {
            if cleanroom.get("ended") == Some("-") {
                Some("O-5: a fog-lost order never ended".to_owned())
            } else {
                (cleanroom.get("trajectory_kept") != Some("true"))
                    .then(|| "O-5: moving the lost target changed the trajectory".to_owned())
            }
        }
        "o_embedded" => {
            if !matches!(cleanroom.get("rock"), Some("arrived" | "noprogress")) {
                Some("O-6: the embedded unit neither walked nor reported".to_owned())
            } else if cleanroom.get("belief_remembered") != Some("true") {
                Some("O-6: the dead structure was not remembered".to_owned())
            } else {
                (cleanroom.get("belief") != Some("arrived"))
                    .then(|| "O-6: the unit in a remembered footprint did not walk out".to_owned())
            }
        }
        _ => Some("unknown scene".to_owned()),
    }
}

/// Plays every scene under both pipelines on `jobs` threads and reports both lines and the
/// verdict of each.
///
/// # Errors
/// The first [`HarnessError`] of any scene.
pub fn report(jobs: usize) -> Result<String, HarnessError> {
    let work: Vec<(&str, MovementPipeline)> = SCENES
        .iter()
        .flat_map(|&s| {
            [
                (s, MovementPipeline::Cleanroom),
                (s, MovementPipeline::Horizon),
            ]
        })
        .collect();
    let next = std::sync::atomic::AtomicUsize::new(0);
    let results = std::sync::Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for _ in 0..jobs.max(1) {
            scope.spawn(|| loop {
                let index = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let Some(&(scene, pipeline)) = work.get(index) else {
                    break;
                };
                let result = run_scene(scene, pipeline);
                if let Ok(mut guard) = results.lock() {
                    guard.push((index, result));
                }
            });
        }
    });
    let mut results = results
        .into_inner()
        .map_err(|_| HarnessError::Io("a worker thread panicked".to_owned()))?;
    results.sort_by_key(|(i, _)| *i);
    let mut text = String::new();
    let mut verdicts = String::from("\n## verdicts (plan Amendment 19 (e))\n");
    let mut iter = results.into_iter().map(|(_, r)| r);
    while let (Some(c), Some(h)) = (iter.next(), iter.next()) {
        let (c, h) = (c?, h?);
        let _ = writeln!(text, "{}\n{}", c.line(), h.line());
        let verdict = judge(&c, &h).unwrap_or_else(|| "pass".to_owned());
        let _ = writeln!(verdicts, "{:<12} {verdict}", c.scene);
    }
    text.push_str(&verdicts);
    Ok(text)
}
