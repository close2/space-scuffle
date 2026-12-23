//! An explicit attack on a target no route brings within reach (plan
//! `2026-12-11-unreachable-attack-target` §7, P-1 to P-5, P-7, P-8; bug B-360).
//!
//! # Responsibility
//! Proves, through `PlayerCommand` on the shipped catalogs, that a player's attack on a unit
//! walled in by cliffs walks to the nearest reachable point and ends there, as a move order to
//! an unreachable point does (sanctioned rule S-4): every shipped mobile ground attacker that may
//! strike the walled unit either reaches it with its weapon or reports the walk and ends its
//! order inside the reachable point's cell (P-1, with D-2 as restated by the plan's Amendment 1),
//! within one re-route cooldown of entering that cell and without a strike (P-2). It also proves
//! that the walk yields to a route that opens on the way (P-3), that automatic chases still give
//! the target up as before (P-4), that the walk is independent of the movement order (P-5), that
//! a unit on Hold Position never chases (P-7), and that a crowd sharing one reachable point ends
//! every order (P-8).
//!
//! # How it fits
//! The rule is `walk_to_reachable` in `movement/locomotion.rs`, the explicit-origin arm of the
//! chase's re-route. Rows are chosen by capability from the loaded catalog (a ground mover with
//! a weapon whose target flags meet the walled unit's attributes), and named ones by their
//! `sc2_inspiration` analogue, never by slug (charter §3.3).
//!
//! # Invariants
//! No step raises a diagnostic. Every field is the plan's §3.1 field: a closed ring of cliff
//! cells (11..=15)² round the open cells (12..=14)², with the walled unit at (13.5, 13.5).

use sim_core::catalog::RuntimeCatalogs;
use sim_core::movement::RouteOutcomeKind;
use sim_core::{SimWorld, UnitArchetype};
use sim_map::{CellFlags, CliffLevel, GameMap, MapCell};
use sim_types::{
    AttackOrigin, CombatEventVisual, EntityId, MoverType, PlayerCommand, PlayerId, RenderSnapshot,
    ShapeKind, SimScalar, SimVec2, StrikeEnds, Tick, TickBundle, UnitOrder, UnitTypeId,
};
use std::error::Error;

type TestResult = Result<(), Box<dyn Error>>;

/// The walled unit's owner.
const ME: PlayerId = PlayerId(0);
/// The attackers' owner.
const FOE: PlayerId = PlayerId(1);
/// The map's side, in cells.
const SIDE: u32 = 48;
/// The chase's stall rule ends a chase that makes no progress for ten seconds of 25 ticks
/// (`movement::tuning::STALL_ABANDON_TICKS`, crate-private).
const STALL_ABANDON_TICKS: u32 = 250;
/// A chase re-routes at most once per this many updates (`movement::tuning::REPATH_COOLDOWN_TICKS`,
/// crate-private); a unit standing in the reachable cell re-routes within it (plan D-2).
const REPATH_COOLDOWN_TICKS: u32 = 12;
/// The life every unit of a scenario is given, so no strike ends a scenario by a death.
const DURABLE_LIFE: i32 = 100_000;

/// The point (`x`, `y`), world units.
fn at(x: f64, y: f64) -> SimVec2 {
    SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(y))
}

/// The cell holding `point`: the floor of each world coordinate, in whole cells.
fn cell_of(point: SimVec2) -> (i64, i64) {
    let one = SimScalar::ONE.raw();
    (point.x.raw().div_euclid(one), point.y.raw().div_euclid(one))
}

/// The squared distance between `a` and `b`, in raw fixed-point units squared.
fn distance_squared(a: SimVec2, b: SimVec2) -> i128 {
    let dx = i128::from(a.x.raw()) - i128::from(b.x.raw());
    let dy = i128::from(a.y.raw()) - i128::from(b.y.raw());
    dx * dx + dy * dy
}

/// The `sc2_inspiration` analogue's name, without its parenthesised note.
fn analogue(archetype: &UnitArchetype) -> &str {
    archetype
        .sc2_analogue()
        .and_then(|analogue| analogue.split(" (").next())
        .unwrap_or_default()
}

/// The first row whose analogue is `name`.
fn named(catalogs: &RuntimeCatalogs, name: &str) -> Result<UnitTypeId, Box<dyn Error>> {
    Ok(catalogs
        .units
        .archetypes()
        .find(|row| analogue(row) == name)
        .ok_or_else(|| format!("the shipped catalog has a {name} analogue"))?
        .unit_type_id)
}

/// Whether `row` is a structure row.
fn is_structure(row: &UnitArchetype) -> bool {
    matches!(row.shape, ShapeKind::BuildingDome { .. })
}

/// The walled unit's row: the Zergling analogue, as in the plan's §3.1 probe.
fn walled_row(catalogs: &RuntimeCatalogs) -> Result<UnitTypeId, Box<dyn Error>> {
    named(catalogs, "Zergling")
}

/// Every mobile ground row whose ground weapon in its default stance may strike `target` by its
/// attributes (P-1's rows).
fn ground_attackers(catalogs: &RuntimeCatalogs, target: &UnitArchetype) -> Vec<UnitTypeId> {
    catalogs
        .units
        .archetypes()
        .filter(|row| !is_structure(row))
        .filter(|row| row.default_locomotion.mover_type == MoverType::Ground)
        .filter(|row| row.default_locomotion.max_speed > SimScalar::ZERO)
        .filter(|row| {
            row.weapon_against(MoverType::Ground, None)
                .is_some_and(|weapon| weapon.target_flags.intersects(target.attributes))
        })
        .map(|row| row.unit_type_id)
        .collect()
}

/// Whether `row`'s weapon against the ground is melee.
fn is_melee(catalogs: &RuntimeCatalogs, row: UnitTypeId) -> bool {
    catalogs.units.get(row).is_ok_and(|arch| {
        arch.weapon_against(MoverType::Ground, None)
            .is_some_and(|weapon| weapon.melee)
    })
}

/// Whether cell (`x`, `y`) belongs to the plan's §3.1 ring of cliff cells.
fn ring(x: u32, y: u32) -> bool {
    (11..=15).contains(&x)
        && (11..=15).contains(&y)
        && !((12..=14).contains(&x) && (12..=14).contains(&y))
}

/// The nearest reachable point south of the ring for an attacker coming from the south: the
/// centre of the open cell (13, 10) next to the ring's south wall (plan §3.1).
fn south_point() -> SimVec2 {
    at(13.5, 10.5)
}

/// A [`SIDE`]-cell world whose cells for which `wall` holds are cliffs, under movement order
/// rotation `rotation`, with an armless anchor structure of the Hatchery analogue for each side
/// in far corners so neither side is defeated, and the walled unit of [`walled_row`] owned by
/// [`ME`] at (13.5, 13.5) on Hold Position. Returns the world and the walled unit.
fn field(
    catalogs: &RuntimeCatalogs,
    rotation: u32,
    wall: impl Fn(u32, u32) -> bool,
) -> Result<(SimWorld, EntityId), Box<dyn Error>> {
    let mut map = GameMap::new(SIDE, SIDE, MapCell::default_ground(CliffLevel(1)))?;
    for y in 0..SIDE {
        for x in 0..SIDE {
            if wall(x, y) {
                map.cell_mut(x, y)?.flags = CellFlags::UNPASSABLE_CLIFF;
            }
        }
    }
    let anchor = named(catalogs, "Hatchery")?;
    let walled_kind = walled_row(catalogs)?;
    let catalogs = catalogs.clone();
    let mut world = SimWorld::with_catalogs(map, 0xB3_60, catalogs.units, catalogs.upgrades)?;
    world.set_movement_order_rotation(rotation);
    world.spawn_structure(anchor, ME, 40, 40)?;
    world.spawn_structure(anchor, FOE, 40, 1)?;
    let walled = world.spawn_unit(walled_kind, ME, at(13.5, 13.5))?;
    step(&mut world, order(ME, vec![walled], UnitOrder::HoldPosition))?;
    Ok((world, walled))
}

/// Gives every unit of `world` [`DURABLE_LIFE`].
fn make_durable(world: &mut SimWorld) {
    for unit in world.entities.values_mut() {
        unit.hp = SimScalar::from_num(DURABLE_LIFE);
        unit.max_hp = unit.hp;
    }
}

/// One update with `commands`; fails on any diagnostic.
fn step(
    world: &mut SimWorld,
    commands: Vec<PlayerCommand>,
) -> Result<RenderSnapshot, Box<dyn Error>> {
    let snapshot = world.step(&TickBundle {
        tick: Tick(world.current_tick + 1),
        commands,
        state_checksum: None,
    });
    if !world.diagnostics().is_empty() {
        return Err(format!("diagnostics: {:?}", world.diagnostics()).into());
    }
    Ok(snapshot)
}

/// `player`'s non-queued `order` for `entities`.
fn order(player: PlayerId, entities: Vec<EntityId>, order: UnitOrder) -> Vec<PlayerCommand> {
    vec![PlayerCommand {
        player_id: player,
        entities,
        order,
        queue: false,
    }]
}

/// An explicit attack on `target`.
fn attack(target: EntityId) -> UnitOrder {
    UnitOrder::AttackTarget {
        target,
        origin: AttackOrigin::Explicit,
    }
}

/// Whether `snapshot` holds a strike of `attacker` on `target`: an event whose ends name both,
/// or a splash of `attacker`'s archetype `kind` (a Baneling analogue's burst names no ends; each
/// scenario holds one unit of that archetype).
fn struck(
    snapshot: &RenderSnapshot,
    kind: UnitTypeId,
    attacker: EntityId,
    target: EntityId,
) -> bool {
    let wanted = Some(StrikeEnds { attacker, target });
    snapshot.combat_events.iter().any(|event| match event {
        CombatEventVisual::HitscanTracer { ends, .. }
        | CombatEventVisual::ProjectileVisual { ends, .. }
        | CombatEventVisual::BeamVisual { ends, .. }
        | CombatEventVisual::MeleeSlashVisual { ends, .. } => *ends == wanted,
        CombatEventVisual::SplashVisual { source, .. } => source.unit_type == kind,
        _ => false,
    })
}

/// The route outcomes of `world`'s last update for `entity`.
fn outcomes_of(world: &SimWorld, entity: EntityId) -> impl Iterator<Item = RouteOutcomeKind> + '_ {
    world
        .route_outcomes()
        .iter()
        .filter(move |outcome| outcome.entity == entity)
        .map(|outcome| outcome.kind)
}

/// Whether `entity`'s queue still holds the explicit attack on `target`.
fn holds_attack(world: &SimWorld, entity: EntityId, target: EntityId) -> bool {
    world
        .entities
        .get(&entity)
        .is_some_and(|unit| unit.order_queue.contains(&attack(target)))
}

/// What became of one explicit attack on the walled unit.
#[derive(Debug, Default)]
struct Walk {
    /// The first reachable point a `Retargeted` outcome reported.
    reachable: Option<SimVec2>,
    /// The update at which the attacker first struck the walled unit.
    struck: Option<u32>,
    /// The first update at which the attacker stood inside the cell of `reachable`.
    entered: Option<u32>,
    /// The update at which the explicit attack left the queue, and the attacker's position then.
    ended: Option<(u32, SimVec2)>,
    /// Whether `PursuitAbandoned` was reported at the update the order ended.
    abandoned: bool,
    /// Whether the queue was empty when the order ended.
    queue_empty: bool,
}

/// Starts an attacker of `row` at (13.5, 7.5), south of the ring, gives it one update to see the
/// walled unit, orders it to attack, and follows the order for up to [`STALL_ABANDON_TICKS`]
/// updates, until it ends.
fn walk_scenario(catalogs: &RuntimeCatalogs, row: UnitTypeId) -> Result<Walk, Box<dyn Error>> {
    let (mut world, walled) = field(catalogs, 0, ring)?;
    let attacker = world.spawn_unit(row, FOE, at(13.5, 7.5))?;
    make_durable(&mut world);
    step(&mut world, Vec::new())?;
    let mut walk = Walk::default();
    for update in 0..STALL_ABANDON_TICKS {
        let commands = if update == 0 {
            order(FOE, vec![attacker], attack(walled))
        } else {
            Vec::new()
        };
        let snapshot = step(&mut world, commands)?;
        if struck(&snapshot, row, attacker, walled) {
            walk.struck.get_or_insert(update);
            return Ok(walk);
        }
        let mut abandoned = false;
        for kind in outcomes_of(&world, attacker) {
            match kind {
                RouteOutcomeKind::Retargeted { reachable, .. } => {
                    walk.reachable.get_or_insert(reachable);
                }
                RouteOutcomeKind::PursuitAbandoned { .. } => abandoned = true,
                _ => {}
            }
        }
        let unit = world.entities.get(&attacker).ok_or("the attacker")?;
        if walk
            .reachable
            .is_some_and(|point| cell_of(unit.position) == cell_of(point))
        {
            walk.entered.get_or_insert(update);
        }
        if !holds_attack(&world, attacker, walled) {
            walk.ended = Some((update, unit.position));
            walk.abandoned = abandoned;
            walk.queue_empty = unit.order_queue.is_empty();
            return Ok(walk);
        }
    }
    Ok(walk)
}

/// A P-1 row, its slug for messages, and its walk.
type RowWalk = (UnitTypeId, String, Walk);

/// The P-1 rows and each one's walk.
fn every_walk(catalogs: &RuntimeCatalogs) -> Result<Vec<RowWalk>, Box<dyn Error>> {
    let walled = catalogs.units.get(walled_row(catalogs)?)?;
    let rows = ground_attackers(catalogs, walled);
    assert!(
        rows.iter().filter(|&&row| is_melee(catalogs, row)).count() >= 2,
        "the catalog has melee rows whose band cannot reach across the ring"
    );
    rows.into_iter()
        .map(|row| {
            let slug = catalogs.units.get(row)?.slug.clone();
            Ok((row, slug, walk_scenario(catalogs, row)?))
        })
        .collect()
}

/// P-1 (R-1, with D-2 as restated by Amendment 1): every mobile ground attacker that may strike
/// the walled unit either strikes it across the cliff (its band reaches from a route) or
/// reports `Retargeted` to the nearest reachable point south of the ring (for its own radius:
/// (13.5, 10.5) for the Zergling analogue, a cell further south for the widest bodies) and ends
/// its order with the attacker inside that point's cell. A melee attacker can never reach
/// across the ring, so it always walks.
#[test]
fn an_unreachable_target_is_walked_to_the_nearest_reachable_point() -> TestResult {
    let catalogs = sim_fixtures::shipped_catalogs();
    let mut failures = Vec::new();
    for (row, slug, walk) in every_walk(&catalogs)? {
        if walk.struck.is_some() && !is_melee(&catalogs, row) {
            continue;
        }
        let walked = walk.reachable.is_some_and(|point| {
            point.y < at(0.0, 11.0).y
                && walk
                    .ended
                    .is_some_and(|(_, end)| cell_of(end) == cell_of(point))
        });
        if !walked {
            failures.push(format!("{slug}: {walk:?}"));
        }
    }
    assert!(
        failures.is_empty(),
        "no walk to the point:\n{}",
        failures.join("\n")
    );
    Ok(())
}

/// P-2 (R-3): an attacker that walked to the reachable point ends its order with
/// `PursuitAbandoned`, its queue empty and no strike, within [`REPATH_COOLDOWN_TICKS`] updates
/// of first standing in the point's cell.
#[test]
fn the_attack_ends_on_arrival_without_a_strike() -> TestResult {
    let catalogs = sim_fixtures::shipped_catalogs();
    let mut failures = Vec::new();
    for (row, slug, walk) in every_walk(&catalogs)? {
        if walk.struck.is_some() && !is_melee(&catalogs, row) {
            continue;
        }
        let ended_on_arrival = match (walk.entered, walk.ended) {
            (Some(entered), Some((ended, _))) => ended - entered <= REPATH_COOLDOWN_TICKS,
            _ => false,
        };
        if walk.struck.is_some() || !walk.abandoned || !walk.queue_empty || !ended_on_arrival {
            failures.push(format!("{slug}: {walk:?}"));
        }
    }
    assert!(
        failures.is_empty(),
        "not ended on arrival:\n{}",
        failures.join("\n")
    );
    Ok(())
}

/// The smallest placed structure row whose pathing shape fills its cells, cannot cloak, needs
/// no gas node and is one cell wide in neither direction less than two, with its weapons
/// removed in `catalogs`: the gate P-3 closes the ring's gap with.
fn gate_row(catalogs: &mut RuntimeCatalogs) -> Result<(UnitTypeId, u8, u8), Box<dyn Error>> {
    let (row, width, height) = catalogs
        .units
        .archetypes()
        .filter(|row| !row.capabilities.is_gas_extractor)
        .filter(|row| !row.modes.iter().any(|mode| mode.is_cloaked))
        .filter_map(|row| match row.shape {
            ShapeKind::BuildingDome {
                footprint_w,
                footprint_h,
                shape,
            } => {
                let fills = shape
                    .box_extents()
                    .is_none_or(|(half_width, half_height, _)| {
                        half_width >= 2 * u16::from(footprint_w)
                            && half_height >= 2 * u16::from(footprint_h)
                    });
                fills.then_some((row.unit_type_id, footprint_w, footprint_h))
            }
            ShapeKind::UnitSphere => None,
        })
        .min_by_key(|&(row, width, height)| (u16::from(width) * u16::from(height), row))
        .ok_or("a placed structure row that fills its cells")?;
    let arch = catalogs.units.get_mut(row)?;
    arch.weapon = None;
    arch.ground_weapon = None;
    arch.air_weapon = None;
    Ok((row, width, height))
}

/// P-3 (R-2): the ring's east wall has a gap that a structure of the walled unit's owner closes.
/// While the attacker walks to the nearest reachable point south of the ring, the structure is
/// destroyed (its life set to zero; the world's reap removes it). The chase's next re-route
/// finds the target through the gap, and the attacker strikes it before the stall rule could end
/// the chase.
#[test]
fn a_route_that_opens_on_the_way_is_taken() -> TestResult {
    let mut catalogs = sim_fixtures::shipped_catalogs();
    let (gate, width, height) = gate_row(&mut catalogs)?;
    // The gate's cells start at the ring's east wall (x = 15) and cover the wall from y = 12.
    let (gate_x, gate_y) = (15, 12);
    let in_gate = |x: u32, y: u32| {
        (gate_x..gate_x + u32::from(width)).contains(&x)
            && (gate_y..gate_y + u32::from(height)).contains(&y)
    };
    assert!(height <= 3, "the gate fits the east wall's open span");
    let (mut world, walled) = field(&catalogs, 0, |x, y| ring(x, y) && !in_gate(x, y))?;
    let structure = world.spawn_structure(gate, ME, gate_x, gate_y)?;
    let ling = walled_row(&catalogs)?;
    let attacker = world.spawn_unit(ling, FOE, at(13.5, 7.5))?;
    make_durable(&mut world);
    step(&mut world, Vec::new())?;
    step(&mut world, order(FOE, vec![attacker], attack(walled)))?;
    assert!(
        outcomes_of(&world, attacker).any(|kind| matches!(
            kind,
            RouteOutcomeKind::Retargeted { reachable, .. } if reachable == south_point()
        )),
        "premise: the closed gate leaves only the walk south of the ring"
    );
    step(&mut world, Vec::new())?;
    world.entities.get_mut(&structure).ok_or("the gate")?.hp = SimScalar::ZERO;
    let mut snapshot = step(&mut world, Vec::new())?;
    assert!(
        !world.entities.contains_key(&structure),
        "the reap removes the destroyed gate"
    );
    for _ in 0..STALL_ABANDON_TICKS {
        if struck(&snapshot, ling, attacker, walled) {
            return Ok(());
        }
        assert!(
            holds_attack(&world, attacker, walled),
            "the attack is kept until the strike"
        );
        snapshot = step(&mut world, Vec::new())?;
    }
    Err("the attacker strikes through the opened gap before the stall rule".into())
}

/// P-4's scenario: an attacker of the Zergling analogue at (13.5, 7.5) attack-moves north past
/// the ring to (13.5, 20.5); the updates (counted from the order) at which it reports
/// `PursuitAbandoned` within [`STALL_ABANDON_TICKS`], whether it ever reported `Retargeted`, and
/// where it ended.
fn acquired_give_ups(
    catalogs: &RuntimeCatalogs,
) -> Result<(Vec<u32>, bool, SimVec2), Box<dyn Error>> {
    let (mut world, _) = field(catalogs, 0, ring)?;
    let attacker = world.spawn_unit(walled_row(catalogs)?, FOE, at(13.5, 7.5))?;
    make_durable(&mut world);
    let past = UnitOrder::AttackMove {
        target: at(13.5, 20.5),
    };
    let mut give_ups = Vec::new();
    let mut retargeted = false;
    for update in 0..STALL_ABANDON_TICKS {
        let commands = if update == 0 {
            order(FOE, vec![attacker], past.clone())
        } else {
            Vec::new()
        };
        step(&mut world, commands)?;
        for kind in outcomes_of(&world, attacker) {
            match kind {
                RouteOutcomeKind::PursuitAbandoned { .. } => give_ups.push(update),
                RouteOutcomeKind::Retargeted { .. } => retargeted = true,
                _ => {}
            }
        }
    }
    let end = world.entities.get(&attacker).ok_or("the attacker")?;
    Ok((give_ups, retargeted, end.position))
}

/// P-4 (D-5): an automatic (`Acquired`) chase of the walled unit, by an attack-mover passing the
/// ring, is given up on the update after it began, every time, and never walks to a reachable
/// point: the attack-mover goes on past the ring.
#[test]
fn an_acquired_chase_is_still_given_up_at_once() -> TestResult {
    let catalogs = sim_fixtures::shipped_catalogs();
    let (give_ups, retargeted, end) = acquired_give_ups(&catalogs)?;
    assert!(
        !retargeted,
        "an acquired chase never walks to a reachable point"
    );
    assert!(
        !give_ups.is_empty(),
        "premise: the attack-mover acquires the walled unit"
    );
    assert!(
        (end - at(13.5, 20.5)).length() < SimScalar::HALF,
        "the attack-mover passed the ring: {end:?}, given up at {give_ups:?}"
    );
    Ok(())
}

/// P-5's scenario under movement order rotation `rotation`: three attackers of the Zergling
/// analogue, south, west and east of the ring, attack the walled unit, ordered on three successive updates so that one of them asks
/// for their shared route field first under every rotation
/// (`SimWorld::set_movement_order_rotation`); the checksum
/// after [`STALL_ABANDON_TICKS`] updates.
fn walk_checksum(catalogs: &RuntimeCatalogs, rotation: u32) -> Result<u64, Box<dyn Error>> {
    let (mut world, walled) = field(catalogs, rotation, ring)?;
    let ling = walled_row(catalogs)?;
    let mut attackers = Vec::new();
    for start in [at(13.5, 7.5), at(7.5, 13.5), at(19.5, 13.5)] {
        attackers.push(world.spawn_unit(ling, FOE, start)?);
    }
    make_durable(&mut world);
    step(&mut world, Vec::new())?;
    for attacker in attackers {
        step(&mut world, order(FOE, vec![attacker], attack(walled)))?;
    }
    for _ in 0..STALL_ABANDON_TICKS {
        step(&mut world, Vec::new())?;
    }
    Ok(world.compute_checksum())
}

/// P-5: the walk gives one checksum under movement order rotations 0, 1 and 7.
#[test]
fn the_walk_is_independent_of_the_movement_order() -> TestResult {
    let catalogs = sim_fixtures::shipped_catalogs();
    let sums = [0, 1, 7]
        .into_iter()
        .map(|rotation| walk_checksum(&catalogs, rotation))
        .collect::<Result<Vec<_>, _>>()?;
    assert!(sums.windows(2).all(|pair| pair[0] == pair[1]), "{sums:x?}");
    Ok(())
}

/// P-7 (D-5): an attacker of each P-1 row on Hold Position at (13.5, 9.5), south of the ring with
/// the walled unit in its scan range and given no attack order, never moves.
#[test]
fn a_held_unit_never_chases_across_the_cliff() -> TestResult {
    let catalogs = sim_fixtures::shipped_catalogs();
    let walled = catalogs.units.get(walled_row(&catalogs)?)?;
    for row in ground_attackers(&catalogs, walled) {
        let (mut world, _) = field(&catalogs, 0, ring)?;
        let spot = at(13.5, 9.5);
        let held = world.spawn_unit(row, FOE, spot)?;
        make_durable(&mut world);
        step(&mut world, order(FOE, vec![held], UnitOrder::HoldPosition))?;
        for _ in 0..STALL_ABANDON_TICKS {
            step(&mut world, Vec::new())?;
            let position = world.entities.get(&held).ok_or("the held unit")?.position;
            assert_eq!(
                position,
                spot,
                "{}: Hold Position never moves",
                catalogs.units.get(row)?.slug
            );
        }
    }
    Ok(())
}

/// P-8: eight attackers of the Zergling analogue, in two rows of four south of the ring, attack
/// the walled unit together. They share one reachable point; every order ends, none later than
/// [`STALL_ABANDON_TICKS`] + [`REPATH_COOLDOWN_TICKS`] updates after the attacker last came
/// nearer the walled unit, and no update raises a diagnostic.
#[test]
fn a_crowd_at_one_reachable_point_ends_every_order() -> TestResult {
    let catalogs = sim_fixtures::shipped_catalogs();
    let (mut world, walled) = field(&catalogs, 0, ring)?;
    let ling = walled_row(&catalogs)?;
    let mut crowd = Vec::new();
    for y in [6.5, 7.5] {
        for x in [12.0, 12.9, 13.8, 14.7] {
            crowd.push(world.spawn_unit(ling, FOE, at(x, y))?);
        }
    }
    make_durable(&mut world);
    step(&mut world, Vec::new())?;
    let target = world
        .entities
        .get(&walled)
        .ok_or("the walled unit")?
        .position;
    step(&mut world, order(FOE, crowd.clone(), attack(walled)))?;
    let mut nearest: Vec<(i128, u32)> = crowd
        .iter()
        .map(|unit| {
            world
                .entities
                .get(unit)
                .map(|unit| (distance_squared(unit.position, target), 0))
                .ok_or("an attacker")
        })
        .collect::<Result<_, _>>()?;
    let mut ended: Vec<Option<u32>> = vec![None; crowd.len()];
    let budget = 3 * STALL_ABANDON_TICKS;
    for update in 1..=budget {
        step(&mut world, Vec::new())?;
        for (index, &unit) in crowd.iter().enumerate() {
            if ended[index].is_some() {
                continue;
            }
            let entity = world.entities.get(&unit).ok_or("an attacker")?;
            let distance = distance_squared(entity.position, target);
            if distance < nearest[index].0 {
                nearest[index] = (distance, update);
            }
            if !holds_attack(&world, unit, walled) {
                ended[index] = Some(update);
            }
        }
        if ended.iter().all(Option::is_some) {
            break;
        }
    }
    for (index, end) in ended.iter().enumerate() {
        let end = end.ok_or_else(|| format!("attacker {index}'s order ends"))?;
        let last_progress = nearest[index].1;
        assert!(
            end - last_progress <= STALL_ABANDON_TICKS + REPATH_COOLDOWN_TICKS,
            "attacker {index} held from update {last_progress} to {end}"
        );
    }
    Ok(())
}
