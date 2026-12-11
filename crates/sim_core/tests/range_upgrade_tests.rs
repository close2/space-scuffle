//! Range upgrades that name one weapon or one ability, through the public tick (plan
//! `2026-12-10-weapon-and-ability-range-upgrades` §7 and Amendment 1).
//!
//! - Advanced Ballistics (B-330): P-1 to P-5. The Liberator analogue is the shipped archetype
//!   with a switch into a zoned mode; the upgrade is the one that changes that switch's cast
//!   range. No rule here names a unit or an upgrade.
//! - The `MinScanRange` deltas (B-356): P-16. The researched units are the targets of the
//!   shipped upgrades that carry a scan delta.
//! - Seismic Spines and the search validator (B-353, B-354): P-6 to P-8, P-11, P-15. The Lurker
//!   analogue is the shipped archetype whose mode weapon searches a counted line under the
//!   weapon-range validator; the upgrade is the one that lengthens that line.
//!
//! Worlds are flat, built with the shipped catalog; no value is fitted.

use sim_core::catalog::UnitArchetype;
use sim_core::SimWorld;
use sim_map::{CliffLevel, GameMap, MapCell};
use sim_types::{
    AbilityEffectSpec, EntityId, ModeDirection, MoverType, PlayerCommand, PlayerId, ShapeKind,
    SimScalar, SimVec2, Tick, TickBundle, UnitOrder, UnitTypeId, UpgradeEffect, WeaponSpec,
};
use std::error::Error;

type TestResult = Result<(), Box<dyn Error>>;

const ME: PlayerId = PlayerId(0);
const THEM: PlayerId = PlayerId(1);

fn flat(seed: u64) -> Result<SimWorld, Box<dyn Error>> {
    let map = GameMap::new(64, 64, MapCell::default_ground(CliffLevel(0)))?;
    Ok(sim_fixtures::world(map, seed))
}

fn s(value: f64) -> SimScalar {
    SimScalar::from_num(value)
}

/// One fixed-point step, the least representable distance.
fn step_size() -> SimScalar {
    SimScalar::from_raw(1)
}

/// The shipped archetype with a switch into a zoned mode (the Liberator analogue).
struct Bastion {
    arch: UnitArchetype,
    switch_index: u8,
    switch_name: String,
    mode_index: usize,
    /// The upgrade that changes the switch's cast range (Advanced Ballistics).
    upgrade: String,
}

impl Bastion {
    fn find(world: &SimWorld) -> Result<Self, Box<dyn Error>> {
        let (arch, switch_index, mode_index) = world
            .catalog
            .archetypes()
            .find_map(|arch| {
                arch.abilities
                    .iter()
                    .enumerate()
                    .find_map(|(index, ability)| {
                        let AbilityEffectSpec::SwitchMode { mode_name } = &ability.effect else {
                            return None;
                        };
                        let mode = arch
                            .modes
                            .iter()
                            .position(|mode| mode.mode_name == *mode_name && mode.zone.is_some())?;
                        Some((arch.clone(), u8::try_from(index).ok()?, mode))
                    })
            })
            .ok_or("a shipped switch into a zoned mode")?;
        let switch_name = arch.abilities[usize::from(switch_index)].name.clone();
        let upgrade = world
            .upgrade_catalog
            .upgrades()
            .find(|upgrade| {
                upgrade.effects.iter().any(|effect| {
                    matches!(effect, UpgradeEffect::ModifyAbilityRange { target_slug, ability_name, .. }
                        if *target_slug == arch.slug && *ability_name == switch_name)
                })
            })
            .ok_or("an upgrade of the switch's cast range")?
            .slug
            .clone();
        Ok(Self {
            arch,
            switch_index,
            switch_name,
            mode_index,
            upgrade,
        })
    }

    fn cast_range(&self) -> SimScalar {
        self.arch.abilities[usize::from(self.switch_index)].cast_range
    }

    fn cannon(&self) -> Result<WeaponSpec, Box<dyn Error>> {
        Ok(self.arch.modes[self.mode_index]
            .ground_weapon_override
            .clone()
            .flatten()
            .ok_or("the zoned mode's cannon")?)
    }

    fn zone_radius(&self) -> Result<SimScalar, Box<dyn Error>> {
        Ok(self.arch.modes[self.mode_index]
            .zone
            .as_ref()
            .ok_or("the zone")?
            .radius)
    }

    fn enter(&self, point: SimVec2) -> UnitOrder {
        UnitOrder::SwitchMode {
            ability_index: self.switch_index,
            direction: ModeDirection::Enter,
            target: Some(point),
        }
    }
}

/// The world's research delta of `upgrade` on the cast range of the switch, from its data.
fn cast_delta(world: &SimWorld, bastion: &Bastion) -> Result<SimScalar, Box<dyn Error>> {
    world
        .upgrade_catalog
        .get_by_slug(&bastion.upgrade)
        .and_then(|upgrade| {
            upgrade.effects.iter().find_map(|effect| match effect {
                UpgradeEffect::ModifyAbilityRange {
                    cast_range_delta, ..
                } => Some(*cast_range_delta),
                _ => None,
            })
        })
        .ok_or_else(|| "the cast delta".into())
}

fn step(world: &mut SimWorld, player: PlayerId, orders: Vec<(EntityId, UnitOrder)>) {
    let commands = orders
        .into_iter()
        .map(|(unit, order)| PlayerCommand {
            player_id: player,
            entities: vec![unit],
            order,
            queue: false,
        })
        .collect();
    world.step(&TickBundle {
        tick: Tick(world.current_tick),
        commands,
        state_checksum: None,
    });
}

fn run(world: &mut SimWorld, ticks: u32) {
    for _ in 0..ticks {
        step(world, ME, Vec::new());
    }
}

fn hold(world: &mut SimWorld, id: EntityId) -> TestResult {
    world
        .entities
        .get_mut(&id)
        .ok_or("unit")?
        .issue_order(UnitOrder::HoldPosition, false)?;
    Ok(())
}

/// A mobile ground archetype of the enemy's choosing: the first by id that is a sphere, has no
/// mode and is no worker.
fn ground_kind(world: &SimWorld) -> Result<UnitTypeId, Box<dyn Error>> {
    world
        .catalog
        .archetypes()
        .find(|arch| {
            arch.default_locomotion.mover_type == MoverType::Ground
                && matches!(arch.shape, ShapeKind::UnitSphere)
                && arch.default_locomotion.max_speed > SimScalar::ZERO
                && arch.modes.is_empty()
                && arch.capabilities.harvester.is_none()
        })
        .map(|arch| arch.unit_type_id)
        .ok_or_else(|| "a ground unit".into())
}

/// P-1: before research a switch ordered at a point whose distance from the unit's edge is the
/// cast range starts in place, and one a fixed-point step farther flies first; after research
/// the boundary is the cast range plus the delta (5 → 8). Rotations 0, 1 and 7 agree.
#[test]
fn p1_advanced_ballistics_moves_the_cast_boundary() -> TestResult {
    for rotation in [0, 1, 7] {
        for researched in [false, true] {
            let mut world = flat(1)?;
            world.set_movement_order_rotation(rotation);
            let bastion = Bastion::find(&world)?;
            if researched {
                world.research_upgrade(ME, &bastion.upgrade)?;
            }
            let delta = if researched {
                cast_delta(&world, &bastion)?
            } else {
                SimScalar::ZERO
            };
            let reach = bastion.cast_range() + delta + bastion.arch.collision_radius;
            let inside =
                world.spawn_unit(bastion.arch.unit_type_id, ME, SimVec2::from_i32(8, 16))?;
            let beyond =
                world.spawn_unit(bastion.arch.unit_type_id, ME, SimVec2::from_i32(8, 40))?;
            let inside_point = SimVec2::from_i32(8, 16) + SimVec2::new(reach, SimScalar::ZERO);
            let beyond_point =
                SimVec2::from_i32(8, 40) + SimVec2::new(reach + step_size(), SimScalar::ZERO);
            assert_eq!(
                world.effective_cast_range(
                    &world.entities[&inside],
                    &bastion.arch.abilities[usize::from(bastion.switch_index)]
                ),
                bastion.cast_range() + delta,
            );
            step(
                &mut world,
                ME,
                vec![
                    (inside, bastion.enter(inside_point)),
                    (beyond, bastion.enter(beyond_point)),
                ],
            );
            let started = |world: &SimWorld, id| world.entities[&id].channeling_remaining_ticks > 0;
            assert!(
                started(&world, inside),
                "rotation {rotation}, researched {researched}: at the boundary it switches in place"
            );
            assert!(
                !started(&world, beyond),
                "rotation {rotation}, researched {researched}: a step beyond it flies"
            );
            assert_eq!(
                world.entities[&inside].position,
                SimVec2::from_i32(8, 16),
                "in place"
            );
        }
    }
    Ok(())
}

/// The Liberator analogue settled in its zoned mode at `point`, cast from `cast_from` (its
/// centre's distance west of the point), then set at `stand` west of the point (inside the
/// leash), with `researched` research; the world and the unit.
fn settled(
    researched: bool,
    point: SimVec2,
    cast_from: SimScalar,
    stand: SimScalar,
) -> Result<(SimWorld, EntityId, Bastion), Box<dyn Error>> {
    let mut world = flat(2)?;
    let bastion = Bastion::find(&world)?;
    if researched {
        world.research_upgrade(ME, &bastion.upgrade)?;
    }
    let from = point - SimVec2::new(cast_from, SimScalar::ZERO);
    let unit = world.spawn_unit(bastion.arch.unit_type_id, ME, from)?;
    step(&mut world, ME, vec![(unit, bastion.enter(point))]);
    for _ in 0..400 {
        let entity = &world.entities[&unit];
        if entity.active_mode.is_some() && entity.channeling_remaining_ticks == 0 {
            world.entities.get_mut(&unit).ok_or("unit")?.position =
                point - SimVec2::new(stand, SimScalar::ZERO);
            return Ok((world, unit, bastion));
        }
        run(&mut world, 1);
    }
    Err("the unit never settled".into())
}

/// P-2: in the zoned mode, standing 8 plus its radius from the point (inside the leash), the
/// researched cannon engages and strikes a ground unit inside the circle whose edge lies 10 plus
/// a fixed-point step from its edge, and one at the circle's far side; unresearched, neither.
/// The circle is the same in both worlds.
#[test]
fn p2_the_researched_cannon_reaches_the_far_circle() -> TestResult {
    let point = SimVec2::from_i32(32, 32);
    for researched in [false, true] {
        let probe = Bastion::find(&flat(2)?)?;
        let own = probe.arch.collision_radius;
        let stand = probe.cast_range() + cast_delta(&flat(2)?, &probe)? + own;
        let (mut world, unit, bastion) = settled(researched, point, stand, stand)?;
        let kind = ground_kind(&world)?;
        let target_radius = world.catalog.get(kind)?.collision_radius;
        let cannon = bastion.cannon()?;
        let base = cannon.max_range;
        // Edge distance base + step: centre distance from the unit.
        let near_centre = base + step_size() + own + target_radius;
        let far_centre = stand + bastion.zone_radius()? - step_size();
        let lib = world.entities[&unit].position;
        let near =
            world.spawn_unit(kind, THEM, lib + SimVec2::new(near_centre, SimScalar::ZERO))?;
        let far = world.spawn_unit(kind, THEM, lib + SimVec2::new(far_centre, s(0.0)))?;
        for id in [near, far] {
            hold(&mut world, id)?;
            let inside = world.entities[&id].position.distance(point) <= bastion.zone_radius()?;
            assert!(inside, "both targets lie inside the circle");
        }
        let hp = |world: &SimWorld, id: EntityId| {
            world
                .entities
                .get(&id)
                .map_or(SimScalar::ZERO, |entity| entity.hp)
        };
        let full = (hp(&world, near), hp(&world, far));
        run(&mut world, 250);
        let struck = (hp(&world, near) < full.0, hp(&world, far) < full.1);
        assert_eq!(
            struck,
            (researched, researched),
            "researched {researched}: the cannon strikes beyond {base} only with research"
        );
    }
    Ok(())
}

/// P-3: with research, the anti-air weapon keeps its range (B-87's rule): an air enemy whose
/// edge lies its range plus a fixed-point step away is out of range, and one at its range is in.
#[test]
fn p3_the_rockets_keep_their_range() -> TestResult {
    let mut world = flat(3)?;
    let bastion = Bastion::find(&world)?;
    world.research_upgrade(ME, &bastion.upgrade)?;
    let rockets = bastion
        .arch
        .air_weapon
        .clone()
        .ok_or("the anti-air weapon")?;
    let unit = world.spawn_unit(bastion.arch.unit_type_id, ME, SimVec2::from_i32(20, 20))?;
    let entity = world.entities[&unit].clone();
    assert_eq!(
        world.entity_weapon_range(&entity, &rockets, &bastion.arch.slug),
        rockets.max_range,
        "Advanced Ballistics does not touch the rockets"
    );
    let cannon = bastion.cannon()?;
    assert!(
        world.entity_weapon_range(&entity, &cannon, &bastion.arch.slug) > cannon.max_range,
        "it lengthens the cannon"
    );
    Ok(())
}

/// P-4: cast from its full researched range (cast range plus delta plus its radius from the
/// point), the unit keeps its zone for 500 ticks against no enemy (the leash is 9, not changed).
#[test]
fn p4_a_zone_cast_from_full_range_holds() -> TestResult {
    let point = SimVec2::from_i32(32, 32);
    let probe = Bastion::find(&flat(4)?)?;
    let full = probe.cast_range() + cast_delta(&flat(4)?, &probe)? + probe.arch.collision_radius;
    let mut world = flat(4)?;
    world.research_upgrade(ME, &probe.upgrade)?;
    let unit = world.spawn_unit(
        probe.arch.unit_type_id,
        ME,
        point - SimVec2::new(full, SimScalar::ZERO),
    )?;
    step(&mut world, ME, vec![(unit, probe.enter(point))]);
    assert!(
        world.entities[&unit].channeling_remaining_ticks > 0,
        "it switches in place at its full range"
    );
    run(&mut world, 500);
    let entity = &world.entities[&unit];
    assert_eq!(entity.mode_zone, Some(point), "the zone holds");
    assert!(entity.active_mode.is_some(), "and the mode with it");
    Ok(())
}

/// P-5 (D-5 rule 3 on the shipped data): in both research states, a unit cast from its full cast
/// range reaches with its cannon the circle's far point for a target of any radius: cast range +
/// zone radius ≤ cannon range.
#[test]
fn p5_the_circle_stays_covered() -> TestResult {
    for researched in [false, true] {
        let mut world = flat(5)?;
        let bastion = Bastion::find(&world)?;
        if researched {
            world.research_upgrade(ME, &bastion.upgrade)?;
        }
        let unit = world.spawn_unit(bastion.arch.unit_type_id, ME, SimVec2::from_i32(20, 20))?;
        let entity = world.entities[&unit].clone();
        let switch = &bastion.arch.abilities[usize::from(bastion.switch_index)];
        assert_eq!(switch.name, bastion.switch_name);
        let cast = world.effective_cast_range(&entity, switch);
        let range = world.entity_weapon_range(&entity, &bastion.cannon()?, &bastion.arch.slug);
        assert!(
            cast + bastion.zone_radius()? <= range,
            "researched {researched}: {cast} + circle > {range}"
        );
    }
    Ok(())
}

/// The shipped upgrades that carry a scan delta, with their target archetype, slot and delta.
fn scan_upgrades(world: &SimWorld) -> Vec<(String, String, sim_types::WeaponSlot, SimScalar)> {
    world
        .upgrade_catalog
        .upgrades()
        .flat_map(|upgrade| {
            upgrade.effects.iter().filter_map(|effect| match effect {
                UpgradeEffect::ModifyWeapon {
                    target_slug,
                    weapon,
                    mode: None,
                    scan_range_delta,
                    ..
                } if *scan_range_delta != SimScalar::ZERO => Some((
                    upgrade.slug.clone(),
                    target_slug.clone(),
                    *weapon,
                    *scan_range_delta,
                )),
                _ => None,
            })
        })
        .collect()
}

/// Whether a unit of `kind` owned by `ME`, idle at (20, 32), acquires an enemy of `enemy_kind`
/// held `edge` from its edge, with `upgrade` researched or not.
fn acquires_at(
    kind: UnitTypeId,
    enemy_kind: UnitTypeId,
    upgrade: Option<&str>,
    edge: SimScalar,
) -> Result<bool, Box<dyn Error>> {
    let mut world = flat(16)?;
    if let Some(slug) = upgrade {
        world.research_upgrade(ME, slug)?;
    }
    let own = world.catalog.get(kind)?.collision_radius;
    let theirs = world.catalog.get(enemy_kind)?.collision_radius;
    let unit = world.spawn_unit(kind, ME, SimVec2::from_i32(20, 32))?;
    let at = SimVec2::from_i32(20, 32) + SimVec2::new(edge + own + theirs, SimScalar::ZERO);
    let enemy = world.spawn_unit(enemy_kind, THEM, at)?;
    hold(&mut world, enemy)?;
    for _ in 0..25 {
        run(&mut world, 1);
        if world.entities[&unit].current_target == Some(enemy) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// P-16 (Amendment 1, B-356): each shipped upgrade with a `MinScanRange` delta makes its target
/// acquire an enemy whose edge lies at the researched scan (the stance's scan plus the delta,
/// or the researched range if greater) and not a fixed-point step farther; unresearched, the
/// bound is the authored scan (or range).
#[test]
fn p16_researched_scan_ranges_acquire_to_their_bound() -> TestResult {
    let probe = flat(16)?;
    let found = scan_upgrades(&probe);
    assert!(!found.is_empty(), "the shipped catalog carries scan deltas");
    let enemy = ground_kind(&probe)?;
    for (upgrade, target, slot, _) in found {
        let arch = probe.catalog.get_by_slug(&target).ok_or("the target")?;
        let weapon = match slot {
            sim_types::WeaponSlot::Air => arch.air_weapon.clone(),
            _ => arch.weapon.clone().or_else(|| arch.ground_weapon.clone()),
        }
        .ok_or("the named weapon")?;
        // Only the ground weapon acquires a ground enemy; the air row is read by P-9's table.
        if !weapon
            .target_flags
            .intersects(probe.catalog.get(enemy)?.attributes)
        {
            continue;
        }
        let mut researched_world = flat(16)?;
        researched_world.research_upgrade(ME, &upgrade)?;
        let unit = researched_world.spawn_unit(arch.unit_type_id, ME, SimVec2::from_i32(8, 8))?;
        let entity = researched_world.entities[&unit].clone();
        let researched = researched_world
            .effective_scan_range(&entity, arch, &weapon)
            .max(researched_world.entity_weapon_range(&entity, &weapon, &arch.slug));
        let authored = arch.scan_range.max(weapon.max_range);
        assert!(
            researched > authored,
            "{upgrade} raises the scan of {target}"
        );
        for (research, bound) in [(None, authored), (Some(upgrade.as_str()), researched)] {
            assert!(
                acquires_at(arch.unit_type_id, enemy, research, bound)?,
                "{target} ({research:?}) acquires at {bound}"
            );
            assert!(
                !acquires_at(arch.unit_type_id, enemy, research, bound + step_size())?,
                "{target} ({research:?}) does not acquire beyond {bound}"
            );
        }
    }
    Ok(())
}

/// Researches `slug` through the public tick at its research structure (and the structures it
/// requires) of player 0, with ample resources; returns the minerals and gas it charged and the
/// updates from the order to completion.
fn research_through_the_tick(slug: &str) -> Result<(u32, u32, u32), Box<dyn Error>> {
    let mut world = flat(11)?;
    let upgrade = world
        .upgrade_catalog
        .get_by_slug(slug)
        .ok_or("the upgrade")?
        .clone();
    let slot = sim_types::PlayerSlot::ALL[0];
    world.player_resources[slot].minerals = 20_000;
    world.player_resources[slot].gas = 20_000;
    let mut site = None;
    for (index, structure) in std::iter::once(&upgrade.researched_at)
        .chain(&upgrade.requires_structures)
        .enumerate()
    {
        let kind = world
            .catalog
            .id_by_slug(structure)
            .ok_or("a research structure")?;
        let cell = 8 + 12 * u32::try_from(index)?;
        let id = world.spawn_structure(kind, ME, cell, 8)?;
        site.get_or_insert(id);
    }
    let site = site.ok_or("the research site")?;
    let before = (
        world.player_resources[slot].minerals,
        world.player_resources[slot].gas,
    );
    step(
        &mut world,
        ME,
        vec![(
            site,
            UnitOrder::Research {
                upgrade: upgrade.upgrade_id,
            },
        )],
    );
    let charged = (
        before.0 - world.player_resources[slot].minerals,
        before.1 - world.player_resources[slot].gas,
    );
    for update in 0..upgrade.research_ticks + 2 {
        if world.player_upgrades[slot]
            .completed_upgrade_slugs
            .contains(&upgrade.slug)
        {
            return Ok((charged.0, charged.1, update));
        }
        run(&mut world, 1);
    }
    Err(format!("{slug} never completed").into())
}

/// P-11: Advanced Ballistics is admitted, charged its authored cost and completed after its
/// authored time through the production queue, like any other research.
#[test]
fn p11_advanced_ballistics_is_researched_like_any_other() -> TestResult {
    let world = flat(11)?;
    let bastion = Bastion::find(&world)?;
    let upgrade = world
        .upgrade_catalog
        .get_by_slug(&bastion.upgrade)
        .ok_or("the upgrade")?;
    let (minerals, gas, updates) = research_through_the_tick(&bastion.upgrade)?;
    assert_eq!((minerals, gas), (upgrade.mineral_cost, upgrade.gas_cost));
    assert!(
        updates.abs_diff(upgrade.research_ticks) <= 1,
        "{updates} updates for {} research ticks",
        upgrade.research_ticks
    );
    Ok(())
}

/// The shipped archetype whose mode weapon searches a counted line under the weapon-range
/// validator (the Lurker analogue), with its burrow switch and the upgrade that lengthens it.
struct Spiner {
    arch: UnitArchetype,
    switch_index: u8,
    weapon: WeaponSpec,
    upgrade: String,
}

impl Spiner {
    fn find(world: &SimWorld) -> Result<Self, Box<dyn Error>> {
        let (arch, mode_name, weapon) = world
            .catalog
            .archetypes()
            .find_map(|arch| {
                arch.modes.iter().find_map(|mode| {
                    let weapon = mode.ground_weapon_override.clone().flatten()?;
                    let splash = weapon.splash.as_ref()?;
                    let counted = matches!(&splash.shape,
                        sim_types::SplashShape::Line(line) if line.count.is_some());
                    (counted && splash.requires_weapon_range)
                        .then(|| (arch.clone(), mode.mode_name.clone(), weapon.clone()))
                })
            })
            .ok_or("a shipped counted line under the weapon-range validator")?;
        let switch_index = arch
            .abilities
            .iter()
            .position(|ability| {
                matches!(&ability.effect, AbilityEffectSpec::SwitchMode { mode_name: name }
                    if *name == mode_name)
            })
            .ok_or("the switch into the line's mode")?;
        let upgrade = world
            .upgrade_catalog
            .upgrades()
            .find(|upgrade| {
                upgrade.effects.iter().any(|effect| {
                    matches!(effect, UpgradeEffect::ModifyWeapon { target_slug, line_count_delta, .. }
                        if *target_slug == arch.slug && *line_count_delta > 0)
                })
            })
            .ok_or("an upgrade that lengthens the line")?
            .slug
            .clone();
        Ok(Self {
            arch,
            switch_index: u8::try_from(switch_index)?,
            weapon,
            upgrade,
        })
    }

    fn count(&self) -> Result<u16, Box<dyn Error>> {
        match self.weapon.splash.as_ref().map(|splash| &splash.shape) {
            Some(sim_types::SplashShape::Line(line)) => Ok(line.count.ok_or("a count")?),
            _ => Err("a line".into()),
        }
    }
}

/// A world with the Lurker analogue of player 0 burrowed at (12, 32), researched or not, and
/// the enemy kind; the world, the unit and the spiner.
fn burrowed(researched: bool) -> Result<(SimWorld, EntityId, Spiner), Box<dyn Error>> {
    let mut world = flat(6)?;
    let spiner = Spiner::find(&world)?;
    if researched {
        world.research_upgrade(ME, &spiner.upgrade)?;
    }
    let unit = world.spawn_unit(spiner.arch.unit_type_id, ME, SimVec2::from_i32(12, 32))?;
    let order = UnitOrder::SwitchMode {
        ability_index: spiner.switch_index,
        direction: ModeDirection::Enter,
        target: None,
    };
    step(&mut world, ME, vec![(unit, order)]);
    for _ in 0..200 {
        let entity = &world.entities[&unit];
        if entity.active_mode.is_some() && entity.channeling_remaining_ticks == 0 {
            return Ok((world, unit, spiner));
        }
        run(&mut world, 1);
    }
    Err("the unit never burrowed".into())
}

/// Life and shields of `id`, 0 once it is gone.
fn vitals(world: &SimWorld, id: EntityId) -> SimScalar {
    world
        .entities
        .get(&id)
        .map_or(SimScalar::ZERO, |entity| entity.hp + entity.shields)
}

/// The unit's centre distance to an enemy of `kind` whose edge lies `edge` from its edge.
fn centre_at(world: &SimWorld, unit: EntityId, kind: UnitTypeId, edge: SimScalar) -> SimScalar {
    let own = world
        .catalog
        .get(world.entities[&unit].unit_type_id)
        .map_or(SimScalar::ZERO, |arch| arch.collision_radius);
    let theirs = world
        .catalog
        .get(kind)
        .map_or(SimScalar::ZERO, |arch| arch.collision_radius);
    edge + own + theirs
}

/// Orders the burrowed `unit` at an enemy held `primary_at` east of it (centre distance) and
/// lets one line run; `others` are enemies held at their centre distances east of it on the
/// line, `moves` relocations (index into `others`, new centre distance) applied right after the
/// line is released. Returns the searches the line was laid out with and whether each other
/// enemy was struck.
fn one_line(
    world: &mut SimWorld,
    unit: EntityId,
    primary_at: SimScalar,
    others: &[SimScalar],
    moves: &[(usize, SimScalar)],
) -> Result<(usize, Vec<bool>), Box<dyn Error>> {
    let kind = ground_kind(world)?;
    let origin = world.entities[&unit].position;
    let east = |distance: SimScalar| origin + SimVec2::new(distance, SimScalar::ZERO);
    let primary = world.spawn_unit(kind, THEM, east(primary_at))?;
    hold(world, primary)?;
    let mut ids = Vec::new();
    for (row, &distance) in (0_i32..).zip(others) {
        // Spawned off the line, then placed: spawning onto a crowded line may nudge them.
        let id = world.spawn_unit(kind, THEM, SimVec2::from_i32(40, 4 + 4 * row))?;
        world.entities.get_mut(&id).ok_or("spawned")?.position = east(distance);
        hold(world, id)?;
        ids.push(id);
    }
    let full: Vec<SimScalar> = ids.iter().map(|&id| vitals(world, id)).collect();
    let attack = UnitOrder::AttackTarget {
        target: primary,
        origin: sim_types::AttackOrigin::Explicit,
    };
    step(world, ME, vec![(unit, attack)]);
    let mut searches = None;
    for _ in 0..120 {
        if let Some(line) = world.entities[&unit].pending_line.as_ref() {
            searches = Some(line.points.len() + 1);
            break;
        }
        run(world, 1);
    }
    let searches = searches.ok_or("the unit released a line")?;
    for &(index, distance) in moves {
        world.entities.get_mut(&ids[index]).ok_or("moved")?.position = east(distance);
    }
    // The line runs out within two ticks a search; stop before a second line.
    let mut ticks = 0;
    while world.entities[&unit].pending_line.is_some() {
        run(world, 1);
        ticks += 1;
        if ticks > 40 {
            return Err("the line never ended".into());
        }
    }
    let struck = ids
        .iter()
        .zip(&full)
        .map(|(&id, &before)| vitals(world, id) < before)
        .collect();
    Ok((searches, struck))
}

/// P-6 and P-15 (B-353): researched, the burrowed unit attacking an enemy at its researched
/// range runs its count plus two searches and strikes a second enemy on the line at centre
/// distance 10.5, and its published line spans that many searches; unresearched it runs its
/// count and the line's view ends at the count's offset.
#[test]
fn p6_seismic_spines_lengthens_the_line() -> TestResult {
    for researched in [false, true] {
        let (mut world, unit, spiner) = burrowed(researched)?;
        let extra = if researched { 2 } else { 0 };
        let runs = usize::from(spiner.count()? + extra);
        let (searches, struck) = one_line(&mut world, unit, s(6.0), &[s(10.5)], &[])?;
        assert_eq!(searches, runs, "researched {researched}");
        assert_eq!(
            struck,
            [researched],
            "researched {researched}: the enemy at 10.5"
        );
        // P-15: the line view of the next line (laid out on its release) spans `runs`.
        let attack = UnitOrder::AttackTarget {
            target: world
                .entities
                .iter()
                .find(|(_, entity)| entity.owner == THEM && entity.is_alive())
                .map(|(&id, _)| id)
                .ok_or("an enemy")?,
            origin: sim_types::AttackOrigin::Explicit,
        };
        step(&mut world, ME, vec![(unit, attack)]);
        let mut view = None;
        for _ in 0..80 {
            if let Some(line) = world.entities[&unit].pending_line.as_ref() {
                view = Some(line.view);
                break;
            }
            run(&mut world, 1);
        }
        let view = view.ok_or("a second line")?;
        assert_eq!(usize::from(view.count), runs);
        let (from, to, spacing) = view.line.ok_or("a line view")?;
        assert_eq!(
            from.distance(to),
            SimScalar::from_num(runs) * spacing,
            "the drawn line ends at the last search it runs"
        );
    }
    Ok(())
}

/// P-7 (B-354): unresearched, attacking an enemy at 6, a second enemy on the line whose centre
/// lies exactly the range plus both radii away is struck, and one a fixed-point step farther
/// (still inside the last search's reach) is not; researched, the bound is the researched
/// range plus both radii.
#[test]
fn p7_a_search_strikes_only_inside_the_weapon_range() -> TestResult {
    for researched in [false, true] {
        let (mut world, unit, spiner) = burrowed(researched)?;
        let kind = ground_kind(&world)?;
        let range = spiner.weapon.max_range + if researched { s(2.0) } else { s(0.0) };
        let bound = centre_at(&world, unit, kind, range);
        // Both lie within the reach of the line's last search: its offset plus the zone.
        let (_, struck) = one_line(&mut world, unit, s(6.0), &[bound, bound + step_size()], &[])?;
        assert_eq!(
            struck,
            [true, false],
            "researched {researched}: bound {bound}"
        );
    }
    Ok(())
}

/// P-8 (U-35): each search reads the range at its own tick: an enemy moved into range after the
/// line's release, ahead of the searches still to come, is struck; one moved out of range (but
/// still inside a later search's reach) is not.
#[test]
fn p8_each_search_reads_the_range_at_its_tick() -> TestResult {
    let (mut world, unit, spiner) = burrowed(false)?;
    let kind = ground_kind(&world)?;
    let bound = centre_at(&world, unit, kind, spiner.weapon.max_range);
    let inside = s(7.5);
    let outside_but_searched = bound + s(0.25);
    let (_, struck) = one_line(
        &mut world,
        unit,
        s(6.0),
        &[s(30.0), inside],
        &[(0, inside), (1, outside_but_searched)],
    )?;
    assert_eq!(struck, [true, false]);
    Ok(())
}

/// P-11 (its half): Seismic Spines is admitted, charged its authored cost and completed after
/// its authored time through the production queue.
#[test]
fn p11_seismic_spines_is_researched_like_any_other() -> TestResult {
    let world = flat(11)?;
    let spiner = Spiner::find(&world)?;
    let upgrade = world
        .upgrade_catalog
        .get_by_slug(&spiner.upgrade)
        .ok_or("the upgrade")?;
    let (minerals, gas, updates) = research_through_the_tick(&spiner.upgrade)?;
    assert_eq!((minerals, gas), (upgrade.mineral_cost, upgrade.gas_cost));
    assert!(updates.abs_diff(upgrade.research_ticks) <= 1);
    Ok(())
}

/// P-12: the researched line and zone worlds (P-2's and P-7's) end on the same checksum under
/// movement-order rotations 0, 1 and 7.
#[test]
fn p12_rotations_agree_on_the_researched_worlds() -> TestResult {
    let mut lines = Vec::new();
    let mut zones = Vec::new();
    for rotation in [0, 1, 7] {
        let (mut world, unit, spiner) = burrowed(true)?;
        world.set_movement_order_rotation(rotation);
        let kind = ground_kind(&world)?;
        let bound = centre_at(&world, unit, kind, spiner.weapon.max_range + s(2.0));
        one_line(&mut world, unit, s(6.0), &[bound, bound + step_size()], &[])?;
        lines.push(world.compute_checksum());

        let point = SimVec2::from_i32(32, 32);
        let probe = Bastion::find(&flat(2)?)?;
        let stand =
            probe.cast_range() + cast_delta(&flat(2)?, &probe)? + probe.arch.collision_radius;
        let (mut world, unit, _) = settled(true, point, stand, stand)?;
        world.set_movement_order_rotation(rotation);
        let at = world.entities[&unit].position + SimVec2::new(s(12.0), SimScalar::ZERO);
        let enemy = world.spawn_unit(kind, THEM, at)?;
        hold(&mut world, enemy)?;
        run(&mut world, 120);
        zones.push(world.compute_checksum());
    }
    assert!(lines.windows(2).all(|pair| pair[0] == pair[1]), "{lines:?}");
    assert!(zones.windows(2).all(|pair| pair[0] == pair[1]), "{zones:?}");
    Ok(())
}
