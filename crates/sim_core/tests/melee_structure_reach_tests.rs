//! Melee reach to structures whose shape is smaller than their cells (plan
//! `2026-12-11-melee-reach-to-small-structures` §7, P-1, P-1a, P-4, P-5, P-6, P-8; bug B-348).
//!
//! # Responsibility
//! Proves, through `PlayerCommand` on the shipped catalogs, that a chase of a placed structure
//! ends in a strike wherever the attacker's weapon can reach the structure's body: every shipped
//! melee attacker strikes every shipped ground structure row from eight bearings (P-1), and an
//! attack-move past one of the rows whose shape lies inside its cells strikes it (P-1a). It also
//! proves that the rule replaces only that give-up: a unit target the chaser cannot reach is
//! never walked to a contact point (P-4), a structure walled off from the chaser is still given up (P-6), a unit
//! on Hold Position beside the Nydus Worm analogue neither moves nor strikes (P-8), and the
//! chase gives one checksum under the movement order rotations 0, 1 and 7 (P-5).
//!
//! # How it fits
//! The rule is `movement/structure_reach.rs`, called from the chase's re-route in
//! `movement/locomotion.rs`. Rows are chosen by capability and geometry from the loaded catalog
//! (a melee weapon whose target flags meet the row's attributes; a dome footprint), and named
//! ones by their `sc2_inspiration` analogue, never by slug (charter §3.3). A strike is a combat
//! event whose ends name the attacker and the target, so off-creep decay of a structure placed
//! without creep never counts as one.
//!
//! # Invariants
//! No step raises a diagnostic. Each scenario is its own world, so attackers never crowd each
//! other.

use sim_core::catalog::RuntimeCatalogs;
use sim_core::movement::RouteOutcomeKind;
use sim_core::{SimWorld, UnitArchetype};
use sim_map::{CellFlags, CliffLevel, GameMap, MapCell};
use sim_types::{
    AttackOrigin, CombatEventVisual, EntityId, FootprintShape, PlayerCommand, PlayerId,
    RenderSnapshot, ShapeKind, SimScalar, SimVec2, StrikeEnds, Tick, TickBundle, UnitOrder,
    UnitTypeId,
};
use std::error::Error;

type TestResult = Result<(), Box<dyn Error>>;

const ME: PlayerId = PlayerId(0);
const FOE: PlayerId = PlayerId(1);
/// The map's side, in cells.
const SIDE: u32 = 48;
/// The target structure's centre lies within half a cell of this point, in world units.
const MIDDLE: u32 = 24;
/// The map's side in the thousands of bearing scenarios, in cells: small, since a world lays out
/// its routes over the whole map on its first tick.
const BEARING_SIDE: u32 = 32;
/// How far from the structure's centre each attacker starts, in world units (plan P-1).
const START_DISTANCE: f64 = 6.0;
/// The chase's stall rule ends a chase that makes no progress for ten seconds of 25 ticks
/// (`movement::tuning::STALL_ABANDON_TICKS`, crate-private); P-1's first strike lands before.
const STALL_ABANDON_TICKS: u32 = 250;

/// The point (`x`, `y`), world units.
fn at(x: f64, y: f64) -> SimVec2 {
    SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(y))
}

/// The `sc2_inspiration` analogue's name, without its parenthesised note.
fn analogue(archetype: &UnitArchetype) -> &str {
    archetype
        .sc2_analogue()
        .and_then(|analogue| analogue.split(" (").next())
        .unwrap_or_default()
}

/// The dome footprint of `row`, if it is a structure row.
fn dome(row: &UnitArchetype) -> Option<(u8, u8, FootprintShape)> {
    match row.shape {
        ShapeKind::BuildingDome {
            footprint_w,
            footprint_h,
            shape,
        } => Some((footprint_w, footprint_h, shape)),
        ShapeKind::UnitSphere => None,
    }
}

/// Whether `row`'s pathing shape lies inside its cells by more than a chamfer: a box narrower or
/// shorter than its cells (plan §2.3; the Nydus Worm and Spore Crawler analogues and twins).
fn shape_inside_cells(row: &UnitArchetype) -> bool {
    dome(row).is_some_and(|(width, height, shape)| {
        shape
            .box_extents()
            .is_some_and(|(half_width, half_height, _)| {
                half_width < 2 * u16::from(width) || half_height < 2 * u16::from(height)
            })
    })
}

/// The structure rows P-1 places: every dome row but gas extractors (which stand only on a gas
/// node) and rows with a cloaking mode (which an attacker cannot see without detection).
fn placed_rows(catalogs: &RuntimeCatalogs) -> Vec<UnitTypeId> {
    catalogs
        .units
        .archetypes()
        .filter(|row| dome(row).is_some())
        .filter(|row| !row.capabilities.is_gas_extractor)
        .filter(|row| !row.modes.iter().any(|mode| mode.is_cloaked))
        .map(|row| row.unit_type_id)
        .collect()
}

/// Every mobile, non-structure row whose ground weapon in its default stance is melee and may
/// strike `target` by its attributes.
fn melee_attackers(catalogs: &RuntimeCatalogs, target: &UnitArchetype) -> Vec<UnitTypeId> {
    catalogs
        .units
        .archetypes()
        .filter(|row| dome(row).is_none())
        .filter(|row| row.default_locomotion.max_speed > SimScalar::ZERO)
        .filter(|row| {
            row.ground_weapon
                .as_ref()
                .or(row.weapon.as_ref())
                .is_some_and(|weapon| {
                    weapon.melee && weapon.target_flags.intersects(target.attributes)
                })
        })
        .map(|row| row.unit_type_id)
        .collect()
}

/// A flat open world of [`SIDE`] cells with `target_row` owned by [`ME`] centred near
/// ([`MIDDLE`], [`MIDDLE`]) and an anchor of the same row owned by [`FOE`] in a far corner, so
/// neither side is defeated; the cells for which `wall` holds are made cliffs. Returns the
/// world and the target.
fn field(
    catalogs: &RuntimeCatalogs,
    target_row: UnitTypeId,
    rotation: u32,
    wall: impl Fn(u32, u32) -> bool,
) -> Result<(SimWorld, EntityId), Box<dyn Error>> {
    field_on(SIDE, catalogs, target_row, rotation, wall)
}

/// [`field`] of `side` cells, with the target centred near its middle.
fn field_on(
    side: u32,
    catalogs: &RuntimeCatalogs,
    target_row: UnitTypeId,
    rotation: u32,
    wall: impl Fn(u32, u32) -> bool,
) -> Result<(SimWorld, EntityId), Box<dyn Error>> {
    let mut map = GameMap::new(side, side, MapCell::default_ground(CliffLevel(1)))?;
    for y in 0..side {
        for x in 0..side {
            if wall(x, y) {
                map.cell_mut(x, y)?.flags = CellFlags::UNPASSABLE_CLIFF;
            }
        }
    }
    let mut catalogs = catalogs.clone();
    // An armed row (the Planetary Fortress and Spine Crawler analogues) would kill the attacker
    // before it arrives; reach does not depend on the target's weapons, so they are removed.
    let row = catalogs.units.get_mut(target_row)?;
    row.weapon = None;
    row.ground_weapon = None;
    row.air_weapon = None;
    let mut world = SimWorld::with_catalogs(map, 0xB3_48, catalogs.units, catalogs.upgrades)?;
    world.set_movement_order_rotation(rotation);
    let (width, height, _) = dome(world.catalog.get(target_row)?).ok_or("a dome row")?;
    let target = world.spawn_structure(
        target_row,
        ME,
        side / 2 - u32::from(width) / 2,
        side / 2 - u32::from(height) / 2,
    )?;
    world.spawn_structure(target_row, FOE, 1, 1)?;
    Ok((world, target))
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

/// `player`'s order `order` for `entity`.
fn order(player: PlayerId, entity: EntityId, order: UnitOrder) -> Vec<PlayerCommand> {
    vec![PlayerCommand {
        player_id: player,
        entities: vec![entity],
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

/// Whether `world`'s last update gave up `entity`'s chase: no route, or no progress.
fn abandoned(world: &SimWorld, entity: EntityId) -> bool {
    world.route_outcomes().iter().any(|outcome| {
        outcome.entity == entity
            && matches!(
                outcome.kind,
                RouteOutcomeKind::PursuitAbandoned { .. } | RouteOutcomeKind::NoProgress
            )
    })
}

/// Whether `world`'s last update walked `entity` to a structure's contact point.
fn reached_contact(world: &SimWorld, entity: EntityId) -> bool {
    world.route_outcomes().iter().any(|outcome| {
        outcome.entity == entity
            && matches!(
                outcome.kind,
                RouteOutcomeKind::ReachedStructureContact { .. }
            )
    })
}

/// How a chase ended.
#[derive(Debug, PartialEq, Eq)]
enum Ending {
    /// The attacker struck the target at this update.
    Struck(u32),
    /// The chase was given up at this update: no route, or no progress.
    GivenUp(u32),
    /// The order ended otherwise at this update (the attacker died or its order was dropped).
    Dropped(u32),
    /// Neither within the updates allowed.
    Pending,
}

/// Steps `world` up to `updates` times after `attacker` was ordered at `target`, until it strikes
/// or gives the chase up, or its order ends otherwise.
fn chase(
    world: &mut SimWorld,
    attacker: EntityId,
    target: EntityId,
    updates: u32,
) -> Result<Ending, Box<dyn Error>> {
    let kind = world
        .entities
        .get(&attacker)
        .ok_or("the attacker")?
        .unit_type_id;
    for update in 1..=updates {
        let snapshot = step(world, Vec::new())?;
        if struck(&snapshot, kind, attacker, target) {
            return Ok(Ending::Struck(update));
        }
        if abandoned(world, attacker) {
            return Ok(Ending::GivenUp(update));
        }
        let idle = world
            .entities
            .get(&attacker)
            .is_none_or(|entity| !entity.is_alive() || entity.order_queue.is_empty());
        if idle {
            return Ok(Ending::Dropped(update));
        }
    }
    Ok(Ending::Pending)
}

/// One P-1 scenario: `attacker_row` starts [`START_DISTANCE`] from `target_row`'s centre at
/// bearing `eighth` × 45°, is ordered at it, and chases it.
fn bearing_scenario(
    catalogs: &RuntimeCatalogs,
    target_row: UnitTypeId,
    attacker_row: UnitTypeId,
    eighth: u8,
) -> Result<Ending, Box<dyn Error>> {
    let (mut world, target) = field_on(BEARING_SIDE, catalogs, target_row, 0, |_, _| false)?;
    let centre = world.entities.get(&target).ok_or("the target")?.position;
    let angle = f64::from(eighth) * std::f64::consts::FRAC_PI_4;
    let start = centre + at(START_DISTANCE * angle.cos(), START_DISTANCE * angle.sin());
    let attacker = world.spawn_unit(attacker_row, FOE, start)?;
    step(&mut world, Vec::new())?;
    step(&mut world, order(FOE, attacker, attack(target)))?;
    chase(&mut world, attacker, target, STALL_ABANDON_TICKS)
}

/// P-1 for the bearings `eighths`: every pair of a placed row and a melee attacker that may
/// strike it ends in a strike before the stall rule could end the chase.
fn every_melee_attacker_strikes_every_row_from(eighths: &[u8]) -> TestResult {
    let catalogs = sim_fixtures::shipped_catalogs();
    let mut failures = Vec::new();
    let mut cases = 0_u32;
    for target_row in placed_rows(&catalogs) {
        let target = catalogs.units.get(target_row)?;
        for attacker_row in melee_attackers(&catalogs, target) {
            for &eighth in eighths {
                cases += 1;
                let ending = bearing_scenario(&catalogs, target_row, attacker_row, eighth)?;
                if !matches!(ending, Ending::Struck(_)) {
                    failures.push(format!(
                        "{} at {} from bearing {}: {ending:?}",
                        catalogs.units.get(attacker_row)?.slug,
                        target.slug,
                        u32::from(eighth) * 45
                    ));
                }
            }
        }
    }
    assert!(cases > 0, "the catalog has melee attackers and structures");
    assert!(
        failures.is_empty(),
        "{} of {cases} failed:\n{}",
        failures.len(),
        failures.join("\n")
    );
    Ok(())
}

/// P-1, bearings 0° and 45°.
#[test]
fn melee_attackers_strike_every_structure_from_the_east_and_north_east() -> TestResult {
    every_melee_attacker_strikes_every_row_from(&[0, 1])
}

/// P-1, bearings 90° and 135°.
#[test]
fn melee_attackers_strike_every_structure_from_the_north_and_north_west() -> TestResult {
    every_melee_attacker_strikes_every_row_from(&[2, 3])
}

/// P-1, bearings 180° and 225°.
#[test]
fn melee_attackers_strike_every_structure_from_the_west_and_south_west() -> TestResult {
    every_melee_attacker_strikes_every_row_from(&[4, 5])
}

/// P-1, bearings 270° and 315°.
#[test]
fn melee_attackers_strike_every_structure_from_the_south_and_south_east() -> TestResult {
    every_melee_attacker_strikes_every_row_from(&[6, 7])
}

/// The rows of plan §2.3: the shape lies inside the cells.
fn small_shape_rows(catalogs: &RuntimeCatalogs) -> Vec<UnitTypeId> {
    placed_rows(catalogs)
        .into_iter()
        .filter(|&row| catalogs.units.get(row).is_ok_and(shape_inside_cells))
        .collect()
}

/// P-1a: an attack-move past each row of plan §2.3, from the south to well north of it, picks
/// the row and strikes it, for every melee attacker that may strike it.
#[test]
fn an_attack_move_past_a_small_shaped_structure_strikes_it() -> TestResult {
    let catalogs = sim_fixtures::shipped_catalogs();
    let rows = small_shape_rows(&catalogs);
    assert!(
        rows.len() >= 4,
        "the Worm and Spore Crawler analogues and their twins"
    );
    let mut failures = Vec::new();
    for target_row in rows {
        let target_arch = catalogs.units.get(target_row)?;
        let acquiring = melee_attackers(&catalogs, target_arch)
            .into_iter()
            .filter(|&row| {
                catalogs.units.get(row).is_ok_and(|arch| {
                    arch.ground_weapon
                        .as_ref()
                        .or(arch.weapon.as_ref())
                        .is_some_and(|weapon| {
                            !weapon.acquire_excludes.intersects(target_arch.attributes)
                        })
                })
            });
        for attacker_row in acquiring {
            let (mut world, target) = field(&catalogs, target_row, 0, |_, _| false)?;
            let centre = world.entities.get(&target).ok_or("the target")?.position;
            let attacker =
                world.spawn_unit(attacker_row, FOE, centre + at(0.0, -START_DISTANCE))?;
            let past = UnitOrder::AttackMove {
                target: centre + at(0.0, 3.0 * START_DISTANCE),
            };
            step(&mut world, order(FOE, attacker, past))?;
            let mut hit = false;
            for _ in 0..2 * STALL_ABANDON_TICKS {
                let snapshot = step(&mut world, Vec::new())?;
                if struck(&snapshot, attacker_row, attacker, target) {
                    hit = true;
                    break;
                }
            }
            if !hit {
                failures.push(format!(
                    "{} past {}",
                    catalogs.units.get(attacker_row)?.slug,
                    target_arch.slug
                ));
            }
        }
    }
    assert!(failures.is_empty(), "no strike:\n{}", failures.join("\n"));
    Ok(())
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

/// P-4: a melee attacker ordered at an enemy unit inside a closed cliff ring never strikes it
/// and never walks to a contact point: the rule is for structures only, so the chase runs
/// exactly as on the base tree (plan D-1, D-5). Before B-360's fix the order was given up on the
/// order's update and the attacker never moved (evidence §2; plan
/// `2026-12-11-unreachable-attack-target` §3.3); since that fix the attacker walks to the nearest
/// reachable point and the order ends there (that plan's P-1, `unreachable_attack_tests.rs`).
/// This test pins only that the contact rule stays out of it.
#[test]
fn an_unreachable_unit_target_is_never_chased_to_a_contact_point() -> TestResult {
    let catalogs = sim_fixtures::shipped_catalogs();
    let anchor = named(&catalogs, "Hatchery")?;
    // A closed ring of cliff cells round (12, 12)..(14, 14), far from the anchors.
    let ring = |x: u32, y: u32| {
        (11..=15).contains(&x)
            && (11..=15).contains(&y)
            && !((12..=14).contains(&x) && (12..=14).contains(&y))
    };
    let (mut world, _) = field(&catalogs, anchor, 0, ring)?;
    let ling = named(&catalogs, "Zergling")?;
    let walled = world.spawn_unit(ling, ME, at(13.5, 13.5))?;
    step(&mut world, order(ME, walled, UnitOrder::HoldPosition))?;
    let attacker = world.spawn_unit(ling, FOE, at(13.5, 7.5))?;
    // One update first, so the attacker's sight reveals the target before the order.
    step(&mut world, Vec::new())?;
    step(&mut world, order(FOE, attacker, attack(walled)))?;
    for _ in 0..2 * STALL_ABANDON_TICKS {
        let snapshot = step(&mut world, Vec::new())?;
        assert!(
            !struck(&snapshot, ling, attacker, walled),
            "no strike across the cliff"
        );
        assert!(
            !reached_contact(&world, attacker),
            "the rule skips unit targets"
        );
    }
    Ok(())
}

/// P-6: a structure inside a closed cliff ring is given up, not chased forever, by a melee
/// attacker outside the ring, for each row of plan §2.3.
#[test]
fn a_walled_off_structure_is_still_given_up() -> TestResult {
    let catalogs = sim_fixtures::shipped_catalogs();
    // The target's cells lie within MIDDLE ± 2 for every row of §2.3 (at most 3×3 cells); the
    // ring is two cells further out.
    let ring = |x: u32, y: u32| {
        let near = |v: u32| (MIDDLE - 4..=MIDDLE + 3).contains(&v);
        let inner = |v: u32| (MIDDLE - 3..=MIDDLE + 2).contains(&v);
        near(x) && near(y) && !(inner(x) && inner(y))
    };
    for target_row in small_shape_rows(&catalogs) {
        let target_arch = catalogs.units.get(target_row)?;
        let (width, height, _) = dome(target_arch).ok_or("a dome row")?;
        assert!(width <= 3 && height <= 3, "the ring encloses the cells");
        for attacker_row in melee_attackers(&catalogs, target_arch) {
            let (mut world, target) = field(&catalogs, target_row, 0, ring)?;
            let attacker = world.spawn_unit(attacker_row, FOE, at(24.0, 14.5))?;
            step(&mut world, Vec::new())?;
            step(&mut world, order(FOE, attacker, attack(target)))?;
            let ending = chase(&mut world, attacker, target, 2 * STALL_ABANDON_TICKS)?;
            assert!(
                matches!(ending, Ending::GivenUp(update) if update <= STALL_ABANDON_TICKS),
                "{} at walled {}: {ending:?}",
                catalogs.units.get(attacker_row)?.slug,
                target_arch.slug
            );
        }
    }
    Ok(())
}

/// The Nydus Worm analogue and a world with it placed; its centre.
fn worm_field(
    catalogs: &RuntimeCatalogs,
    rotation: u32,
) -> Result<(SimWorld, EntityId, SimVec2), Box<dyn Error>> {
    let worm = named(catalogs, "Nydus Worm")?;
    let (world, target) = field(catalogs, worm, rotation, |_, _| false)?;
    let centre = world.entities.get(&target).ok_or("the Worm")?.position;
    Ok((world, target, centre))
}

/// P-8: a Zergling analogue on Hold Position on the Worm's south ring cell, 2.0 from its centre
/// and outside its melee band, neither moves nor strikes.
#[test]
fn a_held_unit_beside_the_worm_neither_moves_nor_strikes() -> TestResult {
    let catalogs = sim_fixtures::shipped_catalogs();
    let (mut world, worm, centre) = worm_field(&catalogs, 0)?;
    let ling = named(&catalogs, "Zergling")?;
    let spot = SimVec2::new(centre.x, centre.y - SimScalar::from_num(2));
    let held = world.spawn_unit(ling, FOE, spot)?;
    step(&mut world, order(FOE, held, UnitOrder::HoldPosition))?;
    for _ in 0..STALL_ABANDON_TICKS {
        let snapshot = step(&mut world, Vec::new())?;
        assert!(
            !struck(&snapshot, ling, held, worm),
            "out of reach, no strike"
        );
        let position = world.entities.get(&held).ok_or("the held unit")?.position;
        assert_eq!(position, spot, "Hold Position never moves");
    }
    Ok(())
}

/// P-5: Zergling analogues from three bearings chase the Worm and strike it; the world after
/// the chase under movement order rotation `rotation`.
fn worm_chase_checksum(catalogs: &RuntimeCatalogs, rotation: u32) -> Result<u64, Box<dyn Error>> {
    let (mut world, worm, centre) = worm_field(catalogs, rotation)?;
    let ling_kind = named(catalogs, "Zergling")?;
    let mut lings = Vec::new();
    for (dx, dy) in [
        (0.0, -START_DISTANCE),
        (START_DISTANCE, START_DISTANCE),
        (-START_DISTANCE, 0.0),
    ] {
        lings.push(world.spawn_unit(ling_kind, FOE, centre + at(dx, dy))?);
    }
    step(
        &mut world,
        vec![PlayerCommand {
            player_id: FOE,
            entities: lings.clone(),
            order: attack(worm),
            queue: false,
        }],
    )?;
    let mut strikers = Vec::new();
    for _ in 0..STALL_ABANDON_TICKS {
        let snapshot = step(&mut world, Vec::new())?;
        for &ling in &lings {
            if struck(&snapshot, ling_kind, ling, worm) && !strikers.contains(&ling) {
                strikers.push(ling);
            }
        }
    }
    assert_eq!(
        strikers.len(),
        lings.len(),
        "every Zergling analogue strikes the Worm"
    );
    Ok(world.compute_checksum())
}

/// P-5: the P-1 chase gives one checksum under movement order rotations 0, 1 and 7.
#[test]
fn the_contact_chase_is_independent_of_the_movement_order() -> TestResult {
    let catalogs = sim_fixtures::shipped_catalogs();
    let sums = [0, 1, 7]
        .into_iter()
        .map(|rotation| worm_chase_checksum(&catalogs, rotation))
        .collect::<Result<Vec<_>, _>>()?;
    assert!(sums.windows(2).all(|pair| pair[0] == pair[1]), "{sums:x?}");
    Ok(())
}
