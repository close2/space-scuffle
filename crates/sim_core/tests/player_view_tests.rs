//! `PlayerView`, `preview_site` and knowledge-based admission, on the real skirmish world.
//!
//! # Responsibility
//! Proves what a player's interface is told, and that it is the truth the simulation acts on.
//! The view must hold no enemy data and change nothing. Every option it offers must match what
//! the real command does. Admission must answer from what the player knows, so a refusal is
//! never a remote detector, and the truth must arrive with the unit.
//!
//! # How it fits
//! Plan WP1. This is the headless half of fog: the client's HUD reads this record and never the
//! world, so these tests stand in for it.
//!
//! # Invariants
//! - Scenario, map, loadouts and catalogs are the shipped files, embedded at compile time.
//! - Behaviour is driven through `PlayerCommand`. Setup may set money, place entities or draw
//!   down nodes, as other behavioural tests do, and never during what a test is measuring.
//! - Slugs are read from data here. Simulation source names none of them.

use sim_core::economy::{GameCommandError, GameCommandReceipt, TaskEventKind};
use sim_core::production::construction::BuildRejection;
use sim_core::production::{MorphAdmissionError, ProductionAdmissionError};
use sim_core::scenario::{build_world_with_catalogs, ScenarioManifest, StartLoadoutCatalog};
use sim_core::{SimWorld, UnitArchetype, UnitCatalog, UpgradeCatalog};
use sim_map::{CliffLevel, GameMap, MapCell, MapFile, PlacementFailureReason, ResourceNode};
use sim_types::{
    AbilityLockView, AttackOrigin, CommandOptionView, CommandSubject, EntityId, ForceView,
    OptionLock, OrderPathKind, PlayerCommand, PlayerId, PlayerSlot, PlayerView, QueuedItem,
    ResourceKind, ResourceNodeId, ShapeKind, SimScalar, SimVec2, SiteRefusal, Tick, TickBundle,
    UnitOrder, UnitTypeId, VisibilityState,
};
use std::error::Error;

const SCENARIO: &str = include_str!("../../../assets/scenarios/skirmish.ron");
const MAP: &str = include_str!("../../../assets/maps/showcase_canyon.scmap.ron");
const LOADOUTS: &str = include_str!("../../../assets/catalog/start_loadouts.ron");
const UNITS: &str = include_str!("../../../assets/catalog/units.ron");
const STRUCTURES: &str = include_str!("../../../assets/catalog/structures.ron");
const UPGRADES: &str = include_str!("../../../assets/catalog/upgrades.ron");
const PLACEMENT_RULES: &str = include_str!("../../../assets/catalog/placement_rules.ron");

const HOME: PlayerId = PlayerId(0);
const AWAY: PlayerId = PlayerId(1);
/// More money than any test spends, so that money never decides an outcome.
const RICH: u32 = 1_000_000;
/// Minimum-corner cells of the home player's buildings, on open plateau clear of its nodes.
// (12, 2): plan `2026-11-20-resource-footprints` Amendment 2 puts a geyser's 3×3 at (0..2, 0..2),
// under the former site (2, 2).
const TRAINING_SITE: (u32, u32) = (12, 2);
const MODULE_SITE: (u32, u32) = (2, 7);
const WALK_LIMIT: u32 = 6_000;

type TestResult = Result<(), Box<dyn Error>>;

/// The shipped units and structures with the shipped placement rules: the world places its
/// resource nodes by their footprints (plan `2026-11-20-resource-footprints` D-4).
fn units() -> Result<UnitCatalog, Box<dyn Error>> {
    let mut units =
        UnitCatalog::from_ron_str_bundle(&sim_fixtures::shipped_factions(), UNITS, STRUCTURES)?;
    units.set_placement_rules(sim_core::catalog::PlacementRules::from_ron_str(
        PLACEMENT_RULES,
    )?);
    Ok(units)
}

fn skirmish() -> Result<SimWorld, Box<dyn Error>> {
    let manifest = ScenarioManifest::from_ron_str(SCENARIO)?;
    let document = MapFile::from_ron_str(MAP)?.decode()?;
    let loadouts = StartLoadoutCatalog::from_ron_str(LOADOUTS)?;
    Ok(build_world_with_catalogs(
        &document,
        &loadouts,
        &manifest.players,
        3,
        units()?,
        UpgradeCatalog::from_ron_str(&sim_fixtures::shipped_factions(), UPGRADES)?,
    )?)
}

fn type_of(world: &SimWorld, slug: &str) -> Result<UnitTypeId, Box<dyn Error>> {
    Ok(world.catalog.id_by_slug(slug).ok_or(slug.to_owned())?)
}

fn command(player: PlayerId, entities: Vec<EntityId>, order: UnitOrder) -> PlayerCommand {
    PlayerCommand {
        player_id: player,
        entities,
        order,
        queue: false,
    }
}

fn step(world: &mut SimWorld, commands: Vec<PlayerCommand>) {
    let bundle = TickBundle {
        tick: Tick(world.current_tick),
        commands,
        state_checksum: None,
    };
    world.step(&bundle);
}

fn idle(world: &mut SimWorld, ticks: u32) {
    for _ in 0..ticks {
        step(world, Vec::new());
    }
}

/// Steps until `done`, failing on any diagnostic and at the limit.
fn until(
    world: &mut SimWorld,
    limit: u32,
    done: impl Fn(&SimWorld) -> bool,
) -> Result<(), Box<dyn Error>> {
    for _ in 0..limit {
        if done(world) {
            return Ok(());
        }
        step(world, Vec::new());
        if !world.diagnostics().is_empty() {
            return Err(format!("{:?}", world.diagnostics()).into());
        }
    }
    Err(format!("not done after {limit} ticks").into())
}

/// Issues one game command and returns what admission said.
fn admit(
    world: &mut SimWorld,
    player: PlayerId,
    entities: Vec<EntityId>,
    order: UnitOrder,
) -> Result<Result<GameCommandReceipt, GameCommandError>, Box<dyn Error>> {
    step(world, vec![command(player, entities, order)]);
    let outcome = world.game_command_outcomes().first();
    Ok(outcome.ok_or("the command left no outcome")?.result.clone())
}

fn view_of(world: &SimWorld, viewer: PlayerId) -> PlayerView {
    let mut view = PlayerView::default();
    world.write_player_view(viewer, &mut view);
    view
}

fn builders(world: &SimWorld, owner: PlayerId) -> Vec<EntityId> {
    world
        .entities
        .values()
        .filter(|entity| entity.owner == owner)
        .filter(|entity| {
            world
                .catalog
                .get(entity.unit_type_id)
                .is_ok_and(|arch| arch.capabilities.can_construct())
        })
        .map(|entity| entity.id)
        .collect()
}

/// The first of `owner`'s structures, with the minimum corner of its footprint.
fn base_of(world: &SimWorld, owner: PlayerId) -> Result<(EntityId, (u32, u32)), Box<dyn Error>> {
    let found = world
        .map
        .structures()
        .iter()
        .find(|(id, _)| world.entities[id].owner == owner)
        .map(|(id, placed)| (*id, placed.top_left));
    Ok(found.ok_or("the player has no structure")?)
}

fn nodes_of_side(world: &SimWorld, home: bool, kind: ResourceKind) -> Vec<ResourceNodeId> {
    (0_u32..)
        .zip(world.map.resources())
        .filter(|(_, node)| node.kind == kind && (node.cell.0 < 32) == home)
        .map(|(index, _)| ResourceNodeId(index))
        .collect()
}

fn sees_node(world: &SimWorld, player: PlayerId, node: ResourceNodeId) -> bool {
    let (x, y) = world.map.resources()[node.0 as usize].cell;
    world
        .vision_maps
        .get(player)
        .is_some_and(|vision| vision.visibility_at(x, y) == VisibilityState::Visible)
}

/// Exhausts every node on the far side, so a worker there finds nothing to move on to.
fn exhaust_far_side(world: &mut SimWorld) {
    for node in world.map.resources_mut() {
        if node.cell.0 >= 32 {
            node.remaining = 0;
        }
    }
}

/// How far along the shipped tech path a stage of the agreement test is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Stage {
    Opening,
    TierLadder,
    FoundationDown,
    TrainingDone,
    ModuleDone,
    Researching,
    Researched,
}

fn finished(world: &SimWorld, unit_type: UnitTypeId) -> bool {
    world
        .entities
        .values()
        .any(|e| e.owner == HOME && e.unit_type_id == unit_type && e.is_completed)
}

fn first_of(world: &SimWorld, unit_type: UnitTypeId) -> Result<EntityId, Box<dyn Error>> {
    let found = world
        .entities
        .values()
        .find(|e| e.owner == HOME && e.unit_type_id == unit_type);
    Ok(found.ok_or("no such entity")?.id)
}

fn build_at(unit_type: UnitTypeId, (cell_x, cell_y): (u32, u32)) -> UnitOrder {
    UnitOrder::Build {
        structure_type: unit_type,
        cell_x,
        cell_y,
    }
}

/// The first cell of the home side where `viewer` could put `structure`.
fn open_site(world: &SimWorld, structure: UnitTypeId) -> Result<(u32, u32), Box<dyn Error>> {
    let found = (0..32)
        .flat_map(|y| (0..32).map(move |x| (x, y)))
        .find(|&(x, y)| world.preview_site(HOME, structure, x, y).is_ok());
    Ok(found.ok_or("no open site")?)
}

/// A fresh world at `stage`, reached by replaying the same commands every time.
fn world_at(stage: Stage) -> Result<SimWorld, Box<dyn Error>> {
    let mut world = skirmish()?;
    world.player_resources[PlayerSlot::ALL[0]].minerals = RICH;
    world.player_resources[PlayerSlot::ALL[0]].gas = RICH;
    idle(&mut world, 1);
    if stage == Stage::Opening {
        return Ok(world);
    }
    if stage == Stage::TierLadder {
        // Setup: the structure that researches tiers is placed directly, because the tier rule
        // needs only the structure and not the long road to it.
        let lab = type_of(&world, "mechanics_lab_dome")?;
        let (x, y) = open_site(&world, lab)?;
        world.spawn_structure(lab, HOME, x, y)?;
        idle(&mut world, 1);
        return Ok(world);
    }
    let training = type_of(&world, "assembly_bay_dome")?;
    let module = type_of(&world, "tech_module_pod")?;
    let crew = builders(&world, HOME);
    let order = build_at(training, TRAINING_SITE);
    step(&mut world, vec![command(HOME, vec![crew[0]], order)]);
    until(&mut world, WALK_LIMIT, |w| first_of(w, training).is_ok())?;
    if stage == Stage::FoundationDown {
        return Ok(world);
    }
    until(&mut world, WALK_LIMIT, |w| finished(w, training))?;
    if stage == Stage::TrainingDone {
        return Ok(world);
    }
    step(
        &mut world,
        vec![command(HOME, vec![crew[1]], build_at(module, MODULE_SITE))],
    );
    until(&mut world, WALK_LIMIT, |w| finished(w, module))?;
    if stage == Stage::ModuleDone {
        return Ok(world);
    }
    let lab = first_of(&world, training)?;
    let upgrade = world
        .upgrade_catalog
        .get_by_slug("overclock_stim")
        .ok_or("shipped upgrade")?
        .upgrade_id;
    step(
        &mut world,
        vec![command(HOME, vec![lab], UnitOrder::Research { upgrade })],
    );
    if stage == Stage::Researching {
        return Ok(world);
    }
    until(&mut world, WALK_LIMIT, |w| {
        w.player_upgrades[PlayerSlot::ALL[0]]
            .completed_upgrade_slugs
            .contains("overclock_stim")
    })?;
    Ok(world)
}

/// What a real command did, in the view's terms.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Verdict {
    Accepted,
    OutOfSupply,
    Locked(OptionLock),
}

fn production_verdict(error: &ProductionAdmissionError) -> Result<Verdict, String> {
    match error {
        ProductionAdmissionError::Supply { .. } => Ok(Verdict::OutOfSupply),
        ProductionAdmissionError::MissingPrerequisite(missing) => {
            Ok(Verdict::Locked(OptionLock::MissingStructure(*missing)))
        }
        ProductionAdmissionError::UpgradeAlreadyResearched(_) => {
            Ok(Verdict::Locked(OptionLock::Researched))
        }
        ProductionAdmissionError::UpgradeAlreadyQueued(_) => {
            Ok(Verdict::Locked(OptionLock::Researching))
        }
        ProductionAdmissionError::UpgradeTierLocked(_) => {
            Ok(Verdict::Locked(OptionLock::TierLocked))
        }
        other => Err(format!("no view of {other:?}")),
    }
}

/// Everything in the catalog that makes `option` possible, as selected entities.
fn recipients_of(world: &SimWorld, option: &CommandOptionView) -> Vec<EntityId> {
    let slug_of = |id: UnitTypeId| world.catalog.get(id).map_or("", |a| a.slug.as_str());
    let able = |arch: &UnitArchetype| match option.subject {
        CommandSubject::Train(product) => arch.trains_units.iter().any(|s| s == slug_of(product)),
        CommandSubject::Research(upgrade) => world
            .upgrade_catalog
            .get_by_id(upgrade)
            .is_some_and(|def| arch.researches_upgrades.contains(&def.slug)),
        CommandSubject::Raise(structure) => world
            .catalog
            .get(structure)
            .is_ok_and(|structure| arch.can_raise(structure)),
        CommandSubject::Morph(target) => world.catalog.morph_spec(arch, target).is_some(),
        CommandSubject::Warp(product) => arch
            .capabilities
            .warp_train
            .as_ref()
            .is_some_and(|spec| spec.product(product).is_some()),
    };
    world
        .entities
        .values()
        .filter(|e| e.owner == HOME && e.is_completed)
        .filter(|e| world.catalog.get(e.unit_type_id).is_ok_and(able))
        .map(|e| e.id)
        .collect()
}

fn order_for(world: &SimWorld, subject: CommandSubject) -> Result<UnitOrder, Box<dyn Error>> {
    Ok(match subject {
        CommandSubject::Train(unit_type) => UnitOrder::Produce { unit_type },
        CommandSubject::Research(upgrade) => UnitOrder::Research { upgrade },
        CommandSubject::Raise(structure) => build_at(structure, open_site(world, structure)?),
        CommandSubject::Morph(into) => UnitOrder::Morph { into },
        // A warp-in needs a powered point; no gate stands in these worlds (plan
        // `2026-12-02-morphs-larva-warpin-power` WP8: `morph_view_tests` checks warp options).
        CommandSubject::Warp(product) => {
            return Err(format!("no warp-in point in this world for {product:?}").into())
        }
    })
}

/// Whether `subject` can be ordered somewhere at all: a module that adds production lines has no
/// site while no structure it could serve stands, which the preview says and not the option.
fn has_a_place(world: &SimWorld, subject: CommandSubject) -> bool {
    let CommandSubject::Raise(structure) = subject else {
        return true;
    };
    let module = |arch: &UnitArchetype| arch.capabilities.extra_lines.is_some();
    !world.catalog.get(structure).is_ok_and(module) || open_site(world, structure).is_ok()
}

/// What a game command's outcome says, in the view's terms.
fn game_verdict(
    option: &CommandOptionView,
    result: &Result<GameCommandReceipt, GameCommandError>,
) -> Result<Verdict, String> {
    match result {
        Ok(_) => Ok(Verdict::Accepted),
        Err(
            GameCommandError::Build(BuildRejection::MissingPrerequisite(missing))
            | GameCommandError::Morph(MorphAdmissionError::MissingPrerequisite(missing)),
        ) => Ok(Verdict::Locked(OptionLock::MissingStructure(*missing))),
        Err(other) => Err(format!("{option:?} refused: {other:?}")),
    }
}

/// Issues the view's morph `option` alone on one tick and returns its verdict; an accepted
/// morph is cancelled on the next tick, so each morph of one source is judged by its own lock
/// and not refused because another morph of the same source started (plan
/// `2026-12-02-morphs-larva-warpin-power` WP3).
fn morph_agreement(
    world: &mut SimWorld,
    option: &CommandOptionView,
) -> Result<Verdict, Box<dyn Error>> {
    let recipients = recipients_of(world, option);
    let order = order_for(world, option.subject)?;
    step(world, vec![command(HOME, recipients.clone(), order)]);
    let outcome = world
        .game_command_outcomes()
        .first()
        .ok_or_else(|| format!("{option:?} left no outcome"))?;
    let verdict = game_verdict(option, &outcome.result)?;
    if verdict == Verdict::Accepted {
        step(
            world,
            vec![command(HOME, recipients, UnitOrder::CancelMorph)],
        );
    }
    Ok(verdict)
}

/// Issues every option of the view as its real command and compares the results. Returns what
/// was seen, so the caller can prove the test was not vacuous.
fn check_agreement(mut world: SimWorld) -> Result<Vec<Verdict>, Box<dyn Error>> {
    let view = view_of(&world, HOME);
    let mut verdicts = Vec::with_capacity(view.options.len());
    // Morphs first, one at a time (see `morph_agreement`); every other option together.
    let morph = |option: &&CommandOptionView| matches!(option.subject, CommandSubject::Morph(_));
    for option in view.options.iter().filter(morph) {
        let verdict = morph_agreement(&mut world, option)?;
        match option.lock {
            Some(lock) => assert_eq!(verdict, Verdict::Locked(lock), "{option:?}"),
            None => assert_eq!(verdict, Verdict::Accepted, "{option:?}"),
        }
        verdicts.push(verdict);
    }
    let options: Vec<&CommandOptionView> = view
        .options
        .iter()
        .filter(|option| !morph(option))
        .filter(|option| has_a_place(&world, option.subject))
        .collect();
    let mut commands = Vec::with_capacity(options.len());
    for option in &options {
        commands.push(command(
            HOME,
            recipients_of(&world, option),
            order_for(&world, option.subject)?,
        ));
    }
    step(&mut world, commands);
    for (index, option) in options.into_iter().enumerate() {
        let production = world
            .production_outcomes()
            .iter()
            .find(|outcome| outcome.command_index == index);
        let game = world
            .game_command_outcomes()
            .iter()
            .find(|outcome| outcome.command_index == index);
        let verdict = match (production, game) {
            (Some(outcome), _) => match &outcome.result {
                Ok(_) => Verdict::Accepted,
                Err(error) => production_verdict(error)?,
            },
            (None, Some(outcome)) => game_verdict(option, &outcome.result)?,
            (None, None) => return Err(format!("{option:?} left no outcome").into()),
        };
        match option.lock {
            Some(lock) => assert_eq!(verdict, Verdict::Locked(lock), "{option:?}"),
            None => assert!(
                matches!(verdict, Verdict::Accepted | Verdict::OutOfSupply),
                "{option:?} was refused: {verdict:?}"
            ),
        }
        verdicts.push(verdict);
    }
    Ok(verdicts)
}

#[test]
fn the_view_changes_nothing() -> TestResult {
    let mut world = skirmish()?;
    let crew = builders(&world, HOME);
    let target = nodes_of_side(&world, true, ResourceKind::Mineral)[0];
    step(
        &mut world,
        vec![command(HOME, crew, UnitOrder::Harvest { target })],
    );
    idle(&mut world, 60);
    let before = (world.compute_checksum(), world.next_entity_id);
    let mut view = PlayerView::default();
    for slot in 0..=8 {
        world.write_player_view(PlayerId(slot), &mut view);
        let _ = world.preview_site(PlayerId(slot), UnitTypeId(1), 2, 2);
    }
    assert_eq!((world.compute_checksum(), world.next_entity_id), before);
    Ok(())
}

#[test]
fn a_viewer_outside_the_slots_gets_an_empty_view() -> TestResult {
    let world = skirmish()?;
    let stranger = PlayerId(8);
    let mut view = view_of(&world, HOME);
    world.write_player_view(stranger, &mut view);
    let expected = PlayerView {
        tick: Tick(world.current_tick),
        viewer: stranger,
        ..PlayerView::default()
    };
    assert_eq!(view, expected);
    let structure = type_of(&world, "assembly_bay_dome")?;
    assert_eq!(
        world.preview_site(stranger, structure, 2, 2),
        Err(SiteRefusal::InvalidRequest)
    );
    Ok(())
}

#[test]
fn a_warmed_view_keeps_its_buffers() -> TestResult {
    type Marks = [(usize, usize); 8];
    fn marks(view: &PlayerView) -> Marks {
        [
            (
                view.visibility.capacity(),
                view.visibility.as_ptr() as usize,
            ),
            (view.queues.capacity(), view.queues.as_ptr() as usize),
            (view.jobs.capacity(), view.jobs.as_ptr() as usize),
            (view.carriers.capacity(), view.carriers.as_ptr() as usize),
            (view.laden.capacity(), view.laden.as_ptr() as usize),
            (view.options.capacity(), view.options.as_ptr() as usize),
            (
                view.completed_types.capacity(),
                view.completed_types.as_ptr() as usize,
            ),
            (
                view.visible_nodes.capacity(),
                view.visible_nodes.as_ptr() as usize,
            ),
        ]
    }

    let mut world = skirmish()?;
    world.player_resources[PlayerSlot::ALL[0]].minerals = RICH;
    let crew = builders(&world, HOME);
    let target = nodes_of_side(&world, true, ResourceKind::Mineral)[0];
    let (base, _) = base_of(&world, HOME)?;
    let worker = world.entities[&crew[0]].unit_type_id;
    step(
        &mut world,
        vec![
            command(HOME, crew, UnitOrder::Harvest { target }),
            command(HOME, vec![base], UnitOrder::Produce { unit_type: worker }),
        ],
    );
    let mut view = PlayerView::default();
    // Warm through a whole mining trip, with every worker laden at some point.
    for _ in 0..600 {
        step(&mut world, Vec::new());
        world.write_player_view(HOME, &mut view);
    }
    let warmed = marks(&view);
    for _ in 0..500 {
        step(&mut world, Vec::new());
        world.write_player_view(HOME, &mut view);
        assert_eq!(marks(&view), warmed, "tick {}", world.current_tick);
    }
    Ok(())
}

#[test]
fn no_enemy_data_reaches_the_view() -> TestResult {
    let mut world = skirmish()?;
    world.player_resources[PlayerSlot::ALL[1]].minerals = RICH;
    let enemy_crew = builders(&world, AWAY);
    let (enemy_base, _) = base_of(&world, AWAY)?;
    let worker = world.entities[&enemy_crew[0]].unit_type_id;
    let target = nodes_of_side(&world, false, ResourceKind::Mineral)[0];
    let carrier_type = world
        .catalog
        .archetypes()
        .find(|arch| {
            arch.capabilities.transport.is_some()
                && arch.default_locomotion.mover_type == sim_types::MoverType::Air
        })
        .ok_or("no carrier in the catalog")?
        .unit_type_id;
    let hall = world.entities[&enemy_base].position;
    let carrier = world.spawn_unit(carrier_type, AWAY, hall)?;
    step(
        &mut world,
        vec![
            command(AWAY, enemy_crew, UnitOrder::Harvest { target }),
            command(
                AWAY,
                vec![enemy_base],
                UnitOrder::Produce { unit_type: worker },
            ),
        ],
    );
    assert!(view_of(&world, AWAY).queue_of(enemy_base).is_some());
    assert!(view_of(&world, HOME).queue_of(enemy_base).is_none());
    until(&mut world, WALK_LIMIT, |w| {
        w.entities
            .values()
            .any(|e| e.owner == AWAY && e.cargo.is_some())
    })?;

    let enemy = view_of(&world, AWAY);
    assert_ne!(enemy.laden.len(), 0);
    // The town halls carry too (plan `2026-12-07-transport-unload-cadence` Amendment 1).
    assert!(enemy.carriers.iter().any(|seen| seen.entity == carrier));

    let home = view_of(&world, HOME);
    assert!(home.queues.iter().all(|q| q.entity != enemy_base));
    assert!(home.laden.iter().all(|id| world.entities[id].owner == HOME));
    assert!(
        home.carriers
            .iter()
            .all(|seen| world.entities[&seen.entity].owner == HOME),
        "only the viewer's own carriers"
    );
    assert_eq!(
        home.status.minerals,
        world.player_resources[PlayerSlot::ALL[0]].minerals,
        "the status is the viewer's own"
    );
    assert_eq!(
        home.visibility,
        world.vision_maps[PlayerSlot::ALL[0]].states()
    );
    Ok(())
}

#[test]
fn the_view_reports_the_viewers_own_queue_cargo_and_carrier() -> TestResult {
    let mut world = skirmish()?;
    world.player_resources[PlayerSlot::ALL[0]].minerals = RICH;
    let crew = builders(&world, HOME);
    let (base, _) = base_of(&world, HOME)?;
    let worker_type = world.entities[&crew[0]].unit_type_id;
    let target = nodes_of_side(&world, true, ResourceKind::Mineral)[0];
    let carrier_type = world
        .catalog
        .archetypes()
        .find(|arch| {
            arch.capabilities.transport.is_some()
                && arch.default_locomotion.mover_type == sim_types::MoverType::Air
        })
        .ok_or("no carrier in the catalog")?;
    let capacity = carrier_type
        .capabilities
        .transport
        .as_ref()
        .map_or(0, |spec| spec.cargo_space);
    let carrier_type = carrier_type.unit_type_id;
    let passenger = crew[1];
    let carrier = world.spawn_unit(carrier_type, HOME, world.entities[&passenger].position)?;
    step(
        &mut world,
        vec![
            command(HOME, vec![crew[0]], UnitOrder::Harvest { target }),
            command(HOME, vec![passenger], UnitOrder::Load { carrier }),
            command(
                HOME,
                vec![base],
                UnitOrder::Produce {
                    unit_type: worker_type,
                },
            ),
            command(
                HOME,
                vec![base],
                UnitOrder::Produce {
                    unit_type: worker_type,
                },
            ),
        ],
    );
    let view = view_of(&world, HOME);
    let queue = view.queue_of(base).ok_or("the base is training")?;
    assert_eq!(queue.job_count, 2);
    let jobs = view.jobs_of(queue);
    assert_eq!(jobs[0].item, QueuedItem::Unit(worker_type));
    assert!(jobs[0].remaining_ticks <= jobs[0].total_ticks);
    assert_eq!(jobs[1].remaining_ticks, jobs[1].total_ticks);

    until(&mut world, WALK_LIMIT, |w| {
        w.entities[&passenger].is_loaded_in_transport() && w.entities[&crew[0]].cargo.is_some()
    })?;
    let view = view_of(&world, HOME);
    assert_eq!(view.laden, vec![crew[0]]);
    // The town hall carries too (plan `2026-12-07-transport-unload-cadence` Amendment 1), so
    // the carrier is found by its id.
    let seen = view
        .carriers
        .iter()
        .find(|seen| seen.entity == carrier)
        .ok_or("the carrier is in the view")?;
    assert_eq!(seen.capacity, capacity);
    assert!(seen.slots_used > 0);
    Ok(())
}

#[test]
fn a_dead_entity_awaiting_reap_is_absent() -> TestResult {
    let mut world = skirmish()?;
    let crew = builders(&world, HOME);
    let worker = world.entities[&crew[0]].unit_type_id;
    for id in &crew {
        world.entities.get_mut(id).ok_or("listed above")?.hp = SimScalar::ZERO;
    }
    let view = view_of(&world, HOME);
    assert!(!view.completed_types.contains(&worker));
    assert!(view
        .options
        .iter()
        .all(|o| !matches!(o.subject, CommandSubject::Raise(_))));
    Ok(())
}

#[test]
fn the_view_and_admission_agree() -> TestResult {
    let stages = [
        Stage::Opening,
        Stage::TierLadder,
        Stage::FoundationDown,
        Stage::TrainingDone,
        Stage::ModuleDone,
        Stage::Researching,
        Stage::Researched,
    ];
    let runs: Vec<Result<Vec<Verdict>, String>> = std::thread::scope(|scope| {
        let handles: Vec<_> = stages
            .iter()
            .map(|&stage| {
                scope.spawn(move || {
                    world_at(stage)
                        .and_then(check_agreement)
                        .map_err(|error| format!("{stage:?}: {error}"))
                })
            })
            .collect();
        handles
            .into_iter()
            .map(|handle| {
                handle
                    .join()
                    .unwrap_or_else(|_| Err("stage panicked".to_owned()))
            })
            .collect()
    });
    let mut seen = Vec::new();
    for run in runs {
        seen.extend(run?);
    }
    // Every kind of answer occurred, so the comparison above was not vacuous.
    let saw = |test: fn(&Verdict) -> bool| seen.iter().any(test);
    assert!(saw(|v| *v == Verdict::Accepted));
    assert!(saw(|v| matches!(
        v,
        Verdict::Locked(OptionLock::MissingStructure(_))
    )));
    assert!(saw(|v| *v == Verdict::Locked(OptionLock::TierLocked)));
    assert!(saw(|v| *v == Verdict::Locked(OptionLock::Researching)));
    assert!(saw(|v| *v == Verdict::Locked(OptionLock::Researched)));
    Ok(())
}

/// Plan `2026-12-02-morphs-larva-warpin-power` WP3: the view offers each authored morph of a
/// completed source once, priced at the increment (the target's totals less the source's) and
/// locked by the morph's own missing structure; it offers no morph-only row to raise (D-3).
#[test]
fn the_view_offers_each_morph_at_its_increment() -> TestResult {
    let world = world_at(Stage::TrainingDone)?;
    let view = view_of(&world, HOME);
    let completed = &view.completed_types;
    let mut offered = 0;
    for source in world.catalog.archetypes() {
        if completed.binary_search(&source.unit_type_id).is_err() {
            continue;
        }
        for spec in &source.capabilities.morphs {
            let target = world.catalog.get_by_slug(&spec.into).ok_or("a target")?;
            let increment =
                UnitCatalog::morph_increment(source, target, spec.count).ok_or("an increment")?;
            let missing = spec
                .requires_structures
                .iter()
                .filter_map(|slug| world.catalog.get_by_slug(slug))
                .map(|a| a.unit_type_id)
                .find(|required| completed.binary_search(required).is_err());
            let option = view
                .options
                .iter()
                .find(|o| o.subject == CommandSubject::Morph(target.unit_type_id))
                .ok_or("the morph is offered")?;
            assert_eq!(
                (option.minerals, option.gas, option.supply, option.count),
                (
                    increment.minerals,
                    increment.gas,
                    increment.supply,
                    spec.count
                )
            );
            assert_eq!(option.lock, missing.map(OptionLock::MissingStructure));
            offered += 1;
        }
    }
    assert!(offered >= 2, "the command hall's two morphs");
    let locks: Vec<bool> = view
        .options
        .iter()
        .filter(|o| matches!(o.subject, CommandSubject::Morph(_)))
        .map(|o| o.lock.is_none())
        .collect();
    assert!(locks.contains(&true) && locks.contains(&false), "{locks:?}");
    for option in &view.options {
        if let CommandSubject::Raise(structure) = option.subject {
            assert!(!world.catalog.get(structure)?.morph_only);
        }
    }
    Ok(())
}

#[test]
fn the_view_tracks_the_tech_path() -> TestResult {
    let world = world_at(Stage::Researched)?;
    let view = view_of(&world, HOME);
    assert!(view
        .options
        .windows(2)
        .all(|pair| pair[0].subject < pair[1].subject));
    assert!(view
        .completed_types
        .windows(2)
        .all(|pair| pair[0] < pair[1]));
    let soldier = type_of(&world, "pulse_bot")?;
    let train = view
        .options
        .iter()
        .find(|o| o.subject == CommandSubject::Train(soldier))
        .ok_or("the finished training structure offers its soldier")?;
    let arch = world.catalog.get(soldier)?;
    assert_eq!(
        (train.minerals, train.gas, train.supply),
        (arch.mineral_cost, arch.gas_cost, arch.supply_cost)
    );
    // The soldier is not on the field yet, so its overclock is not a thing this player owns.
    assert!(!view.overclock_ready.contains(&soldier));
    Ok(())
}

#[test]
fn overclock_is_ready_only_once_researched_and_owned() -> TestResult {
    let mut early = world_at(Stage::Opening)?;
    let soldier = type_of(&early, "pulse_bot")?;
    let (base, _) = base_of(&early, HOME)?;
    let beside_base = early.entities[&base].position;
    early.spawn_unit(soldier, HOME, beside_base)?;
    assert!(!view_of(&early, HOME).overclock_ready.contains(&soldier));

    let mut late = world_at(Stage::Researched)?;
    late.spawn_unit(soldier, HOME, beside_base)?;
    assert_eq!(view_of(&late, HOME).overclock_ready, vec![soldier]);
    Ok(())
}

#[test]
fn a_foundation_blocks_its_site_but_is_no_prerequisite() -> TestResult {
    let world = world_at(Stage::FoundationDown)?;
    let training = type_of(&world, "assembly_bay_dome")?;
    assert_eq!(
        world.preview_site(HOME, training, TRAINING_SITE.0, TRAINING_SITE.1),
        Err(SiteRefusal::KnownStructure)
    );
    let view = view_of(&world, HOME);
    assert!(!view.completed_types.contains(&training));
    let soldier = CommandSubject::Train(type_of(&world, "pulse_bot")?);
    assert!(view.options.iter().all(|o| o.subject != soldier));
    let plant = type_of(&world, "machining_plant_dome")?;
    let raise = view
        .options
        .iter()
        .find(|o| o.subject == CommandSubject::Raise(plant))
        .ok_or("workers can raise the plant")?;
    assert_eq!(raise.lock, Some(OptionLock::MissingStructure(training)));
    Ok(())
}

#[test]
fn a_hidden_node_reports_nothing_until_seen() -> TestResult {
    let mut world = skirmish()?;
    idle(&mut world, 2);
    let far = nodes_of_side(&world, false, ResourceKind::Mineral)[0];
    let near = nodes_of_side(&world, true, ResourceKind::Mineral)[0];
    let view = view_of(&world, HOME);
    assert!(view.visible_nodes.iter().any(|node| node.id == near));
    assert!(view.visible_nodes.iter().all(|node| node.id != far));

    world.map.resources_mut()[far.0 as usize].remaining = 321;
    let scout = world.entities[&builders(&world, HOME)[0]].unit_type_id;
    let spot = world.map.resources()[far.0 as usize].pos;
    world.spawn_unit(scout, HOME, spot)?;
    idle(&mut world, 2);
    let view = view_of(&world, HOME);
    let seen = view.visible_nodes.iter().find(|node| node.id == far);
    assert_eq!(seen.ok_or("the scout stands on it")?.remaining, 321);
    assert!(view
        .visible_nodes
        .windows(2)
        .all(|pair| pair[0].id < pair[1].id));
    Ok(())
}

#[test]
fn preview_ignores_a_structure_the_player_has_never_seen() -> TestResult {
    let mut world = skirmish()?;
    idle(&mut world, 3);
    let (_, (x, y)) = base_of(&world, AWAY)?;
    let structure = type_of(&world, "assembly_bay_dome")?;
    assert!(world.map.can_place_building(x, y, 3, 3).is_err());
    assert_eq!(world.preview_site(HOME, structure, x, y), Ok(()));
    Ok(())
}

/// Shows `HOME` the enemy base with a scout, then removes the scout. Returns the base's corner.
fn glimpse_enemy_base(world: &mut SimWorld) -> Result<(u32, u32), Box<dyn Error>> {
    let (base, corner) = base_of(world, AWAY)?;
    let scout_type = world.entities[&builders(world, HOME)[0]].unit_type_id;
    let spot = world.entities[&base].position;
    let spot = SimVec2::new(spot.x, spot.y - SimScalar::from_num(4));
    let scout = world.spawn_unit(scout_type, HOME, spot)?;
    idle(world, 3);
    let (x, y) = corner;
    let index = y as usize * world.map.width() as usize + x as usize;
    assert!(
        world.known_blocked_cells[PlayerSlot::ALL[0]][index],
        "the scout saw it"
    );
    world.entities.get_mut(&scout).ok_or("just spawned")?.hp = SimScalar::ZERO;
    idle(world, 3);
    assert_eq!(
        world.vision_maps[PlayerSlot::ALL[0]].visibility_at(x, y),
        VisibilityState::Fogged
    );
    Ok(corner)
}

/// The force view lists every own unit with its order, an enemy only while it is seen, and an
/// enemy structure seen once as remembered at the place it was seen.
#[test]
fn the_force_view_shows_own_units_and_only_the_enemies_seen() -> TestResult {
    let mut world = skirmish()?;
    let crew = builders(&world, HOME);
    let target = nodes_of_side(&world, true, ResourceKind::Mineral)[0];
    step(
        &mut world,
        vec![command(HOME, crew.clone(), UnitOrder::Harvest { target })],
    );
    let mut forces = ForceView::default();
    let checksum = world.compute_checksum();
    world.write_force_view(HOME, &mut forces);
    assert_eq!(world.compute_checksum(), checksum);
    let owned = world.entities.values().filter(|e| e.owner == HOME);
    assert_eq!(forces.own.len(), owned.count());
    for worker in &crew {
        let unit = forces.own_unit(*worker).ok_or("an own worker is listed")?;
        assert_eq!(unit.order, Some(UnitOrder::Harvest { target }));
        assert!(unit.completed && unit.commandable && !unit.needs_builder);
    }
    assert_eq!((forces.others.len(), forces.remembered.len()), (0, 0));

    let (base, _) = base_of(&world, AWAY)?;
    glimpse_enemy_base(&mut world)?;
    world.write_force_view(HOME, &mut forces);
    assert!(forces.others.is_empty(), "the base is in fog again");
    let [remembered] = forces.remembered.as_slice() else {
        return Err(format!("one structure was seen: {:?}", forces.remembered).into());
    };
    assert_eq!((remembered.entity, remembered.owner), (base, AWAY));
    assert_eq!(remembered.position, world.entities[&base].position);

    let spot = world.entities[&base].position + SimVec2::from_i32(0, -4);
    let scout_type = world.entities[&crew[0]].unit_type_id;
    world.spawn_unit(scout_type, HOME, spot)?;
    idle(&mut world, 3);
    world.write_force_view(HOME, &mut forces);
    assert!(forces.others.iter().any(|unit| unit.entity == base));
    assert!(forces.others.iter().all(|unit| unit.owner == AWAY));
    assert!(forces.remembered.is_empty(), "seen now, so not remembered");

    world.write_force_view(PlayerId(8), &mut forces);
    assert!(forces.own.is_empty() && forces.others.is_empty());
    Ok(())
}

#[test]
fn preview_refuses_a_structure_seen_once_even_in_fog() -> TestResult {
    let mut world = skirmish()?;
    idle(&mut world, 3);
    let (x, y) = glimpse_enemy_base(&mut world)?;
    let structure = type_of(&world, "assembly_bay_dome")?;
    assert_eq!(
        world.preview_site(HOME, structure, x, y),
        Err(SiteRefusal::KnownStructure)
    );
    Ok(())
}

#[test]
fn a_structure_gone_in_fog_stays_remembered_until_seen_empty() -> TestResult {
    let mut world = skirmish()?;
    idle(&mut world, 3);
    world.player_resources[PlayerSlot::ALL[0]].minerals = RICH;
    let (x, y) = glimpse_enemy_base(&mut world)?;
    // A second enemy structure keeps the match alive once the first falls out of sight.
    let structure = type_of(&world, "assembly_bay_dome")?;
    world.spawn_structure(structure, AWAY, 40, 56)?;
    let (base, _) = base_of(&world, AWAY)?;
    world.entities.get_mut(&base).ok_or("listed above")?.hp = SimScalar::ZERO;
    idle(&mut world, 3);
    assert!(world.map.can_place_building(x, y, 3, 3).is_ok());
    assert_eq!(
        world.preview_site(HOME, structure, x, y),
        Err(SiteRefusal::KnownStructure)
    );
    let crew = builders(&world, HOME);
    let order = build_at(structure, (x, y));
    assert_eq!(
        admit(&mut world, HOME, crew, order)?,
        Err(GameCommandError::Build(BuildRejection::RememberedStructure))
    );

    // Seeing the cell empty clears the memory, and with it the refusal.
    let scout_type = world.entities[&builders(&world, HOME)[0]].unit_type_id;
    let spot = SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(y));
    world.spawn_unit(scout_type, HOME, spot)?;
    idle(&mut world, 3);
    assert_eq!(world.preview_site(HOME, structure, x, y), Ok(()));
    Ok(())
}

#[test]
fn preview_refuses_the_players_own_structure_on_tick_zero() -> TestResult {
    let world = skirmish()?;
    assert_eq!(world.current_tick, 0);
    let (_, (x, y)) = base_of(&world, HOME)?;
    let structure = type_of(&world, "assembly_bay_dome")?;
    assert_eq!(
        world.preview_site(HOME, structure, x, y),
        Err(SiteRefusal::KnownStructure)
    );
    Ok(())
}

#[test]
fn preview_judges_public_terrain_and_nodes_at_any_range() -> TestResult {
    let world = skirmish()?;
    let structure = type_of(&world, "assembly_bay_dome")?;
    let extractor = world
        .catalog
        .archetypes()
        .find(|arch| arch.capabilities.is_gas_extractor)
        .ok_or("no extractor in the catalog")?
        .unit_type_id;
    let soldier = type_of(&world, "pulse_bot")?;
    let width = world.map.width();

    assert_eq!(
        world.preview_site(HOME, structure, width, 0),
        Err(SiteRefusal::OutOfBounds)
    );
    assert_eq!(
        world.preview_site(HOME, soldier, 2, 2),
        Err(SiteRefusal::InvalidRequest)
    );
    assert_eq!(
        world.preview_site(HOME, UnitTypeId(u16::MAX), 2, 2),
        Err(SiteRefusal::InvalidRequest)
    );
    let far = nodes_of_side(&world, false, ResourceKind::Mineral)[0];
    let (x, y) = world.map.resources()[far.0 as usize].cell;
    assert_eq!(
        world.preview_site(HOME, structure, x, y),
        Err(SiteRefusal::CoversResource)
    );
    assert_eq!(
        world.preview_site(HOME, extractor, x, y),
        Err(SiteRefusal::ExtractorNeedsGas)
    );
    assert_eq!(
        world.preview_site(HOME, extractor, TRAINING_SITE.0, TRAINING_SITE.1),
        Err(SiteRefusal::ExtractorNeedsGas)
    );
    // An extractor centred on a home gas node (the node cell is read from the map; plan
    // `2026-11-20-resource-footprints` D-10 re-laid the showcase's geysers behind the bases).
    let gas = nodes_of_side(&world, true, ResourceKind::Gas)[0];
    let (gx, gy) = world.map.resources()[gas.0 as usize].cell;
    assert!(world.preview_site(HOME, extractor, gx - 1, gy - 1).is_ok());
    Ok(())
}

/// F-9 of plan `2026-11-19-footprint-flags`: a town hall analogue's site beside a home mineral
/// node, clear under no placement rules, is refused under the shipped rings as
/// `SiteRefusal::NearResources`.
#[test]
fn the_preview_reports_near_resources() -> TestResult {
    let mut world = skirmish()?;
    let hall = world
        .catalog
        .archetypes()
        .find(|arch| {
            arch.placement_excludes
                .has(sim_types::PlacementFlag::NearResources)
        })
        .ok_or("no town hall analogue")?
        .unit_type_id;
    // The world was built with the shipped rules (its nodes stand on their footprints, plan
    // `2026-11-20-resource-footprints` D-4); the search runs with no rings, as the site's
    // clearance apart from the rings is what it looks for.
    world
        .catalog
        .set_placement_rules(sim_core::catalog::PlacementRules::NONE);
    let mut beside = None;
    'search: for node in nodes_of_side(&world, true, ResourceKind::Mineral) {
        let (x, y) = world.map.resources()[node.0 as usize].cell;
        for (dx, dy) in [(2_i64, -2_i64), (-7, -2), (-2, 2), (-2, -7)] {
            let (Ok(sx), Ok(sy)) = (
                u32::try_from(i64::from(x) + dx),
                u32::try_from(i64::from(y) + dy),
            ) else {
                continue;
            };
            if world.preview_site(HOME, hall, sx, sy).is_ok() {
                beside = Some((sx, sy));
                break 'search;
            }
        }
    }
    let (x, y) = beside.ok_or("no clear site beside a home mineral node")?;
    world.catalog.set_placement_rules(
        sim_fixtures::shipped_catalogs()
            .units
            .placement_rules()
            .clone(),
    );
    assert_eq!(
        world.preview_site(HOME, hall, x, y),
        Err(SiteRefusal::NearResources)
    );
    Ok(())
}

#[test]
fn a_build_on_a_hidden_structure_is_accepted_and_abandoned_on_arrival() -> TestResult {
    let mut world = skirmish()?;
    idle(&mut world, 3);
    world.player_resources[PlayerSlot::ALL[0]].minerals = RICH;
    let (_, site) = base_of(&world, AWAY)?;
    let structure = type_of(&world, "assembly_bay_dome")?;
    let builder = builders(&world, HOME)[0];
    let structures_before = world.map.structures().len();
    // The enemy's workers would otherwise answer an intruder before it reached the site.
    for enemy in world.entities.values_mut() {
        if enemy.owner == AWAY && !enemy.is_immobile {
            enemy.hp = SimScalar::ZERO;
        }
    }

    let order = build_at(structure, site);
    assert_eq!(
        admit(&mut world, HOME, vec![builder], order)?,
        Ok(GameCommandReceipt::Accepted { recipients: 1 })
    );

    let mut abandoned = None;
    for _ in 0..WALK_LIMIT {
        step(&mut world, Vec::new());
        assert!(world.diagnostics().is_empty(), "{:?}", world.diagnostics());
        if let Some(event) = world.task_events().iter().find(|e| e.entity == builder) {
            abandoned = Some(event.kind.clone());
            break;
        }
    }
    assert!(
        matches!(
            abandoned,
            Some(TaskEventKind::BuildAbandoned(BuildRejection::Blocked(
                PlacementFailureReason::OccupiedByStructure(_)
            )))
        ),
        "{abandoned:?}"
    );
    assert_eq!(
        world.player_resources[PlayerSlot::ALL[0]].minerals,
        RICH,
        "nothing was paid"
    );
    assert_eq!(world.map.structures().len(), structures_before);
    assert!(!matches!(
        world.entities[&builder].order_queue.front(),
        Some(UnitOrder::Build { .. })
    ));
    Ok(())
}

#[test]
fn an_exhausted_hidden_node_takes_the_order_and_ends_it_on_arrival() -> TestResult {
    let mut world = skirmish()?;
    idle(&mut world, 3);
    exhaust_far_side(&mut world);
    let target = nodes_of_side(&world, false, ResourceKind::Mineral)[0];
    let worker = builders(&world, HOME)[0];
    assert!(!sees_node(&world, HOME, target));

    assert_eq!(
        admit(
            &mut world,
            HOME,
            vec![worker],
            UnitOrder::Harvest { target }
        )?,
        Ok(GameCommandReceipt::Accepted { recipients: 1 })
    );

    // The news waits for the worker: nothing is said while the node is out of sight.
    let mut ended = false;
    for _ in 0..WALK_LIMIT {
        step(&mut world, Vec::new());
        assert!(world.diagnostics().is_empty(), "{:?}", world.diagnostics());
        let event = world.task_events().iter().find(|e| e.entity == worker);
        if let Some(event) = event {
            assert_eq!(event.kind, TaskEventKind::ResourceExhausted);
            assert!(
                sees_node(&world, HOME, target),
                "reported before it was seen"
            );
            ended = true;
            break;
        }
        assert_eq!(
            world.entities[&worker].order_queue.front(),
            Some(&UnitOrder::Harvest { target })
        );
    }
    assert!(ended, "the worker never reached the node");
    Ok(())
}

#[test]
fn an_exhausted_visible_node_is_refused() -> TestResult {
    let mut world = skirmish()?;
    idle(&mut world, 3);
    let target = nodes_of_side(&world, true, ResourceKind::Mineral)[0];
    assert!(sees_node(&world, HOME, target));
    world.map.resources_mut()[target.0 as usize].remaining = 0;
    let worker = builders(&world, HOME)[0];
    assert_eq!(
        admit(
            &mut world,
            HOME,
            vec![worker],
            UnitOrder::Harvest { target }
        )?,
        Err(GameCommandError::ResourceExhausted(target))
    );
    Ok(())
}

/// An unplaced geyser anchored at `(x, y)`, its position the cell's centre.
fn geyser(x: u32, y: u32) -> ResourceNode {
    let centre = |v: u32| SimScalar::from_num(v) + SimScalar::HALF;
    ResourceNode {
        pos: SimVec2::new(centre(x), centre(y)),
        kind: ResourceKind::Gas,
        remaining: 100,
        cell: (x, y),
        placed: None,
    }
}

/// Lifts, on every row of `ids`, the rules that are another test's business: prerequisites,
/// required placement flags (creep, plan `2026-12-02-creep` D-6) and power (plan
/// `2026-12-02-morphs-larva-warpin-power` D-12), so only the builder and structure pair decides.
fn lift_other_rules(world: &mut SimWorld, ids: &[UnitTypeId]) -> TestResult {
    for &id in ids {
        let arch = world.catalog.get_mut(id)?;
        arch.requires_structures.clear();
        arch.placement_requires = sim_types::PlacementFlags::empty();
        arch.capabilities.power_user = None;
        arch.capabilities.extra_lines = None;
    }
    Ok(())
}

#[test]
fn can_raise_matches_admission_for_every_catalog_pair() -> TestResult {
    const SIDE: u32 = 160;
    const GAS_CELL: u32 = 150;
    // The geyser every extractor is ordered onto, then one geyser per extractor member: an
    // extractor stands only exactly over a geyser (plan `2026-11-20-resource-footprints` D-6).
    const MEMBER_GEYSERS: u32 = 8;
    let mut nodes = vec![geyser(GAS_CELL, GAS_CELL)];
    nodes.extend((0..MEMBER_GEYSERS).map(|k| geyser(110 + 4 * k, 140)));
    let map = GameMap::from_cells(
        SIDE,
        SIDE,
        vec![MapCell::default_ground(CliffLevel(0)); (SIDE * SIDE) as usize],
        nodes,
        Vec::new(),
    )?;
    let mut world = sim_fixtures::world(map, 5);
    world.catalog = units()?;
    world.player_resources[PlayerSlot::ALL[0]].minerals = RICH;
    world.player_resources[PlayerSlot::ALL[0]].gas = RICH;
    let ids: Vec<UnitTypeId> = world.catalog.archetypes().map(|a| a.unit_type_id).collect();

    lift_other_rules(&mut world, &ids)?;
    let mut members = Vec::with_capacity(ids.len());
    let mut next_site = 0;
    let mut next_geyser = 0;
    for &id in &ids {
        let arch = world.catalog.get(id)?;
        let shape = arch.shape;
        let member = if arch.capabilities.is_gas_extractor {
            assert!(next_geyser < MEMBER_GEYSERS, "a geyser for every extractor");
            let x = 110 + 4 * next_geyser;
            next_geyser += 1;
            world.spawn_structure(id, HOME, x - 1, 139)?
        } else if matches!(shape, ShapeKind::BuildingDome { .. }) {
            let (x, y) = (next_site % 12 * 8, next_site / 12 * 8 + 16);
            next_site += 1;
            world.spawn_structure(id, HOME, x, y)?
        } else {
            let spot = SimScalar::from_num(4);
            world.spawn_unit(id, HOME, SimVec2::new(spot, spot))?
        };
        members.push((id, member));
    }
    // Sight is another rule's business too (plan `2026-11-19-footprint-flags` WP2): the crawler
    // analogues refuse a site the player does not see, so a sighted unit stands beside the shared
    // site and vision is measured once before the orders.
    let lookout = world
        .catalog
        .archetypes()
        .find(|arch| {
            !matches!(arch.shape, ShapeKind::BuildingDome { .. })
                && arch.sight_radius >= SimScalar::from_num(8)
        })
        .ok_or("no sighted unit")?
        .unit_type_id;
    let beside = SimVec2::new(
        SimScalar::from_num(102) + SimScalar::HALF,
        SimScalar::from_num(8) + SimScalar::HALF,
    );
    world.spawn_unit(lookout, HOME, beside)?;
    step(&mut world, Vec::new());

    let mut commands = Vec::new();
    let mut pairs = Vec::new();
    for &structure in &ids {
        let arch = world.catalog.get(structure)?;
        let site = if arch.capabilities.is_gas_extractor {
            (GAS_CELL - 1, GAS_CELL - 1)
        } else {
            (100, 2)
        };
        for &(member_type, member) in &members {
            // A unit no player selects (a hangar's member) takes no player command at all:
            // admission drops it (plan `2026-11-28-carrier-interceptors` D-8, H-9).
            if !world.catalog.get(member_type)?.selectable {
                continue;
            }
            pairs.push((member_type, structure));
            commands.push(command(HOME, vec![member], build_at(structure, site)));
        }
    }
    step(&mut world, commands);

    let mut raised = 0;
    for outcome in world.game_command_outcomes() {
        let (member, structure) = pairs[outcome.command_index];
        let (member, structure) = (world.catalog.get(member)?, world.catalog.get(structure)?);
        let expected = member.can_raise(structure);
        match &outcome.result {
            Ok(_) => {
                assert!(expected, "{} raised {}", member.slug, structure.slug);
                raised += 1;
            }
            Err(
                GameCommandError::NoCapableBuilder
                | GameCommandError::Build(BuildRejection::NotAStructure(_)),
            ) => assert!(!expected, "{} refused {}", member.slug, structure.slug),
            // A morph-only row (plan `2026-12-02-morphs-larva-warpin-power` D-3) is refused as
            // such before any builder is looked for, whoever is ordered to raise it.
            Err(GameCommandError::Build(BuildRejection::MorphOnly(refused))) => {
                assert!(structure.morph_only, "{} {}", member.slug, structure.slug);
                assert_eq!(*refused, structure.unit_type_id);
            }
            // A unit that takes only its morphs (the larva, B-298) is dropped from a build like
            // any other order, and raises nothing.
            Err(GameCommandError::MorphOrdersOnlyRecipient(_)) => {
                assert!(member.capabilities.morph_orders_only, "{}", member.slug);
                assert!(!expected, "{} {}", member.slug, structure.slug);
            }
            Err(other) => return Err(format!("{member:?} {other:?}").into()),
        }
    }
    assert_eq!(world.game_command_outcomes().len(), pairs.len());
    assert!(raised > 0);
    Ok(())
}

/// The first archetype with a mode whose first ability is a switch that needs no research (the
/// Burrow research gates the burrows, plan `2026-12-08-zerg-burrow` D-6), found by capability.
fn mode_unit(world: &SimWorld) -> Result<&UnitArchetype, Box<dyn Error>> {
    Ok(world
        .catalog
        .archetypes()
        .find(|arch| {
            !arch.modes.is_empty()
                && arch.abilities.first().is_some_and(|ability| {
                    matches!(
                        ability.effect,
                        sim_types::AbilityEffectSpec::SwitchMode { .. }
                    ) && world.is_ability_unlocked(arch, HOME, &ability.name)
                })
        })
        .ok_or("the catalog has a mode unit")?)
}

/// The viewer's mode units through a whole enter and leave (plan
/// `2026-11-09-client-mode-commands` D-9); the enemy's are absent.
#[test]
fn mode_states_follow_a_switch_in_and_out_and_hide_the_enemy() -> TestResult {
    let mut world = skirmish()?;
    let tank_type = mode_unit(&world)?.unit_type_id;
    // Beside a worker of each side, which stands on open ground.
    let home_spot = world.entities[&builders(&world, HOME)[0]].position;
    let away_spot = world.entities[&builders(&world, AWAY)[0]].position;
    let tank = world.spawn_unit(tank_type, HOME, home_spot)?;
    let theirs = world.spawn_unit(tank_type, AWAY, away_spot)?;
    let state = |world: &SimWorld| -> Vec<(Option<u8>, bool)> {
        let view = view_of(world, HOME);
        assert!(view.mode_states.iter().all(|state| state.entity != theirs));
        assert!(view
            .mode_states
            .windows(2)
            .all(|pair| pair[0].entity < pair[1].entity));
        view.mode_states
            .iter()
            .filter(|state| state.entity == tank)
            .map(|state| (state.settled_mode, state.channeling))
            .collect()
    };
    assert_eq!(state(&world), [(None, false)]);
    let switch = |direction| UnitOrder::SwitchMode {
        ability_index: 0,
        direction,
        target: None,
    };
    step(
        &mut world,
        vec![command(
            HOME,
            vec![tank],
            switch(sim_types::ModeDirection::Enter),
        )],
    );
    assert_eq!(state(&world), [(Some(0), true)], "entering");
    until(&mut world, 200, |world| {
        world.entities[&tank].channeling_remaining_ticks == 0
    })?;
    assert_eq!(state(&world), [(Some(0), false)], "in the mode");
    step(
        &mut world,
        vec![command(
            HOME,
            vec![tank],
            switch(sim_types::ModeDirection::Leave),
        )],
    );
    assert_eq!(state(&world), [(None, true)], "leaving");
    until(&mut world, 200, |world| {
        world.entities[&tank].channeling_remaining_ticks == 0
    })?;
    assert_eq!(state(&world), [(None, false)], "back in the default stance");
    Ok(())
}

/// An ability an upgrade unlocks is listed until researched, by type and index (D-9).
#[test]
fn ability_locks_list_an_unresearched_mode_ability() -> TestResult {
    let mut world = skirmish()?;
    let arch = mode_unit(&world)?;
    let (tank_type, slug, ability) = (
        arch.unit_type_id,
        arch.slug.clone(),
        arch.abilities[0].name.clone(),
    );
    let faction = world
        .catalog
        .factions()
        .faction(arch.faction)
        .ok_or("the mode unit's faction is in the catalog")?
        .slug
        .clone();
    let researched_at = world
        .catalog
        .archetypes()
        .find(|other| {
            other.faction == arch.faction && matches!(other.shape, ShapeKind::BuildingDome { .. })
        })
        .ok_or("the faction has a structure")?
        .slug
        .clone();
    let upgrades = format!(
        r#"(upgrades: [(
            upgrade_id: 1, slug: "learn_mode", name: "learn_mode", display_name: "Learn Mode",
            faction: "{faction}", level: 1, mineral_cost: 0, gas_cost: 0,
            research_ticks: 1, researched_at: "{researched_at}",
            effects: [UnlockAbility(target_slug: "{slug}", ability_slug: "{ability}")],
        )])"#
    );
    world.upgrade_catalog =
        UpgradeCatalog::from_ron_str(&sim_fixtures::shipped_factions(), &upgrades)?;
    let (base, _) = base_of(&world, HOME)?;
    world.spawn_unit(tank_type, HOME, world.entities[&base].position)?;
    assert_eq!(
        view_of(&world, HOME).ability_locks,
        [AbilityLockView {
            unit_type: tank_type,
            ability_index: 0
        }]
    );
    assert_eq!(view_of(&world, AWAY).ability_locks, [], "not owned");
    world.research_upgrade(HOME, "learn_mode")?;
    assert_eq!(view_of(&world, HOME).ability_locks, []);
    Ok(())
}

fn point(x: i32, y: i32) -> SimVec2 {
    SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(y))
}

/// A flat 48 × 48 world on the shipped catalog with a hidden enemy at (30, 24): a cloaked,
/// unarmed mobile unit of `AWAY`. Returns the world, the hidden unit, and the types of an
/// unarmed non-detector and an unarmed detector (plan `2026-11-09-effect-visualization` D-5).
fn concealment_world() -> Result<(SimWorld, EntityId, UnitTypeId, UnitTypeId), Box<dyn Error>> {
    let map = GameMap::new(48, 48, MapCell::default_ground(CliffLevel(0)))?;
    let mut world = sim_fixtures::world(map, 0x0e_ff10);
    let unarmed = |arch: &&UnitArchetype| {
        arch.weapon.is_none()
            && arch.ground_weapon.is_none()
            && arch.air_weapon.is_none()
            && arch.default_locomotion.max_speed > SimScalar::ZERO
    };
    let plain = world
        .catalog
        .archetypes()
        .filter(unarmed)
        .find(|arch| !arch.is_detector())
        .ok_or("a shipped unarmed unit")?
        .unit_type_id;
    let detector = world
        .catalog
        .archetypes()
        .filter(unarmed)
        .find(|arch| arch.is_detector())
        .ok_or("a shipped unarmed mobile detector")?
        .unit_type_id;
    let hidden = world.spawn_unit(plain, AWAY, point(30, 24))?;
    world.entities.get_mut(&hidden).ok_or("hidden")?.is_cloaked = true;
    // Each player keeps a unit in a far corner, so both stay in the match.
    world.spawn_unit(plain, HOME, point(3, 3))?;
    world.spawn_unit(plain, AWAY, point(44, 44))?;
    Ok((world, hidden, plain, detector))
}

fn visibility_at(view: &PlayerView, x: u32, y: u32) -> VisibilityState {
    view.visibility[(y * view.map_width + x) as usize]
}

#[test]
fn a_concealed_enemy_under_fog_is_not_revealed() -> TestResult {
    let (mut world, _hidden, _, _) = concealment_world()?;
    idle(&mut world, 2);
    let view = view_of(&world, HOME);
    assert_ne!(visibility_at(&view, 30, 24), VisibilityState::Visible);
    assert_eq!(view.revealed, []);
    Ok(())
}

#[test]
fn a_concealed_enemy_in_plain_sight_is_not_revealed() -> TestResult {
    let (mut world, _hidden, plain, _) = concealment_world()?;
    world.spawn_unit(plain, HOME, point(28, 24))?;
    idle(&mut world, 2);
    let view = view_of(&world, HOME);
    assert_eq!(visibility_at(&view, 30, 24), VisibilityState::Visible);
    assert_eq!(
        view.revealed,
        [],
        "seeing the cell is not detecting the unit"
    );
    Ok(())
}

#[test]
fn only_the_viewers_detection_reveals_and_never_its_own_units() -> TestResult {
    let (mut world, hidden, plain, detector) = concealment_world()?;
    world.spawn_unit(detector, HOME, point(28, 24))?;
    let own = world.spawn_unit(plain, HOME, point(29, 26))?;
    world.entities.get_mut(&own).ok_or("own")?.is_cloaked = true;
    idle(&mut world, 2);
    assert_eq!(view_of(&world, HOME).revealed, [hidden]);
    assert_eq!(
        view_of(&world, AWAY).revealed,
        [],
        "the hidden unit's owner detects nothing here, and its own units are never listed"
    );
    Ok(())
}

/// A scratch targeted effect-tree ability; the view reads no spell table.
fn scratch_cast(energy_cost: i32) -> sim_types::AbilitySpec {
    sim_types::AbilitySpec {
        name: "Scratch cast".to_owned(),
        target_kind: sim_types::AbilityTargetKind::TargetPosition,
        energy_cost: SimScalar::from_i32(energy_cost),
        cooldown_ticks: 10,
        cast_range: SimScalar::ONE,
        effect: sim_types::AbilityEffectSpec::Effect("scratch".to_owned()),
        leave_name: None,
        cast_backswing_ticks: 0,
        single_caster: true,
        target_filter: None,
        origin: None,
        usage: sim_types::AbilityUsage::default(),
        stops_without_deceleration: false,
        casts_while_moving: false,
        facing_arc_deg: SimScalar::from_i32(360),
        transient: false,
        channel: None,
        prep_ticks: 0,
        range_slop: SimScalar::ZERO,
        uninterruptible: false,
        silences_weapons: false,
        finish_ticks: 0,
    }
}

/// Effect-tree abilities of the viewer's units are listed with their cooldown and energy, in
/// order; other abilities and the enemy's casters are not (spellcaster plan D-10).
#[test]
fn cast_states_report_the_viewers_casters_cooldown_and_energy() -> TestResult {
    let (mut world, _hidden, plain, _) = concealment_world()?;
    let index = {
        let archetype = world.catalog.get_mut(plain)?;
        // Only the scratch cast is a cast here: the shipped unarmed unit may carry a cast of its
        // own (the Repair Shuttle's Heal, plan 2026-12-16-heal-and-repair D-10), and its other
        // abilities stay to show that they are not listed.
        archetype
            .abilities
            .retain(|ability| !ability.is_cast_command());
        archetype.capabilities.autocasts.clear();
        archetype.abilities.push(scratch_cast(50));
        u8::try_from(archetype.abilities.len() - 1)?
    };
    let caster = world.spawn_unit(plain, HOME, point(10, 10))?;
    let ready = world.spawn_unit(plain, HOME, point(12, 10))?;
    let theirs = world.spawn_unit(plain, AWAY, point(14, 10))?;
    let entity = world.entities.get_mut(&caster).ok_or("caster")?;
    entity.energy = SimScalar::from_i32(49);
    entity.ability_cooldowns[usize::from(index)] = 7;
    world.entities.get_mut(&ready).ok_or("ready")?.energy = SimScalar::from_i32(50);
    let view = view_of(&world, HOME);
    let state = |id: EntityId| view.cast_states.iter().find(|state| state.entity == id);
    let blocked = state(caster).ok_or("the caster is listed")?;
    assert_eq!(blocked.ability_index, index);
    assert_eq!(blocked.cooldown_ticks, 7);
    assert!(blocked.short_of_energy, "49 energy for a cast of 50");
    let free = state(ready).ok_or("the other caster is listed")?;
    assert_eq!((free.cooldown_ticks, free.short_of_energy), (0, false));
    assert!(state(theirs).is_none(), "no enemy caster is listed");
    assert!(
        view.cast_states
            .iter()
            .all(|state| state.ability_index == index),
        "only effect-tree abilities"
    );
    assert!(view.cast_states.windows(2).all(|pair| pair[0] < pair[1]));
    Ok(())
}

/// The view holds the energy of the viewer's units that have any, in whole points, and no
/// other player's.
#[test]
fn energies_report_the_viewers_casters_alone() -> TestResult {
    let (mut world, _hidden, plain, _) = concealment_world()?;
    world.catalog.get_mut(plain)?.max_energy = SimScalar::ZERO;
    let none = world.spawn_unit(plain, HOME, point(8, 10))?;
    let listed = |world: &SimWorld| {
        let energies = view_of(world, HOME).energies;
        energies.iter().any(|energy| energy.entity == none)
    };
    assert!(!listed(&world), "no pool, no entry");
    world.catalog.get_mut(plain)?.max_energy = SimScalar::from_i32(200);
    let caster = world.spawn_unit(plain, HOME, point(10, 10))?;
    let theirs = world.spawn_unit(plain, AWAY, point(14, 10))?;
    world.entities.get_mut(&caster).ok_or("caster")?.energy = SimScalar::from_num(74.75);
    let energies = view_of(&world, HOME).energies;
    let of = |id: EntityId| energies.iter().find(|energy| energy.entity == id);
    let held = of(caster).ok_or("the caster is listed")?;
    assert_eq!(
        (held.energy, held.max_energy),
        (74, 200),
        "never rounded up"
    );
    assert!(of(none).is_some(), "the type has a pool now");
    assert!(of(theirs).is_none(), "no enemy's energy");
    assert!(energies.windows(2).all(|pair| pair[0] < pair[1]));
    Ok(())
}

/// Plan `2026-11-23-production-queue` D-2, D-10: a structure whose front job waits for supply is
/// marked `supply_blocked`, and no other. Two producers' second jobs become ready to start on
/// the same update with room for one: the lower `EntityId` starts, the other waits.
#[test]
fn only_the_structure_waiting_for_supply_is_marked() -> TestResult {
    let map = GameMap::new(32, 32, MapCell::default_ground(CliffLevel(0)))?;
    let mut world = SimWorld::with_catalogs(map, 5, units()?, UpgradeCatalog::default())?;
    let (hall, product) = world
        .catalog
        .archetypes()
        .filter(|arch| !arch.supply_provided.is_zero())
        .find_map(|arch| {
            arch.trains_units.iter().find_map(|slug| {
                world
                    .catalog
                    .get_by_slug(slug)
                    .filter(|p| {
                        !matches!(p.shape, ShapeKind::BuildingDome { .. })
                            && !p.supply_cost.is_zero()
                    })
                    .map(|p| (arch.unit_type_id, p.unit_type_id))
            })
        })
        .ok_or("no producer of a mobile product with supply")?;
    let supply = world.catalog.get(product)?.supply_cost;
    let first = world.spawn_structure(hall, HOME, 4, 4)?;
    let second = world.spawn_structure(hall, HOME, 20, 4)?;
    let slot = PlayerSlot::ALL[0];
    world.player_resources[slot].minerals = RICH;
    world.player_resources[slot].gas = RICH;
    // In half units.
    let room = |world: &SimWorld| {
        world.player_resources[slot].supply_max.halves()
            - world.player_resources[slot].supply_used.halves()
    };
    let mut x = 1;
    while room(&world) >= 4 * supply.halves() {
        let at = SimVec2::new(SimScalar::from_i32(x), SimScalar::from_i32(26));
        world.spawn_unit(product, HOME, at)?;
        x += 1;
    }
    for producer in [first, first, second, second] {
        world.try_queue_production(HOME, &[producer], product)?;
    }
    let build_time = world.catalog.get(product)?.build_time_ticks;
    idle(&mut world, build_time + 1);
    assert_eq!(world.diagnostics(), []);
    let view = view_of(&world, HOME);
    let blocked = |producer| view.queue_of(producer).map(|queue| queue.supply_blocked);
    assert_eq!(blocked(first), Some(false));
    assert_eq!(blocked(second), Some(true));
    Ok(())
}

/// Plan `2026-11-23-production-queue` D-5, D-10: the view lists the viewer's own structures whose
/// rally resolves, at the resolved point; another player's rally, and a rally to a unit that is
/// gone, are absent.
#[test]
fn the_view_lists_only_the_viewers_own_resolved_rallies() -> TestResult {
    let mut world = skirmish()?;
    let (home, _) = base_of(&world, HOME)?;
    let (away, _) = base_of(&world, AWAY)?;
    let rallied = |world: &SimWorld, id| !world.entities[&id].rallies.is_empty();
    assert!(rallied(&world, home) && rallied(&world, away));
    let slot = world.entities[&home].rallies[0].slot;
    let point = world
        .rally_point(home, slot)
        .ok_or("the home hall's rally resolves")?;
    let view = view_of(&world, HOME);
    assert_eq!(view.rallies.len(), 1);
    assert_eq!(view.rallies[0].entity, home);
    assert_eq!(view.rallies[0].point, point.to_f32_array());
    // A rally to a unit that is gone does not resolve, so it is not shown.
    let crew = builders(&world, HOME);
    step(
        &mut world,
        vec![command(
            HOME,
            vec![home],
            UnitOrder::SetRally {
                target: sim_types::RallyTarget::Unit(crew[0]),
                slot: None,
            },
        )],
    );
    assert_eq!(view_of(&world, HOME).rallies.len(), 1);
    world.entities.get_mut(&crew[0]).ok_or("worker absent")?.hp = SimScalar::ZERO;
    step(&mut world, Vec::new());
    assert_eq!(view_of(&world, HOME).rallies, []);
    Ok(())
}

/// Plan `2026-11-24-owner-answers-cliff-and-vision` P-11 (D-4): `PlayerView::revealed` lists a
/// concealed enemy that is attack-revealed to the viewer and stands in a cell the viewer
/// detects but does not see, for as long as the reveal lasts. On a map whose columns from 16
/// stand a cliff level up, a cloaked enemy air unit hovers over the plateau inside the detection
/// radius of the viewer's detector structure below it, which cannot see the plateau.
#[test]
fn revealed_lists_an_attack_revealed_detected_attacker() -> TestResult {
    let mut map = GameMap::new(32, 32, MapCell::default_ground(CliffLevel(0)))?;
    for y in 0..32 {
        for x in 16..32 {
            map.cell_mut(x, y)?.cliff_level = CliffLevel(1);
        }
    }
    let mut world = sim_fixtures::world(map, 0x0B5);
    let detector_arch = world
        .catalog
        .archetypes()
        .find(|arch| arch.is_detector() && matches!(arch.shape, ShapeKind::BuildingDome { .. }))
        .cloned()
        .ok_or("a shipped detector structure")?;
    // Power is `power_tests.rs`' subject: the detector works without a power field (plan
    // `2026-12-02-morphs-larva-warpin-power` D-12).
    world
        .catalog
        .get_mut(detector_arch.unit_type_id)?
        .capabilities
        .power_user = None;
    let ShapeKind::BuildingDome { footprint_w, .. } = detector_arch.shape else {
        return Err("a structure has a dome".into());
    };
    let flyer_arch = world
        .catalog
        .archetypes()
        .find(|arch| {
            arch.default_locomotion.mover_type == sim_types::MoverType::Air
                && arch.default_locomotion.max_speed > SimScalar::ZERO
                && !arch.is_detector()
        })
        .cloned()
        .ok_or("a shipped air unit")?;
    let detector = world.spawn_structure(
        detector_arch.unit_type_id,
        HOME,
        16 - u32::from(footprint_w),
        15,
    )?;
    let at = SimVec2::new(
        SimScalar::from_num(17.5),
        world.entities[&detector].position.y,
    );
    let flyer = world.spawn_unit(flyer_arch.unit_type_id, PlayerId(1), at)?;
    let reveal_ticks = 5;
    {
        let entity = world.entities.get_mut(&flyer).ok_or("spawned")?;
        entity.is_cloaked = true;
        entity
            .issue_order(UnitOrder::HoldPosition, false)
            .map_err(|error| format!("{error:?}"))?;
        entity.attack_reveal_ticks[PlayerSlot::ALL[0]] = reveal_ticks;
    }
    let cell = world.map.world_to_cell(at)?;
    for _ in 1..reveal_ticks {
        step(&mut world, Vec::new());
        let vision = &world.vision_maps[PlayerSlot::ALL[0]];
        assert!(vision.is_detected(cell.0, cell.1), "detected");
        assert_ne!(
            vision.visibility_at(cell.0, cell.1),
            VisibilityState::Visible,
            "not seen"
        );
        assert!(world.entities[&flyer].is_attack_revealed_to(HOME));
        assert!(
            view_of(&world, HOME).revealed.contains(&flyer),
            "listed during the reveal"
        );
    }
    step(&mut world, Vec::new());
    assert!(!world.entities[&flyer].is_attack_revealed_to(HOME));
    assert!(
        !view_of(&world, HOME).revealed.contains(&flyer),
        "not listed once the reveal ends"
    );
    Ok(())
}

/// A 32x32 world whose cells with x >= 16 stand one cliff level up (no ramp), with a ranged
/// ground attacker of [`HOME`] on the plateau's edge ordered to attack a tough unit of [`AWAY`]
/// holding below it (so it does not walk out of reach), which cannot see it (plan `2026-11-24-attacker-snapshot`). The attacker strikes
/// more often than the catalog's snapshot cap (plan Amendment 1), counting its greatest random
/// delay, so each strike refreshes the image before the cap ends it.
fn hidden_attacker_world() -> Result<(SimWorld, EntityId), Box<dyn Error>> {
    let mut map = GameMap::new(32, 32, MapCell::default_ground(CliffLevel(0)))?;
    for y in 0..32 {
        for x in 16..32 {
            map.cell_mut(x, y)?.cliff_level = CliffLevel(1);
        }
    }
    let mut world = SimWorld::with_catalogs(map, 0x183, units()?, UpgradeCatalog::default())?;
    let cap = world
        .catalog
        .attack_snapshot_cap()
        .ok_or("the shipped catalog authors a snapshot cap")?;
    let cap = SimScalar::from_num(cap.get());
    let kind = world
        .catalog
        .archetypes()
        .filter(|arch| {
            matches!(arch.shape, ShapeKind::UnitSphere)
                && arch.default_locomotion.mover_type == sim_types::MoverType::Ground
        })
        .find(|arch| {
            arch.weapon_against(sim_types::MoverType::Ground, None)
                .is_some_and(|w| {
                    w.attack_visibility == sim_types::AttackVisibility::Snapshot
                        && w.max_range >= SimScalar::from_i32(4)
                        && SimScalar::from_i32(i32::from(w.period_ticks)) + w.random_delay_max < cap
                })
        })
        .ok_or("a ranged Snapshot attacker")?
        .unit_type_id;
    let at = |x: f64| SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(16.5));
    let attacker = world.spawn_unit(kind, HOME, at(16.5))?;
    let victim = world.spawn_unit(kind, AWAY, at(13.5))?;
    let entity = world.entities.get_mut(&victim).ok_or("spawned")?;
    entity.max_hp = SimScalar::from_i32(100_000);
    entity.hp = entity.max_hp;
    step(
        &mut world,
        vec![
            command(HOME, vec![attacker], UnitOrder::attack(victim)),
            command(AWAY, vec![victim], UnitOrder::HoldPosition),
        ],
    );
    Ok((world, attacker))
}

/// Plan `2026-11-24-attacker-snapshot` P-2: only the struck player's view lists the attacker's
/// snapshot; and a warmed view refills its snapshot list in place while it is held.
#[test]
fn only_the_struck_players_view_lists_a_snapshot_and_refills_it_in_place() -> TestResult {
    let (mut world, attacker) = hidden_attacker_world()?;
    until(&mut world, 400, |w| {
        !view_of(w, AWAY).attack_snapshots.is_empty()
    })?;
    let away = view_of(&world, AWAY);
    assert_eq!(
        away.attack_snapshots
            .iter()
            .map(|entry| entry.entity)
            .collect::<Vec<_>>(),
        [attacker]
    );
    assert!(!away.attack_revealed.contains(&attacker));
    assert!(!away.revealed.contains(&attacker));
    for other in [HOME, PlayerId(2), PlayerId(9)] {
        assert!(
            view_of(&world, other).attack_snapshots.is_empty(),
            "{other:?}"
        );
    }
    let mut view = PlayerView::default();
    world.write_player_view(AWAY, &mut view);
    let warmed = (
        view.attack_snapshots.capacity(),
        view.attack_snapshots.as_ptr() as usize,
    );
    for _ in 0..200 {
        step(&mut world, Vec::new());
        world.write_player_view(AWAY, &mut view);
        assert_eq!(view.attack_snapshots.len(), 1, "held");
        assert_eq!(
            (
                view.attack_snapshots.capacity(),
                view.attack_snapshots.as_ptr() as usize
            ),
            warmed,
            "tick {}",
            world.current_tick
        );
    }
    Ok(())
}

/// Plan `2026-11-25-rallies` D-7 (WP2): the view publishes one entry per route with its slot,
/// sorted by slot: a structure with a worker slot and an army slot, the worker slot filled by
/// its auto-rally and the army slot by a right click on the ground, shows both, each at its
/// own point.
#[test]
fn the_view_publishes_each_rally_routes_slot() -> TestResult {
    use sim_types::{RallyTarget, RallyUsers, ResourceKind};
    let field = ResourceNode {
        pos: SimVec2::new(SimScalar::from_num(12.5), SimScalar::from_num(12.5)),
        kind: ResourceKind::Mineral,
        remaining: 1500,
        cell: (12, 12),
        placed: None,
    };
    let map = GameMap::from_cells(
        32,
        32,
        vec![MapCell::default_ground(CliffLevel(0)); 32 * 32],
        vec![field],
        vec![],
    )?;
    let mut world = SimWorld::with_catalogs(map, 7, units()?, UpgradeCatalog::default())?;
    let hall = world
        .catalog
        .archetypes()
        .find(|arch| {
            arch.capabilities.auto_rally.is_some()
                && arch.rally.as_ref().is_some_and(|rally| {
                    rally
                        .slots
                        .iter()
                        .any(|slot| slot.used_by == RallyUsers::Workers)
                })
        })
        .ok_or("no auto-rallying structure with a worker slot")?;
    let (hall_type, worker_slot) = (
        hall.unit_type_id,
        hall.capabilities
            .auto_rally
            .map(|auto| auto.slot)
            .ok_or("auto")?,
    );
    let hall = world.spawn_structure(hall_type, HOME, 4, 10)?;
    let ground = SimVec2::new(SimScalar::from_num(20.5), SimScalar::from_num(26.5));
    step(
        &mut world,
        vec![command(
            HOME,
            vec![hall],
            UnitOrder::SetRally {
                target: RallyTarget::Point(ground),
                slot: None,
            },
        )],
    );
    let routes = world.entities[&hall].rallies.clone();
    assert_eq!(routes.len(), 2, "{routes:?}");
    let army_slot = routes
        .iter()
        .map(|route| route.slot)
        .find(|&slot| slot != worker_slot)
        .ok_or("no army route")?;
    let view = view_of(&world, HOME);
    let published: Vec<(EntityId, u8, [f32; 2])> = view
        .rallies
        .iter()
        .map(|rally| (rally.entity, rally.slot, rally.point))
        .collect();
    let mut expected = vec![
        (
            hall,
            worker_slot,
            world.map.resources()[0].pos.to_f32_array(),
        ),
        (hall, army_slot, ground.to_f32_array()),
    ];
    expected.sort_by_key(|&(_, slot, _)| slot);
    assert_eq!(published, expected);
    Ok(())
}

/// Plan `2026-11-25-rallies` D-7 (WP3): the view publishes one entry per waypoint that resolves,
/// with its index in the route; a waypoint on a unit that is gone is left out and the others
/// keep their indices.
#[test]
fn the_view_publishes_each_resolvable_waypoint_with_its_index() -> TestResult {
    use sim_types::RallyTarget;
    let mut world = skirmish()?;
    let (home, _) = base_of(&world, HOME)?;
    let crew = builders(&world, HOME);
    let (first, last) = (
        SimVec2::new(SimScalar::from_num(20.5), SimScalar::from_num(20.5)),
        SimVec2::new(SimScalar::from_num(24.5), SimScalar::from_num(20.5)),
    );
    let order = |target, queue| PlayerCommand {
        queue,
        ..command(HOME, vec![home], UnitOrder::SetRally { target, slot: None })
    };
    step(
        &mut world,
        vec![
            order(RallyTarget::Point(first), false),
            order(RallyTarget::Unit(crew[0]), true),
            order(RallyTarget::Point(last), true),
        ],
    );
    let slot = world.entities[&home].rallies[0].slot;
    let entries = |world: &SimWorld| -> Vec<(u8, u8, [f32; 2])> {
        view_of(world, HOME)
            .rallies
            .iter()
            .filter(|rally| rally.entity == home)
            .map(|rally| (rally.slot, rally.index, rally.point))
            .collect()
    };
    let crew_at = world.entities[&crew[0]].position.to_f32_array();
    assert_eq!(
        entries(&world),
        [
            (slot, 0, first.to_f32_array()),
            (slot, 1, crew_at),
            (slot, 2, last.to_f32_array())
        ]
    );
    world.entities.get_mut(&crew[0]).ok_or("worker absent")?.hp = SimScalar::ZERO;
    step(&mut world, Vec::new());
    assert_eq!(
        entries(&world),
        [
            (slot, 0, first.to_f32_array()),
            (slot, 2, last.to_f32_array())
        ]
    );
    Ok(())
}

/// Plan `2026-11-25-rallies` D-6, P-5 (WP4): a rally waypoint on an enemy unit is published only
/// while the viewer is shown that unit. An enemy beside the viewer's base, in its sight, is
/// published at its position; one at the far side of the map, under the fog, is left out, and
/// the route keeps it.
#[test]
fn an_unseen_enemy_waypoint_is_not_published() -> TestResult {
    use sim_types::RallyTarget;
    let mut world = skirmish()?;
    let (home, _) = base_of(&world, HOME)?;
    let (away, _) = base_of(&world, AWAY)?;
    let soldier = world
        .catalog
        .archetypes()
        .find(|arch| {
            !matches!(arch.shape, ShapeKind::BuildingDome { .. })
                && arch.default_locomotion.mover_type == sim_types::MoverType::Ground
                && arch.capabilities.harvester.is_none()
                && arch.weapon.is_some()
        })
        .ok_or("no ground soldier")?
        .unit_type_id;
    let near =
        world.entities[&home].position + SimVec2::new(SimScalar::from_i32(5), SimScalar::ZERO);
    let seen = world.spawn_unit(soldier, AWAY, near)?;
    let far =
        world.entities[&away].position + SimVec2::new(SimScalar::from_i32(5), SimScalar::ZERO);
    let unseen = world.spawn_unit(soldier, AWAY, far)?;
    let order = |target, queue| PlayerCommand {
        queue,
        ..command(HOME, vec![home], UnitOrder::SetRally { target, slot: None })
    };
    step(
        &mut world,
        vec![
            order(RallyTarget::Unit(seen), false),
            order(RallyTarget::Unit(unseen), true),
        ],
    );
    let route = &world.entities[&home].rallies;
    assert_eq!(
        route[0].waypoints,
        [RallyTarget::Unit(seen), RallyTarget::Unit(unseen)]
    );
    let published: Vec<(u8, [f32; 2])> = view_of(&world, HOME)
        .rallies
        .iter()
        .filter(|rally| rally.entity == home)
        .map(|rally| (rally.index, rally.point))
        .collect();
    assert_eq!(
        published,
        [(0, world.entities[&seen].position.to_f32_array())]
    );
    Ok(())
}

// --- B-249: order paths (plan `2026-12-02-small-fixes-round` N-4) -------------------------------

/// A 64 × 64 flat world on the shipped catalogs, with `slug` units: a home unit at (10, 10)
/// holding nothing, an away unit beside it at (14, 10) holding position, and an away unit far
/// off at (55, 55), in the home player's fog. Steps one tick, so both players' vision is up.
fn order_bench(slug: &str) -> Result<(SimWorld, [EntityId; 3]), Box<dyn Error>> {
    let map = GameMap::new(64, 64, MapCell::default_ground(CliffLevel(0)))?;
    let mut world = sim_fixtures::world(map, 0x0249);
    let kind = type_of(&world, slug)?;
    let at = |x: i32, y: i32| SimVec2::new(SimScalar::from_i32(x), SimScalar::from_i32(y));
    let home = world.spawn_unit(kind, HOME, at(10, 10))?;
    let near = world.spawn_unit(kind, AWAY, at(14, 10))?;
    let far = world.spawn_unit(kind, AWAY, at(55, 55))?;
    for id in [near, far] {
        world
            .entities
            .get_mut(&id)
            .ok_or("spawned")?
            .issue_order(UnitOrder::HoldPosition, false)?;
    }
    idle(&mut world, 1);
    Ok((world, [home, near, far]))
}

#[test]
fn the_viewers_queued_orders_are_published_and_a_fogged_target_is_not() -> TestResult {
    let (mut world, [home, near, far]) = order_bench("pulse_bot")?;
    let (cx, cy) = world.map.world_to_cell(world.entities[&far].position)?;
    assert_ne!(
        view_of(&world, HOME).visibility[(cy * 64 + cx) as usize],
        VisibilityState::Visible,
        "the far unit is in the home player's fog"
    );
    let point = |x: i32, y: i32| SimVec2::new(SimScalar::from_i32(x), SimScalar::from_i32(y));
    let queued = |order| PlayerCommand {
        queue: true,
        ..command(HOME, vec![home], order)
    };
    step(
        &mut world,
        vec![
            command(
                HOME,
                vec![home],
                UnitOrder::Move {
                    target: point(6, 20),
                },
            ),
            queued(UnitOrder::AttackMove {
                target: point(20, 20),
            }),
            queued(UnitOrder::attack(near)),
        ],
    );
    // A queued attack on a unit the player no longer sees: placed as setup, as if the target had
    // walked into the fog after the order.
    world
        .entities
        .get_mut(&home)
        .ok_or("home unit")?
        .issue_order(UnitOrder::attack(far), true)?;
    // The other player's unit has an order of its own.
    world
        .entities
        .get_mut(&near)
        .ok_or("near unit")?
        .issue_order(
            UnitOrder::Move {
                target: point(30, 10),
            },
            true,
        )?;
    let view = view_of(&world, HOME);
    let near_at = world.entities[&near].position.to_f32_array();
    let listed: Vec<_> = view
        .order_paths
        .iter()
        .map(|path| (path.entity, path.index, path.kind, path.point))
        .collect();
    assert_eq!(
        listed,
        [
            (home, 0, OrderPathKind::Move, [6.0, 20.0]),
            (home, 1, OrderPathKind::Attack, [20.0, 20.0]),
            (home, 2, OrderPathKind::Attack, near_at),
        ],
        "the move, the attack-move and the attack on a seen enemy; the fogged one is left out"
    );
    let theirs = view_of(&world, AWAY);
    assert!(
        theirs.order_paths.iter().all(|path| path.entity != home),
        "another player's units are never listed"
    );
    assert!(
        view.order_paths.iter().all(|path| path.entity == home),
        "only the viewer's own"
    );
    Ok(())
}

/// Q0289: a unit on an attack-move that fights an enemy it met lists the attack-move alone, with
/// its place in the queue; the enemy it chose itself is no order of the player's.
#[test]
fn a_target_the_unit_found_itself_is_not_listed() -> TestResult {
    let (mut world, [home, near, _]) = order_bench("pulse_bot")?;
    let target = SimVec2::new(SimScalar::from_i32(30), SimScalar::from_i32(10));
    step(
        &mut world,
        vec![command(HOME, vec![home], UnitOrder::AttackMove { target })],
    );
    for _ in 0..200 {
        if matches!(
            world.entities[&home].order_queue.front(),
            Some(UnitOrder::AttackTarget { target, origin: AttackOrigin::Acquired })
                if *target == near
        ) {
            let listed: Vec<_> = view_of(&world, HOME)
                .order_paths
                .iter()
                .map(|path| (path.entity, path.index, path.kind, path.point))
                .collect();
            assert_eq!(
                listed,
                [(home, 1, OrderPathKind::Attack, target.to_f32_array())]
            );
            return Ok(());
        }
        step(&mut world, Vec::new());
    }
    Err("the unit never engaged the enemy on its way".into())
}

/// Plan `2026-12-03-harvest-yields-to-queued-orders` P-12 (D-6, B-284): a worker harvesting a
/// field with a queued `Move` lists the field (index 0) and the point (index 1) while it mines;
/// in the view written after its delivery's tick only the point is listed, at index 0.
#[test]
fn a_yielded_harvest_leaves_the_order_path() -> TestResult {
    let field = (16_u32, 4_u32);
    let centre = |v: u32| SimScalar::from_num(v) + SimScalar::HALF;
    let map = GameMap::from_cells(
        40,
        40,
        vec![MapCell::default_ground(CliffLevel(0)); 1600],
        vec![ResourceNode {
            pos: SimVec2::new(centre(field.0), centre(field.1)),
            kind: ResourceKind::Mineral,
            remaining: 1_000,
            cell: field,
            placed: None,
        }],
        Vec::new(),
    )?;
    let mut world = sim_fixtures::try_world(map, 0x0284)?;
    let find = |test: &dyn Fn(&UnitArchetype) -> bool, what: &'static str| {
        world
            .catalog
            .archetypes()
            .find(|a| test(a))
            .map(|a| a.unit_type_id)
            .ok_or(what)
    };
    let worker_type = find(&|a| a.capabilities.harvester.is_some(), "a harvester")?;
    let hall = find(
        &|a| a.is_resource_dropoff && a.requires_structures.is_empty(),
        "a depot",
    )?;
    world.spawn_structure(hall, HOME, 2, 2)?;
    let at = |x: i32, y: i32| SimVec2::new(SimScalar::from_i32(x), SimScalar::from_i32(y));
    let worker = world.spawn_unit(worker_type, HOME, at(10, 14))?;
    let target = ResourceNodeId(0);
    step(
        &mut world,
        vec![
            command(HOME, vec![worker], UnitOrder::Harvest { target }),
            PlayerCommand {
                queue: true,
                ..command(HOME, vec![worker], UnitOrder::Move { target: at(30, 30) })
            },
        ],
    );
    let listed = |world: &SimWorld| -> Vec<(u8, OrderPathKind, [f32; 2])> {
        view_of(world, HOME)
            .order_paths
            .iter()
            .filter(|path| path.entity == worker)
            .map(|path| (path.index, path.kind, path.point))
            .collect()
    };
    let point = [30.0, 30.0];
    let mut carried = false;
    for _ in 0..2_000 {
        let paths = listed(&world);
        assert_eq!(paths.len(), 2, "tick {}: {paths:?}", world.current_tick);
        assert_eq!(paths[0].0, 0);
        assert_eq!(paths[1], (1, OrderPathKind::Move, point));
        step(&mut world, Vec::new());
        assert_eq!(world.diagnostics(), []);
        let carrying = world.entities[&worker].cargo.is_some();
        if carried && !carrying {
            assert_eq!(listed(&world), [(0, OrderPathKind::Move, point)]);
            return Ok(());
        }
        carried = carrying;
    }
    Err("the worker never delivered".into())
}
