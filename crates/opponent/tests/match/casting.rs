//! What the army does with its abilities.
//!
//! # Responsibility
//! Each rule of the crate's `casting` module in a small scene: a stance that strikes farther, a
//! boost paid with life, a helping aura and area damage; a shipped army brings its aura and casts it; a wave leaves nobody dug in behind, nothing is cast at what is hidden, and the
//! weakest level casts nothing.
//!
//! # How it fits
//! A part of `match_tests.rs`. Units and abilities are chosen by what the catalog says they do.
//!
//! # Invariants
//! - The situations are set up by hand; what follows is played through commands.

use crate::arena::{assets_root, loadouts, shipped_map, AnyError, Arena};
use crate::raid::hall_of;
use crate::{
    all, army_kinds, march_now, muster, replay_with, stay_home, TestResult, AWAY, DUEL_LIMIT, HOME,
};
use opponent::{CastingPlan, LevelSet, ScriptLibrary};
use sim_core::catalog::EffectNode;
use sim_core::UnitArchetype;
use sim_types::{
    AbilityEffectSpec, AbilityTargetKind, EntityId, FilterAlliance, ForceView, ModeDirection,
    MoverType, PlayerCommand, PlayerSlot, SimScalar, SimVec2, Supply, UnitOrder, UnitTypeId,
};

const PLAN: CastingPlan = CastingPlan {
    reaction_ticks: 12,
    least_enemy: 3,
    linger_ticks: 50,
    helped: 4,
    area_worth: 4,
};

/// Where a scene plays: beside the hall, clear of the minerals.
const BESIDE: SimVec2 = SimVec2::from_i32(9, 3);

/// A match of the first loadout with a unit that can be boosted, whose slot 0 stays at home, makes
/// next to nothing and casts by [`PLAN`]; and the place beside its hall.
fn scene() -> Result<(Arena, SimVec2), AnyError> {
    for loadout in loadouts()? {
        let mut arena = Arena::new([&loadout, &loadout], &[0], 5)?;
        if kind_of(&arena, |kind| kind.capabilities.overclock.is_some()).is_err() {
            continue;
        }
        replay_with(&mut arena, |script| {
            stay_home(script);
            script.workers = 6;
            script.goals.clear();
            script.casting = Some(PLAN);
        })?;
        let place = hall_of(&arena.world, HOME).ok_or("a hall")? + BESIDE;
        return Ok((arena, place));
    }
    Err("some army can be boosted".into())
}

/// The first type of slot 0's army that `is_wanted`.
fn kind_of(
    arena: &Arena,
    is_wanted: impl Fn(&UnitArchetype) -> bool,
) -> Result<UnitTypeId, AnyError> {
    for kind in army_kinds(arena)? {
        if is_wanted(arena.world.catalog.get(kind)?) {
            return Ok(kind);
        }
    }
    Err("the army has such a unit".into())
}

fn digs_in(kind: &UnitArchetype) -> bool {
    kind.modes
        .iter()
        .any(|mode| mode.is_immobile && !mode.burrowed)
}

const fn is_cast(order: &UnitOrder) -> bool {
    matches!(
        order,
        UnitOrder::UseStim | UnitOrder::CastAbility { .. } | UnitOrder::SwitchMode { .. }
    )
}

/// Plays `ticks` and returns slot 0's casts, each with its tick.
fn casts(arena: &mut Arena, ticks: u32) -> Result<Vec<(u32, PlayerCommand)>, AnyError> {
    let mut found = Vec::new();
    for _ in 0..ticks {
        arena.decide();
        let ordered = arena.ordered().iter();
        let own = ordered.filter(|command| command.player_id == HOME && is_cast(&command.order));
        found.extend(own.map(|command| (arena.world.current_tick, command.clone())));
        arena.step()?;
    }
    assert_eq!(arena.refusals, Vec::<String>::new());
    Ok(found)
}

fn directions(casts: &[(u32, PlayerCommand)]) -> Vec<ModeDirection> {
    let commands = casts.iter().map(|(_, command)| command);
    commands.filter_map(direction_of).collect()
}

const fn direction_of(command: &PlayerCommand) -> Option<ModeDirection> {
    match command.order {
        UnitOrder::SwitchMode { direction, .. } => Some(direction),
        _ => None,
    }
}

fn kill(arena: &mut Arena, units: &[EntityId]) {
    for unit in units {
        if let Some(entity) = arena.world.entities.get_mut(unit) {
            entity.hp = SimScalar::ZERO;
        }
    }
}

/// Unlocks the ability `name` of `kind` for slot 0.
fn unlock(arena: &mut Arena, kind: UnitTypeId, name: &str) -> TestResult {
    let slug = arena.world.catalog.get(kind)?.slug.clone();
    let upgrades = &mut arena.world.player_upgrades[PlayerSlot::ALL[0]];
    let unlocked = upgrades.unlocked_abilities.entry(slug).or_default();
    unlocked.insert(name.to_owned());
    Ok(())
}

#[test]
fn a_unit_digs_in_against_enemies_and_out_when_they_are_gone() -> TestResult {
    let (mut arena, place) = scene()?;
    let digger = kind_of(&arena, digs_in)?;
    let fighter = kind_of(&arena, |kind| kind.capabilities.overclock.is_some())?;
    muster(&mut arena, HOME, digger, 1, place)?;
    assert_eq!(directions(&casts(&mut arena, 100)?), [], "nobody is there");
    let enemies = muster(
        &mut arena,
        AWAY,
        fighter,
        6,
        place + SimVec2::from_i32(0, 9),
    )?;
    let since = arena.world.current_tick;
    let dug = casts(&mut arena, 60)?;
    assert_eq!(directions(&dug), [ModeDirection::Enter]);
    assert!(dug[0].0 >= since + PLAN.reaction_ticks, "it takes a moment");
    kill(&mut arena, &enemies);
    let out = casts(&mut arena, 300)?;
    assert_eq!(directions(&out), [ModeDirection::Leave]);
    Ok(())
}

/// A boost needs its research, a real enemy and a unit that can spare the life, and is not taken
/// again while it lasts.
#[test]
fn infantry_is_boosted_for_a_fight_it_can_afford() -> TestResult {
    let boosts = |unlocked: bool, enemies: i32, hurt: bool| -> Result<usize, AnyError> {
        let (mut arena, place) = scene()?;
        let fighter = kind_of(&arena, |kind| kind.capabilities.overclock.is_some())?;
        let archetype = arena.world.catalog.get(fighter)?;
        let life = archetype.max_hp;
        let ticks = archetype
            .capabilities
            .overclock
            .ok_or("chosen so")?
            .duration_ticks;
        if unlocked {
            unlock(&mut arena, fighter, "overclock")?;
        }
        let own = muster(&mut arena, HOME, fighter, 1, place)?;
        let foes = muster(
            &mut arena,
            AWAY,
            fighter,
            enemies,
            place + SimVec2::from_i32(0, 6),
        )?;
        // Healed on every tick, so that both sides live through the scene.
        let mut taken = 0;
        for _ in 0..ticks / 4 {
            for unit in own.iter().chain(&foes) {
                let entity = arena.world.entities.get_mut(unit).ok_or("it lives")?;
                let half = life * SimScalar::HALF;
                entity.hp = if hurt && *unit == own[0] { half } else { life };
            }
            taken += casts(&mut arena, 1)?
                .iter()
                .filter(|(_, command)| command.order == UnitOrder::UseStim)
                .count();
        }
        Ok(taken)
    };
    assert_eq!(boosts(true, 6, false)?, 1);
    assert_eq!(boosts(false, 6, false)?, 0, "without the research");
    assert_eq!(boosts(true, 1, false)?, 0, "for a scout");
    assert_eq!(boosts(true, 6, true)?, 0, "with half its life");
    Ok(())
}

/// A unit with an ability of target kind `target` that runs a search over `alliance` again and
/// again, and that ability's name.
fn searcher(
    arena: &Arena,
    target: AbilityTargetKind,
    alliance: FilterAlliance,
    pulses: bool,
) -> Result<(UnitTypeId, String), AnyError> {
    let spells = arena.world.catalog.spells();
    let fits = |name: &str| {
        let root = spells.effect_id(name).and_then(|id| spells.node(id));
        let Some(EffectNode::Persistent { periodic, .. }) = root.map(|node| node.kind) else {
            return false;
        };
        let search = periodic.and_then(|id| spells.node(id));
        let Some(EffectNode::Search { filter, child, .. }) = search.map(|node| node.kind) else {
            return false;
        };
        let status = match spells.node(child).map(|node| node.kind) {
            Some(EffectNode::ApplyStatus { status, .. }) => spells.status(status),
            _ => None,
        };
        filter.alliance == alliance
            && status.is_some_and(|status| status.periodic_effect.is_some() == pulses)
    };
    let found = arena.world.catalog.archetypes().find_map(|kind| {
        let ability = kind.abilities.iter().find(|ability| {
            ability.target_kind == target
                && matches!(&ability.effect, AbilityEffectSpec::Effect(name) if fits(name))
        })?;
        Some((kind.unit_type_id, ability.name.clone()))
    });
    found.ok_or_else(|| "the catalog has such a spell".into())
}

/// `count` casters of slot 0 around `place` with all their energy.
fn casters(
    arena: &mut Arena,
    kind: UnitTypeId,
    count: i32,
    place: SimVec2,
) -> Result<Vec<EntityId>, AnyError> {
    let energy = arena.world.catalog.get(kind)?.max_energy;
    let units = muster(arena, HOME, kind, count, place)?;
    for unit in &units {
        let entity = arena.world.entities.get_mut(unit).ok_or("just made")?;
        entity.energy = energy;
    }
    Ok(units)
}

#[test]
fn area_damage_strikes_a_group_once_and_spares_its_own() -> TestResult {
    let thrown = |own_amid: bool, enemies: i32| -> Result<(usize, bool), AnyError> {
        let (mut arena, place) = scene()?;
        let (kind, name) = searcher(
            &arena,
            AbilityTargetKind::TargetPosition,
            FilterAlliance::Any,
            true,
        )?;
        unlock(&mut arena, kind, &name)?;
        let fighter = kind_of(&arena, |kind| kind.capabilities.overclock.is_some())?;
        casters(&mut arena, kind, 2, place)?;
        let there = place + SimVec2::from_i32(0, 8);
        muster(&mut arena, AWAY, fighter, enemies, there)?;
        if own_amid {
            for row in 0..3 {
                let row = there + SimVec2::from_i32(0, row);
                muster(&mut arena, HOME, fighter, 8, row)?;
            }
        }
        let cast = casts(&mut arena, 40)?;
        let aimed = cast.iter().all(|(_, command)| {
            matches!(command.order, UnitOrder::CastAbility { target_pos: Some(at), .. }
                if at.distance(there) <= SimScalar::from_i32(6))
        });
        Ok((cast.len(), aimed))
    };
    let (count, aimed) = thrown(false, 16)?;
    assert!(aimed && count >= 1, "{count} casts");
    assert!(count <= 2, "one caster for each spot, not {count} casts");
    assert_eq!(thrown(true, 16)?.0, 0, "its own units stand there");
    assert_eq!(thrown(false, 2)?.0, 0, "two are not worth it");
    Ok(())
}

#[test]
fn one_of_two_casters_shields_a_group_against_shooters() -> TestResult {
    let shields = |friends: i32, enemies: i32| -> Result<usize, AnyError> {
        let (mut arena, place) = scene()?;
        let (kind, _) = searcher(
            &arena,
            AbilityTargetKind::InstantSelf,
            FilterAlliance::Friendly,
            false,
        )?;
        let shooter = kind_of(&arena, |kind| kind.capabilities.overclock.is_some())?;
        casters(&mut arena, kind, 2, place)?;
        muster(
            &mut arena,
            HOME,
            shooter,
            friends,
            place + SimVec2::from_i32(0, 1),
        )?;
        muster(
            &mut arena,
            AWAY,
            shooter,
            enemies,
            place + SimVec2::from_i32(0, 8),
        )?;
        Ok(casts(&mut arena, 40)?.len())
    };
    assert_eq!(shields(6, 8)?, 1);
    assert_eq!(shields(1, 8)?, 0, "for too few");
    assert_eq!(shields(6, 1)?, 0, "against one");
    Ok(())
}

/// Every shipped army with an aura shields itself by its own plan: the caster joins once a first
/// wave stands without it, and one of two casts for a group under fire.
#[test]
fn a_shipped_army_brings_its_aura_late_and_casts_it_once() -> TestResult {
    let mut found = 0;
    for loadout in loadouts()? {
        let mut arena = Arena::new([&loadout, &loadout], &[0], 5)?;
        let Ok((caster, _)) = searcher(
            &arena,
            AbilityTargetKind::InstantSelf,
            FilterAlliance::Friendly,
            false,
        ) else {
            continue;
        };
        let army = army_kinds(&arena)?;
        if !army.contains(&caster) {
            continue;
        }
        found += 1;
        let library = ScriptLibrary::load(&assets_root())?;
        let entry = library.for_loadout(&loadout).next().ok_or("a script")?;
        let first_wave = entry.script.attack.first_wave;

        replay_with(&mut arena, stay_home)?;
        let ordered = |arena: &Arena| {
            let mut orders = arena.ordered().iter().map(|command| &command.order);
            orders.any(|order| *order == UnitOrder::Produce { unit_type: caster })
        };
        while !ordered(&arena) {
            assert!(arena.world.current_tick < 20_000, "{}", arena.census(HOME));
            arena.step()?;
            arena.decide();
        }
        let standing = arena.world.entities.values().filter(|unit| {
            let kind = arena.world.catalog.get(unit.unit_type_id);
            unit.owner == HOME && kind.is_ok_and(|kind| army.contains(&kind.unit_type_id))
        });
        let supply = standing.filter_map(|unit| {
            let kind = arena.world.catalog.get(unit.unit_type_id).ok()?;
            Some(kind.supply_cost.halves())
        });
        let supply: u32 = supply.sum();
        assert!(
            supply >= Supply::whole(first_wave).halves(),
            "{}",
            arena.census(HOME)
        );

        let mut arena = Arena::new([&loadout, &loadout], &[0], 5)?;
        replay_with(&mut arena, |script| {
            stay_home(script);
            script.workers = 6;
            script.goals.clear();
        })?;
        let place = hall_of(&arena.world, HOME).ok_or("a hall")? + BESIDE;
        let shooter = kind_of(&arena, |kind| {
            let weapon = kind.stance_weapon_against(None, MoverType::Ground);
            kind.unit_type_id != caster && weapon.is_some_and(|weapon| !weapon.melee)
        })?;
        casters(&mut arena, caster, 2, place)?;
        let (near, far) = (SimVec2::from_i32(0, 1), SimVec2::from_i32(0, 8));
        muster(&mut arena, HOME, shooter, 5, place + near)?;
        muster(&mut arena, AWAY, shooter, 5, place + far)?;
        assert_eq!(casts(&mut arena, 60)?.len(), 1, "{loadout}");
    }
    assert!(found > 0, "some shipped army has an aura");
    Ok(())
}

/// Cloaked enemies in reach, which a detector would show, are not known, so nothing is cast.
#[test]
fn nothing_is_cast_at_hidden_enemies() -> TestResult {
    let (mut arena, place) = scene()?;
    let digger = kind_of(&arena, digs_in)?;
    let hidden = arena.world.catalog.archetypes().find(|kind| {
        kind.permanently_cloaked
            && kind.stance_armed(None)
            && kind.default_locomotion.mover_type != MoverType::Air
    });
    let hidden = hidden.ok_or("the catalog has such a unit")?.unit_type_id;
    muster(&mut arena, HOME, digger, 2, place)?;
    muster(&mut arena, AWAY, hidden, 6, place + SimVec2::from_i32(0, 9))?;
    // They stand beyond their own scan range and do not strike, which would show them.
    let mut view = ForceView::default();
    for _ in 0..60 {
        arena.world.write_force_view(HOME, &mut view);
        assert_eq!(view.others, [], "they stay hidden");
        assert_eq!(casts(&mut arena, 1)?, []);
    }
    Ok(())
}

/// The unit dug in with a wave that turns back gets out and comes home, enemies in reach or not.
#[test]
fn a_dug_in_unit_is_not_left_behind_by_its_wave() -> TestResult {
    let (mut arena, place) = scene()?;
    replay_with(&mut arena, |script| {
        march_now(script);
        script.workers = 6;
        script.goals.clear();
        script.attack.patience_ticks = u32::MAX;
        script.casting = Some(PLAN);
    })?;
    let digger = kind_of(&arena, digs_in)?;
    let fighter = kind_of(&arena, |kind| kind.capabilities.overclock.is_some())?;
    let home = hall_of(&arena.world, HOME).ok_or("a hall")?;
    let enemy = hall_of(&arena.world, AWAY).ok_or("a hall")?;
    let wave = muster(&mut arena, HOME, digger, 5, place)?;
    muster(
        &mut arena,
        AWAY,
        fighter,
        6,
        enemy + SimVec2::from_i32(-10, 0),
    )?;
    let mut dug = Vec::new();
    while dug.is_empty() && arena.world.current_tick < 3_000 {
        dug = casts(&mut arena, 1)?;
    }
    let (_, command) = dug
        .first()
        .ok_or("the wave digs in before the enemy base")?;
    let unit = command.entities[0];
    casts(&mut arena, 100)?;
    let at = arena.world.entities[&unit].position;
    assert!(at.distance(home) > SimScalar::from_i32(20));
    muster(&mut arena, AWAY, fighter, 48, at + SimVec2::from_i32(9, -3))?;
    let mut left = false;
    for _ in 0..1_500 {
        // The wave lives through what would else kill it.
        for own in &wave {
            if let Some(entity) = arena.world.entities.get_mut(own) {
                entity.hp = SimScalar::from_i32(150);
            }
        }
        let cast = casts(&mut arena, 1)?;
        left |= cast.iter().any(|(_, command)| {
            command.entities.contains(&unit) && direction_of(command) == Some(ModeDirection::Leave)
        });
        if left && arena.world.entities[&unit].position.distance(home) < SimScalar::from_i32(16) {
            return Ok(());
        }
    }
    Err(format!(
        "got out: {left}, stands at {:?}",
        arena.world.entities[&unit].position
    )
    .into())
}

/// The strongest level uses every ability its army has, the weakest none, and nothing is refused.
/// The first is a whole match; the second, between equals, lasts until both abilities were used.
#[test]
fn the_strongest_level_casts_and_the_weakest_does_not() -> TestResult {
    let levels = LevelSet::load(&assets_root())?;
    let [weakest, .., strongest] = levels.levels() else {
        return Err("two levels ship".into());
    };
    let loadout = scene()?.0.loadouts[0].clone();
    let map = shipped_map()?;
    all(&[weakest, strongest], |level| {
        let words = [level.slug.as_str(), strongest.slug.as_str()];
        let mut arena = Arena::at_levels(&map, [&loadout, &loadout], &[0, 1], words, 3)?;
        let is_whole = level.slug == weakest.slug;
        // By player: switches of stance, boosts.
        let mut counts = [[0_u32; 2]; 2];
        let has_both = |counts: &[u32; 2]| counts.iter().all(|&count| count > 0);
        while !arena.is_over()
            && arena.world.current_tick < DUEL_LIMIT
            && (is_whole || !counts.iter().any(has_both))
        {
            arena.decide();
            let ordered = arena.ordered().iter();
            for command in ordered.filter(|command| is_cast(&command.order)) {
                let is_boost = usize::from(command.order == UnitOrder::UseStim);
                counts[usize::from(command.player_id == AWAY)][is_boost] += 1;
            }
            arena.step()?;
        }
        if is_whole {
            assert!(arena.is_over(), "{}", arena.census(HOME));
            assert_eq!(counts[0], [0, 0], "the weakest level");
        } else {
            assert!(counts.iter().any(has_both), "{counts:?}");
        }
        assert_eq!(arena.refusals, Vec::<String>::new());
        Ok(())
    })
}
