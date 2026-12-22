//! What must not hold an army up: flyers it cannot hit, and gates without power.
//!
//! # Responsibility
//! A flyer parked beside the base neither draws the army nor keeps the wave from leaving, a player
//! whose power is gone makes an army again.
//!
//! # How it fits
//! A part of `match_tests.rs`. Kinds are chosen by what the catalog says they can do.
//!
//! # Invariants
//! - The situations are set up by hand; what follows is played through commands.

use crate::arena::{assets_root, loadouts, map_with_free_fields, AnyError, Arena};
use crate::raid::hall_of;
use crate::{all, army_kinds, muster, places, replay_with, stay_home, TestResult, AWAY, HOME};
use opponent::ScriptLibrary;
use sim_core::UnitArchetype;
use sim_types::{MoverType, PlayerSlot, ResourceKind, SimScalar, SimVec2, UnitTypeId};

/// A loadout and a fighter of its army that cannot hit a flyer.
fn ground_only() -> Result<(String, UnitTypeId), AnyError> {
    for loadout in loadouts()? {
        let arena = Arena::new([&loadout, &loadout], &[0], 1)?;
        for kind in army_kinds(&arena)? {
            let archetype = arena.world.catalog.get(kind)?;
            if archetype
                .stance_weapon_against(None, MoverType::Air)
                .is_none()
            {
                return Ok((loadout, kind));
            }
        }
    }
    Err("some army has a unit without a weapon against flyers".into())
}

#[test]
fn a_flyer_nobody_can_hit_does_not_stop_the_attack() -> TestResult {
    let (loadout, fighter) = ground_only()?;
    all(&[false, true], |armed| {
        let mut arena = Arena::new([&loadout, &loadout], &[0], 5)?;
        replay_with(&mut arena, |script| {
            stay_home(script);
            // Whatever has gathered leaves then; until then the flyer can draw it away.
            script.attack.patience_ticks = 700;
            script.workers = 6;
            script.goals.clear();
        })?;
        let is_flyer = |kind: &&UnitArchetype| {
            kind.default_locomotion.mover_type == MoverType::Air
                && kind.shape.footprint().is_none()
                && kind.stance_armed(None) == *armed
                && kind.supply_cost.is_zero() != *armed
        };
        let flyer = arena.world.catalog.archetypes().find(is_flyer);
        let flyer = flyer.ok_or("the catalog has such a flyer")?.unit_type_id;
        let home = hall_of(&arena.world, HOME).ok_or("a hall")?;
        // Out of the way of the gathering point, which lies towards the enemy.
        let beside = home + SimVec2::from_i32(-7, 0);
        arena.world.spawn_unit(flyer, AWAY, beside)?;
        let army = muster(
            &mut arena,
            HOME,
            fighter,
            12,
            home + SimVec2::from_i32(9, 3),
        )?;
        let out = |arena: &Arena| {
            let far = SimScalar::from_i32(24);
            let places = places(arena, &army);
            places.iter().filter(|at| at.distance(home) > far).count()
        };
        arena.play_until(2_500, |arena| out(arena) >= 6)?;
        let places = places(&arena, &army);
        assert!(out(&arena) >= 6, "{loadout}, armed {armed}: {places:?}");
        Ok(())
    })
}

/// Hall and power sources gone, or the sources alone: the player makes a producer that works.
#[test]
fn a_player_without_power_makes_an_army_again() -> TestResult {
    let library = ScriptLibrary::load(&assets_root())?;
    let powered = library.scripts().iter().find_map(|entry| {
        let script = &entry.script;
        let world = Arena::new([&script.loadout; 2], &[], 1).ok()?.world;
        let provider = world.catalog.get_by_slug(&script.supply_provider)?;
        let is_source = !provider.capabilities.power_sources.is_empty();
        is_source.then(|| (script.loadout.clone(), provider.unit_type_id))
    });
    let (loadout, provider) = powered.ok_or("some script's provider gives power")?;
    all(&[false, true], |hall_falls| {
        let mut arena = Arena::on(&map_with_free_fields()?, [&loadout; 2], &[0], 3)?;
        replay_with(&mut arena, |script| {
            stay_home(script);
            // The hall, a source and one producer: the goals are met, power or not.
            script.goals.truncate(3);
        })?;
        let works = |arena: &Arena| {
            let own = arena.world.entities.values().filter(|e| e.owner == HOME);
            let mut own = own.filter(|e| e.is_completed && !arena.world.is_unpowered(e.id));
            own.any(|e| {
                let kind = arena.world.catalog.get(e.unit_type_id);
                kind.is_ok_and(|kind| {
                    !kind.trains_units.is_empty() && !kind.capabilities.is_resource_dropoff
                })
            })
        };
        arena.play_until(6_000, works)?;
        assert!(works(&arena), "{}", arena.census(HOME));
        let home = hall_of(&arena.world, HOME).ok_or("a hall")?;
        if *hall_falls {
            second_hall(&mut arena, home)?;
        }
        for unit in arena.world.entities.values_mut() {
            let is_hall = *hall_falls && unit.position == home;
            if unit.owner == HOME && (unit.unit_type_id == provider || is_hall) {
                unit.hp = SimScalar::ZERO;
            }
        }
        arena.world.player_resources[PlayerSlot::ALL[0]].minerals = 500;
        let now = arena.world.current_tick;
        arena.play_until(now + 50, |_| false)?;
        assert!(!works(&arena), "the power is gone");
        arena.play_until(now + 5_000, works)?;
        assert!(works(&arena), "{hall_falls}: {}", arena.census(HOME));
        Ok(())
    })
}

/// Gives slot 0 a finished hall at the resource field nearest `home`.
fn second_hall(arena: &mut Arena, home: SimVec2) -> TestResult {
    let kind = arena.world.entities.values().find(|e| e.position == home);
    let kind = kind.ok_or("the hall stands")?.unit_type_id;
    let nodes = arena.world.map.resources().iter();
    let minerals = nodes.filter(|node| node.kind == ResourceKind::Mineral);
    let mut far: Vec<SimVec2> = minerals
        .map(|node| node.pos)
        .filter(|place| place.distance(home) > SimScalar::from_i32(16))
        .collect();
    far.sort_by_key(|place| (place.distance_sq(home), place.x, place.y));
    let nearest = *far.first().ok_or("a second field")?;
    let (x, y) = (nearest.x.saturating_to_u32(), nearest.y.saturating_to_u32());
    let around = |middle: u32| middle.saturating_sub(12)..middle + 8;
    let site = around(y)
        .flat_map(|y| around(x).map(move |x| (x, y)))
        .filter(|&(x, y)| arena.world.preview_site(HOME, kind, x, y).is_ok())
        .min_by_key(|&(cx, cy)| (cx.abs_diff(x) + cy.abs_diff(y), cx, cy));
    let (x, y) = site.ok_or("room for a hall")?;
    arena.world.spawn_structure(kind, HOME, x, y)?;
    Ok(())
}
