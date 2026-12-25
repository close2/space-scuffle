//! Energy spent on faster production.
//!
//! # Responsibility
//! The rule of the crate's `quicken` module: a surge goes to the producer with the most work and is
//! not renewed while it runs, none is cast without the energy, and only the strongest level casts
//! any.
//!
//! # How it fits
//! A part of `match_tests.rs`. The hall and its ability are chosen by what the catalog says they do.
//!
//! # Invariants
//! - Only the hall's energy is set by hand; all else is played through commands.

use crate::arena::{assets_root, loadouts, shipped_map, AnyError, Arena};
use crate::{find, TestResult, HOME};
use opponent::LevelSet;
use sim_core::catalog::EffectNode;
use sim_core::UnitArchetype;
use sim_types::{AbilityEffectSpec, AbilityTargetKind, EntityId, PlayerView, SimScalar, UnitOrder};
use std::collections::BTreeMap;

/// How long the surge that `kind` casts at a structure lasts, in ticks, if it has one.
fn surge_ticks(arena: &Arena, kind: &UnitArchetype) -> Option<u32> {
    let spells = arena.world.catalog.spells();
    kind.abilities.iter().find_map(|ability| {
        let AbilityEffectSpec::Effect(name) = &ability.effect else {
            return None;
        };
        let EffectNode::ApplyStatus { status, .. } = spells.node(spells.effect_id(name)?)?.kind
        else {
            return None;
        };
        let status = &spells.status(status)?.spec;
        let is_surge = ability.target_kind == AbilityTargetKind::TargetEntity
            && status.production_rate_factor > SimScalar::ONE;
        is_surge.then(|| status.duration_ticks.saturating_to_u32())
    })
}

/// A match of slot 0 at `level` whose start hall casts a surge, against an idle player; that hall
/// and how long the surge lasts, in ticks.
fn scene(level: &str) -> Result<(Arena, EntityId, u32), AnyError> {
    let map = shipped_map()?;
    for loadout in loadouts()? {
        let arena = Arena::at_levels(&map, [&loadout, &loadout], &[0], [level, level], 5)?;
        let hall = find(&arena, HOME, |kind| kind.capabilities.is_resource_dropoff);
        let hall = hall.ok_or("a start has a hall")?;
        let kind = arena.world.entities[&hall].unit_type_id;
        if let Some(ticks) = surge_ticks(&arena, arena.world.catalog.get(kind)?) {
            return Ok((arena, hall, ticks));
        }
    }
    Err("some start hall casts a surge".into())
}

/// Plays one tick with `hall` at `energy` and returns the structures slot 0 casts at.
fn targets(arena: &mut Arena, hall: EntityId, energy: i32) -> Result<Vec<EntityId>, AnyError> {
    let caster = arena.world.entities.get_mut(&hall).ok_or("it stands")?;
    caster.energy = SimScalar::from_i32(energy);
    arena.decide();
    let casts = arena.ordered().iter();
    let found = casts.filter_map(|command| match command.order {
        UnitOrder::CastAbility { target_entity, .. } => target_entity,
        _ => None,
    });
    let found = found.collect();
    arena.step()?;
    assert_eq!(arena.refusals, Vec::<String>::new());
    Ok(found)
}

/// Over the first minutes of a match, with energy for a surge at any time: each goes to the
/// producer with the most work of those without one, and none is renewed. The same match again
/// ends in the same state.
#[test]
fn a_surge_goes_to_the_most_work_and_is_not_renewed() -> TestResult {
    let play = || -> Result<Vec<u64>, AnyError> {
        let (mut arena, hall, ticks) = scene("hard")?;
        for _ in 0..60 {
            assert_eq!(targets(&mut arena, hall, 0)?, [], "without energy");
        }
        let mut covered = BTreeMap::<EntityId, u32>::new();
        let (mut given, mut elsewhere) = (0, 0);
        let mut view = PlayerView::default();
        while arena.world.current_tick < 6_000 {
            arena.world.write_player_view(HOME, &mut view);
            let now = arena.world.current_tick;
            covered.retain(|_, until| *until > now);
            for target in targets(&mut arena, hall, 200)? {
                let work = |structure: EntityId| -> u32 {
                    let queue = view.queue_of(structure).into_iter();
                    let jobs = queue.flat_map(|queue| view.jobs_of(queue));
                    jobs.map(|job| job.remaining_ticks).sum()
                };
                let at_work = view.queues.iter().map(|queue| queue.entity);
                let open = at_work.filter(|other| !covered.contains_key(other));
                let most = open.map(work).max();
                assert_eq!(Some(work(target)), most, "at {now}");
                let running = covered.insert(target, now + ticks);
                assert_eq!(running, None, "renewed at {now}");
                given += 1;
                elsewhere += u32::from(target != hall);
            }
        }
        let shares = format!("{given} surges, {elsewhere} not at the hall");
        assert!(given >= 8 && elsewhere >= 4, "{shares}");
        Ok(arena.checksums)
    };
    assert_eq!(play()?, play()?);
    Ok(())
}

#[test]
fn only_the_strongest_level_speeds_its_production_up() -> TestResult {
    let levels = LevelSet::load(&assets_root())?;
    let strongest = levels.levels().last().ok_or("levels ship")?;
    for level in levels.levels() {
        let (mut arena, hall, _) = scene(&level.slug)?;
        let mut given = 0;
        for _ in 0..1_000 {
            given += targets(&mut arena, hall, 200)?.len();
        }
        let is_strongest = level.slug == strongest.slug;
        assert_eq!(given > 0, is_strongest, "{}: {given} surges", level.slug);
    }
    Ok(())
}
