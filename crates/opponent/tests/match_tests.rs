//! Whole headless matches: the opponent mines, builds, trains, attacks and wins.
//!
//! # Responsibility
//! The proof of plan `2026-12-21-scripted-opponent` §4 on the shipped maps, catalogs and scripts:
//! each script reaches its goals and beats an idle player, duels end in a result, bases and losses
//! are made good, raiders are met, waves close up and turn back, nothing hidden is known, and the
//! same match plays the same twice.
//!
//! # How it fits
//! Drives `support/arena.rs`; `match/` holds the parts about a base under attack,
//! about armies held up, about production sped up, about the match's countdowns, about giving up, and about the levels. These are long; `crates/gate/suites.ron` classes them as slow.
//!
//! # Invariants
//! - No command an opponent gives is refused in these matches, unless a test says why.

#[path = "support/arena.rs"]
mod arena;
#[path = "match/army.rs"]
mod army;
#[path = "match/casting.rs"]
mod casting;
#[path = "match/countdowns.rs"]
mod countdowns;
#[path = "match/home.rs"]
mod home;
#[path = "match/levels.rs"]
mod levels;
#[path = "support/newcomer.rs"]
mod newcomer;
#[path = "match/quicken.rs"]
mod quicken;
#[path = "support/raid.rs"]
mod raid;
#[path = "match/surrender.rs"]
mod surrender;

use arena::{
    assets_root, loadouts, map_named, map_with_free_fields, shipped_map, with_starts_swapped,
    AnyError, Arena,
};
use opponent::{
    ArmyFirst, Opponent, OpponentScript, ScriptGoal, ScriptLibrary, ScriptShare, Subject,
};
use sim_map::MapDocument;
use sim_types::{
    EntityId, ForceView, PlayerCommand, PlayerId, PlayerSlot, ResourceKind, SimScalar, SimVec2,
    UnitOrder, UnitTypeId,
};

type TestResult = Result<(), AnyError>;

const HOME: PlayerId = PlayerId(0);
const AWAY: PlayerId = PlayerId(1);

/// Ticks by which a script must have beaten an idle player: 10 minutes at 25 a second.
const IDLE_LIMIT: u32 = 15_000;

/// Ticks by which two scripts must have settled their match: 40 minutes.
const DUEL_LIMIT: u32 = 60_000;

/// Runs `play` on every item at once and returns the first failure.
fn all<T: Sync>(items: &[T], play: impl Fn(&T) -> TestResult + Sync) -> TestResult {
    std::thread::scope(|scope| {
        let runs: Vec<_> = items
            .iter()
            .map(|item| {
                let play = &play;
                scope.spawn(move || play(item))
            })
            .collect();
        runs.into_iter()
            .try_for_each(|run| run.join().map_err(|_| "a match thread panicked")?)
    })
}

/// The loadouts with a script of their own: one that plays another's script under its faction's
/// names adds only time to a long test.
fn distinct_loadouts() -> Result<Vec<String>, AnyError> {
    let library = ScriptLibrary::load(&assets_root())?;
    let numbers = |script: &OpponentScript| {
        let goals = script.goals.iter();
        let goals = goals.map(|goal| (goal.from_supply, goal.count, goal.new_base));
        let army = script.army.iter().map(|entry| entry.share);
        (script.workers, goals.collect(), army.collect())
    };
    let mut seen: Vec<(u32, Vec<_>, Vec<_>)> = Vec::new();
    let mut distinct = Vec::new();
    for entry in library.scripts() {
        let numbers = numbers(&entry.script);
        if !seen.contains(&numbers) {
            seen.push(numbers);
            distinct.push(entry.script.loadout.clone());
        }
    }
    Ok(distinct)
}

/// The lowest-ID living entity of `owner` for which `wanted` holds of its archetype.
fn find(
    arena: &Arena,
    owner: PlayerId,
    wanted: impl Fn(&sim_core::UnitArchetype) -> bool,
) -> Option<EntityId> {
    let world = &arena.world;
    let mut entities = world.entities.values();
    entities
        .find(|entity| {
            entity.owner == owner
                && entity.is_alive()
                && world.catalog.get(entity.unit_type_id).is_ok_and(&wanted)
        })
        .map(|entity| entity.id)
}

#[test]
fn every_script_beats_an_idle_player() -> TestResult {
    all(&distinct_loadouts()?, |loadout| {
        let mut arena = Arena::new([loadout, loadout], &[0], 11)?;
        arena.play_until(IDLE_LIMIT, |_| false)?;
        assert_eq!(
            arena.winner(),
            Some(HOME),
            "{loadout}: {}",
            arena.census(HOME)
        );
        assert!(arena.opponents[0].waves() >= 1);
        assert_eq!(arena.refusals, Vec::<String>::new(), "{loadout}");
        Ok(())
    })
}

/// Makes slot 0 of `arena` play its loadout's first script as `change` rewrites it.
fn replay_with(arena: &mut Arena, change: impl Fn(&mut OpponentScript)) -> TestResult {
    let library = ScriptLibrary::load(&assets_root())?;
    let mut script = library
        .for_loadout(&arena.loadouts[0])
        .next()
        .ok_or("the loadout has a script")?
        .script
        .clone();
    change(&mut script);
    let strategy = script.resolve_against(&arena.world.catalog, &arena.world.upgrade_catalog)?;
    let place = |arena: &Arena, player| -> Result<SimVec2, AnyError> {
        let hall = find(arena, player, |kind| kind.capabilities.is_resource_dropoff);
        Ok(arena.world.entities[&hall.ok_or("a start has a hall")?].position)
    };
    let (home, enemy) = (place(arena, HOME)?, place(arena, AWAY)?);
    arena.opponents = vec![Opponent::new(HOME, strategy, home, vec![enemy], 5)];
    Ok(())
}

/// Never attacks.
fn stay_home(script: &mut OpponentScript) {
    script.attack.first_wave = 200;
    script.attack.largest_wave = 200;
    script.attack.patience_ticks = u32::MAX;
}

/// The finished halls of `owner` farther from its `home` than any structure of the first base.
fn far_halls(arena: &Arena, owner: PlayerId, home: SimVec2) -> Vec<EntityId> {
    let world = &arena.world;
    let halls = world.entities.values().filter(|entity| {
        entity.owner == owner
            && entity.is_alive()
            && entity.position.distance(home) > SimScalar::from_i32(22)
            && world
                .catalog
                .get(entity.unit_type_id)
                .is_ok_and(|kind| kind.capabilities.is_resource_dropoff)
    });
    halls.map(|hall| hall.id).collect()
}

/// Without attacking, every script reaches its worker count and meets every goal it has, a second
/// base among them.
#[test]
fn every_script_reaches_its_workers_and_goals() -> TestResult {
    all(&distinct_loadouts()?, |loadout| {
        let mut arena = Arena::on(&map_with_free_fields()?, [loadout, loadout], &[0], 5)?;
        let library = ScriptLibrary::load(&assets_root())?;
        let entry = library.for_loadout(loadout).next().ok_or("listed above")?;
        let script = &entry.script;
        let strategy =
            script.resolve_against(&arena.world.catalog, &arena.world.upgrade_catalog)?;
        let hall = find(&arena, HOME, |kind| kind.capabilities.is_resource_dropoff)
            .ok_or("a start has a hall")?;
        let home = arena.world.entities[&hall].position;
        replay_with(&mut arena, stay_home)?;
        let unmet = |arena: &Arena| -> Option<String> {
            let own = |wanted: &dyn Fn(UnitTypeId) -> bool| {
                let mine = arena.world.entities.values().filter(|e| e.owner == HOME);
                mine.filter(|e| e.is_completed && wanted(e.unit_type_id))
                    .count()
            };
            if own(&|kind| kind == strategy.worker) < strategy.workers as usize {
                return Some("workers".to_owned());
            }
            let done = &arena.world.player_upgrades[PlayerSlot::ALL[0]].completed_upgrade_slugs;
            strategy.goals.iter().find_map(|goal| {
                let met = match goal.subject {
                    Subject::Type(_) if goal.new_base => !far_halls(arena, HOME, home).is_empty(),
                    Subject::Type(_) => {
                        own(&|kind| goal.counts.contains(&kind)) >= goal.count as usize
                    }
                    Subject::Upgrade(id) => arena
                        .world
                        .upgrade_catalog
                        .get_by_id(id)
                        .is_some_and(|upgrade| done.contains(&upgrade.slug)),
                };
                (!met).then(|| format!("{goal:?}"))
            })
        };
        arena.play_until(20_000, |arena| {
            arena.world.current_tick % 100 == 0 && unmet(arena).is_none()
        })?;
        assert_eq!(unmet(&arena), None, "{loadout}: {}", arena.census(HOME));
        let bank = &arena.world.player_resources[PlayerSlot::ALL[0]];
        assert!(bank.gas > 0, "{loadout} mines gas");
        let mut forces = ForceView::default();
        arena.world.write_force_view(HOME, &mut forces);
        let miners = forces.own.iter().filter(|unit| {
            unit.position.distance(home) > SimScalar::from_i32(22)
                && matches!(unit.order, Some(UnitOrder::Harvest { .. }))
        });
        assert!(miners.count() >= 8, "{loadout} staffs its second base");
        Ok(())
    })
}

/// Workers pause at the script's count until its army stands, and grow again from then on.
#[test]
fn workers_pause_for_the_army_and_then_grow() -> TestResult {
    const PAUSE: usize = 12;
    all(&distinct_loadouts()?, |loadout| {
        let mut arena = Arena::new([loadout, loadout], &[0], 5)?;
        let play = |arena: &mut Arena, army| {
            replay_with(arena, |script| {
                stay_home(script);
                script.army_first = Some(ArmyFirst { workers: 12, army });
            })
        };
        let workers = |arena: &Arena| {
            let mut forces = ForceView::default();
            arena.world.write_force_view(HOME, &mut forces);
            let gatherers = forces.own.iter().filter(|unit| {
                let kind = arena.world.catalog.get(unit.unit_type);
                kind.is_ok_and(|kind| kind.capabilities.harvester.is_some())
            });
            // One that turned into a foundation takes no orders and is none any more.
            let is_gathering =
                |order: &Option<UnitOrder>| matches!(order, Some(UnitOrder::Harvest { .. }));
            gatherers
                .filter(|unit| unit.commandable || is_gathering(&unit.order))
                .count()
        };
        // No army is ever that large.
        play(&mut arena, 200)?;
        arena.play_until(6_000, |arena| workers(arena) > PAUSE)?;
        assert!(
            workers(&arena) <= PAUSE,
            "{loadout}: {}",
            arena.census(HOME)
        );
        // The army trained meanwhile is large enough for this one.
        play(&mut arena, 2)?;
        arena.play_until(9_000, |arena| workers(arena) > PAUSE)?;
        assert!(workers(&arena) > PAUSE, "{loadout}: {}", arena.census(HOME));
        Ok(())
    })
}

/// Duels of three scripts end in a victory, one on each skirmish map; where there are free
/// fields, both sides take one. All pairings, both slots and several seeds are a sweep of the
/// `spar` example, too long for every run.
#[test]
fn scripts_play_their_duels_to_a_result() -> TestResult {
    let loadouts = loadouts()?;
    let [first, second, .., last] = loadouts.as_slice() else {
        return Err("three scripts ship".into());
    };
    let pairs = [
        (first, last, shipped_map()?),
        (second, first, map_with_free_fields()?),
        (last, second, map_named("twin_terraces")?),
    ];
    all(&pairs, |(first, second, map)| {
        let mut arena = Arena::on(map, [first, second], &[0, 1], 24)?;
        let homes = [hall_of(&arena, HOME)?, hall_of(&arena, AWAY)?];
        let has_fields = map.resources.len() > shipped_map()?.resources.len();
        let mut expanded = [!has_fields; 2];
        while !arena.is_over() && arena.world.current_tick < DUEL_LIMIT {
            let next = arena.world.current_tick + 250;
            arena.play_until(next, |_| false)?;
            for ((player, home), expanded) in [HOME, AWAY].into_iter().zip(homes).zip(&mut expanded)
            {
                *expanded |= !far_halls(&arena, player, home).is_empty();
            }
        }
        assert!(
            arena.is_over(),
            "{first} against {second} stalled:\n{}\n{}",
            arena.census(HOME),
            arena.census(AWAY)
        );
        assert_eq!(expanded, [true; 2], "{first} against {second}");
        assert_eq!(arena.refusals, Vec::<String>::new());
        Ok(())
    })
}

/// On a map that half a turn leaves the same, a script begins its base with the same sites from
/// either start, seen from that start: no side of the map is the better one to play from.
#[test]
fn a_base_is_laid_out_alike_from_either_start() -> TestResult {
    const SITES: usize = 2;
    let map = map_with_free_fields()?;
    let swapped = with_starts_swapped(map.clone());
    all(&distinct_loadouts()?, |loadout| {
        let sites = |map: &MapDocument, is_turned: bool| -> Result<Vec<_>, AnyError> {
            let mut arena = Arena::on(map, [loadout, loadout], &[0], 3)?;
            let mut sites = Vec::new();
            while sites.len() < SITES && arena.world.current_tick < 6_000 {
                arena.decide();
                for command in arena.ordered() {
                    let UnitOrder::Build {
                        structure_type,
                        cell_x,
                        cell_y,
                    } = command.order
                    else {
                        continue;
                    };
                    let shape = arena.world.catalog.get(structure_type)?.shape;
                    let (width, height) = shape.footprint().ok_or("a structure has one")?;
                    let corner = if is_turned {
                        (
                            map.width - cell_x - u32::from(width),
                            map.height - cell_y - u32::from(height),
                        )
                    } else {
                        (cell_x, cell_y)
                    };
                    sites.push((structure_type, corner));
                }
                arena.step()?;
            }
            Ok(sites)
        };
        let own = sites(&map, false)?;
        assert!(own.len() >= SITES, "{loadout}: {own:?}");
        assert_eq!(own, sites(&swapped, true)?, "{loadout}");
        Ok(())
    })
}

/// A base that is lost is taken again after the script's wait, and given up after its attempts for
/// another field.
#[test]
fn a_lost_base_is_retaken_and_at_last_given_up() -> TestResult {
    const RETAKE: u32 = 600;
    const NEIGHBOUR: SimScalar = SimScalar::from_i32(15);
    let loadout = loadouts()?.into_iter().next().ok_or("a script ships")?;
    // Each start and the field next to it: the map lists ten nodes a field, one half a side.
    let mut map = map_with_free_fields()?;
    let half = map.resources.len() / 2;
    let mut index = 0..;
    map.resources
        .retain(|_| index.next().is_some_and(|index: usize| index % half < 20));
    let mut arena = Arena::on(&map, [&loadout, &loadout], &[0], 19)?;
    let hall = find(&arena, HOME, |kind| kind.capabilities.is_resource_dropoff);
    let home = arena.world.entities[&hall.ok_or("a start has a hall")?].position;
    replay_with(&mut arena, |script| {
        stay_home(script);
        script.goals.retain(|goal| goal.new_base);
        script.goals[0].from_supply = 0;
        script.expansion.retake_ticks = RETAKE;
        script.expansion.attempts = 2;
    })?;
    let mut lost_at = 0;
    let mut field = SimVec2::default();
    for attempt in 0..2 {
        arena.play_until(lost_at + 6_000, |arena| {
            !far_halls(arena, HOME, home).is_empty()
        })?;
        let [hall] = far_halls(&arena, HOME, home)[..] else {
            return Err(format!("attempt {attempt}: {}", arena.census(HOME)).into());
        };
        let tick = arena.world.current_tick;
        assert!(attempt == 0 || tick > lost_at + RETAKE, "too soon: {tick}");
        arena.play_until(tick + 50, |_| false)?;
        let hall = arena.world.entities.get_mut(&hall).ok_or("found above")?;
        field = hall.position;
        hall.hp = SimScalar::ZERO;
        lost_at = arena.world.current_tick;
    }
    // It then takes the other free field, near the enemy, and leaves this one.
    let taken = |arena: &Arena| {
        let halls = far_halls(arena, HOME, home).into_iter();
        let places = halls.map(|hall| arena.world.entities[&hall].position);
        places.collect::<Vec<_>>()
    };
    arena.play_until(lost_at + 6_000, |arena| !taken(arena).is_empty())?;
    let places = taken(&arena);
    assert!(
        !places.is_empty() && places.iter().all(|place| place.distance(field) > NEIGHBOUR),
        "{field:?} was given up, yet {places:?}: {}",
        arena.census(HOME)
    );
    Ok(())
}

/// With the minerals gone, no army and no money, the workers end the match.
#[test]
fn a_mined_out_opponent_attacks_with_its_workers() -> TestResult {
    let loadout = loadouts()?.into_iter().next().ok_or("a script ships")?;
    let mut arena = Arena::new([&loadout, &loadout], &[0], 17)?;
    arena.play_until(1_000, |_| false)?;
    for node in arena.world.map.resources_mut() {
        if node.kind == ResourceKind::Mineral {
            node.remaining = 0;
        }
    }
    arena.world.player_resources[PlayerSlot::ALL[0]].minerals = 0;
    arena.play_until(IDLE_LIMIT, |_| false)?;
    assert_eq!(arena.winner(), Some(HOME), "{}", arena.census(HOME));
    Ok(())
}

#[test]
fn the_same_match_twice_gives_the_same_checksums() -> TestResult {
    let loadouts = loadouts()?;
    let [first, .., last] = loadouts.as_slice() else {
        return Err("two scripts ship".into());
    };
    let play = || -> Result<(Vec<u64>, u64), AnyError> {
        let mut arena = Arena::new([first, last], &[0, 1], 7)?;
        arena.play_until(6_000, |_| false)?;
        Ok((arena.checksums, arena.commands))
    };
    let (one, two) = std::thread::scope(|scope| {
        let other = scope.spawn(play);
        (play(), other.join())
    });
    let (one, two) = (one?, two.map_err(|_| "a match thread panicked")??);
    assert!(one.0.len() >= 10 && one.1 > 100, "a real match was played");
    assert_eq!(one, two);
    Ok(())
}

/// Two worlds that differ only in what the enemy hides give the same commands.
#[test]
fn hidden_enemies_change_no_command() -> TestResult {
    let loadout = loadouts()?.into_iter().next().ok_or("a script ships")?;
    let play = |offset: i32| -> Result<Vec<PlayerCommand>, AnyError> {
        let mut arena = Arena::new([&loadout, &loadout], &[0], 9)?;
        let hall = find(&arena, AWAY, |kind| kind.capabilities.is_resource_dropoff)
            .ok_or("a start has a hall")?;
        let place = arena.world.entities[&hall].position + SimVec2::from_i32(offset, 5);
        let fighter = find(&arena, AWAY, |kind| kind.capabilities.harvester.is_some())
            .ok_or("a start has workers")?;
        let kind = arena.world.entities[&fighter].unit_type_id;
        arena.world.spawn_unit(kind, AWAY, place)?;
        let mut commands = Vec::new();
        while arena.world.current_tick < 3_000 {
            arena.decide();
            commands.extend(arena.ordered().iter().cloned());
            arena.step()?;
        }
        Ok(commands)
    };
    let (near, far) = (play(-4)?, play(4)?);
    assert!(near.len() > 20);
    assert_eq!(near, far);
    Ok(())
}

/// A lost producer and lost workers are made again, and raiders at the base are met.
#[test]
fn losses_are_made_good_and_raiders_are_met() -> TestResult {
    let loadout = loadouts()?.into_iter().next().ok_or("a script ships")?;
    let mut arena = Arena::new([&loadout, &loadout], &[0], 13)?;
    arena.play_until(5_500, |_| false)?;
    let trains = |kind: &sim_core::UnitArchetype| {
        !kind.trains_units.is_empty() && !kind.capabilities.is_resource_dropoff
    };
    let gathers = |kind: &sim_core::UnitArchetype| kind.capabilities.harvester.is_some();
    let count = |arena: &Arena, wanted: &dyn Fn(&sim_core::UnitArchetype) -> bool| {
        let world = &arena.world;
        let own = world.entities.values().filter(|e| e.owner == HOME);
        own.filter(|e| e.is_completed && world.catalog.get(e.unit_type_id).is_ok_and(wanted))
            .count()
    };
    let before = (count(&arena, &trains), count(&arena, &gathers));
    let producer = find(&arena, HOME, trains).ok_or("a producer stands by now")?;
    let mut lost = vec![producer];
    let workers = arena.world.entities.values().filter(|entity| {
        entity.owner == HOME
            && arena
                .world
                .catalog
                .get(entity.unit_type_id)
                .is_ok_and(gathers)
    });
    lost.extend(workers.take(6).map(|worker| worker.id));
    for id in lost {
        let entity = arena.world.entities.get_mut(&id).ok_or("found above")?;
        entity.hp = SimScalar::ZERO;
    }
    // A raider of the enemy's own workers, beside the hall.
    let hall = find(&arena, HOME, |kind| kind.capabilities.is_resource_dropoff)
        .ok_or("the hall stands")?;
    // Where its own workers are born: ground beside the hall, whatever the site looks like.
    let place = arena
        .world
        .entities
        .values()
        .filter(|e| e.owner == HOME && !e.is_immobile && e.is_alive() && !e.is_hidden())
        .map(|e| e.position)
        .min_by_key(|place| place.distance_sq(arena.world.entities[&hall].position))
        .ok_or("the base has units")?;
    let worker = find(&arena, AWAY, gathers).ok_or("the idle side has workers")?;
    let kind = arena.world.entities[&worker].unit_type_id;
    let raider = arena.world.spawn_unit(kind, AWAY, place)?;
    arena.play_until(6_500, |_| false)?;
    assert!(
        !arena.world.entities.contains_key(&raider),
        "the raider still stands in the base"
    );
    arena.play_until(9_000, |arena| {
        (count(arena, &trains), count(arena, &gathers)) >= before
            && count(arena, &gathers) >= before.1
    })?;
    assert!(
        count(&arena, &trains) >= before.0 && count(&arena, &gathers) >= before.1,
        "had {before:?}: {}",
        arena.census(HOME)
    );
    Ok(())
}

/// The centre of the first hall of `owner`.
fn hall_of(arena: &Arena, owner: PlayerId) -> Result<SimVec2, AnyError> {
    let hall = find(arena, owner, |kind| kind.capabilities.is_resource_dropoff);
    Ok(arena.world.entities[&hall.ok_or("the hall stands")?].position)
}

/// Puts `count` units of `kind` in rows of eight around `middle`.
fn muster(
    arena: &mut Arena,
    owner: PlayerId,
    kind: UnitTypeId,
    count: i32,
    middle: SimVec2,
) -> Result<Vec<EntityId>, AnyError> {
    (0..count)
        .map(|index| {
            let place = middle + SimVec2::from_i32(index % 8 - 4, index / 8);
            Ok(arena.world.spawn_unit(kind, owner, place)?)
        })
        .collect()
}

/// The fighters of the army of slot 0's script, slowest first.
fn army_kinds(arena: &Arena) -> Result<Vec<UnitTypeId>, AnyError> {
    let library = ScriptLibrary::load(&assets_root())?;
    let entry = library.for_loadout(&arena.loadouts[0]).next();
    let army = &entry.ok_or("the loadout has a script")?.script.army;
    let mut kinds: Vec<_> = army
        .iter()
        .filter_map(|share| arena.world.catalog.get_by_slug(&share.unit))
        .collect();
    kinds.sort_by_key(|kind| kind.default_locomotion.max_speed);
    Ok(kinds.into_iter().map(|kind| kind.unit_type_id).collect())
}

/// An army that leaves at once, on either side of the middle of the map.
fn march_now(script: &mut OpponentScript) {
    script.attack.first_wave = 10;
    script.attack.jitter = 0;
}

/// The places of those of `units` that live.
fn places(arena: &Arena, units: &[EntityId]) -> Vec<SimVec2> {
    let living = units
        .iter()
        .filter_map(|unit| arena.world.entities.get(unit));
    living.map(|unit| unit.position).collect()
}

/// The last structure of a beaten enemy stands where no base would: it is searched for and found.
#[test]
fn a_hidden_last_structure_is_found_and_the_match_ends() -> TestResult {
    let loadout = loadouts()?.into_iter().next().ok_or("a script ships")?;
    let mut arena = Arena::new([&loadout, &loadout], &[0], 23)?;
    replay_with(&mut arena, march_now)?;
    let library = ScriptLibrary::load(&assets_root())?;
    let provider = &library.scripts()[0].script.supply_provider;
    let kind = arena.world.catalog.get_by_slug(provider);
    let kind = kind.ok_or("a provider")?.unit_type_id;
    arena.world.spawn_structure(kind, AWAY, 4, 36)?;
    let enemy_base: Vec<EntityId> = arena
        .world
        .entities
        .values()
        .filter(|unit| unit.owner == AWAY && unit.position.x > SimScalar::from_i32(20))
        .map(|unit| unit.id)
        .collect();
    for id in enemy_base {
        arena.world.entities.get_mut(&id).ok_or("listed")?.hp = SimScalar::ZERO;
    }
    let fighter = *army_kinds(&arena)?.first().ok_or("an army")?;
    let home = hall_of(&arena, HOME)?;
    muster(
        &mut arena,
        HOME,
        fighter,
        12,
        home + SimVec2::from_i32(9, 3),
    )?;
    arena.play_until(6_000, |_| false)?;
    assert_eq!(arena.winner(), Some(HOME), "{}", arena.census(AWAY));
    Ok(())
}

/// A wave that meets a far stronger army goes home and mostly lives, and stays there while it is
/// no match for what it met.
#[test]
fn an_outmatched_wave_goes_home() -> TestResult {
    let loadout = loadouts()?.into_iter().next().ok_or("a script ships")?;
    let mut arena = Arena::new([&loadout, &loadout], &[0], 29)?;
    replay_with(&mut arena, |script| {
        march_now(script);
        script.workers = 6;
        script.goals.clear();
        script.attack.patience_ticks = u32::MAX;
    })?;
    let fighter = *army_kinds(&arena)?.first().ok_or("an army")?;
    let (home, enemy) = (hall_of(&arena, HOME)?, hall_of(&arena, AWAY)?);
    let wave = muster(
        &mut arena,
        HOME,
        fighter,
        12,
        home + SimVec2::from_i32(9, 3),
    )?;
    muster(
        &mut arena,
        AWAY,
        fighter,
        48,
        enemy + SimVec2::from_i32(-10, 0),
    )?;
    let is_out = |arena: &Arena| {
        places(arena, &wave)
            .iter()
            .any(|place| place.distance(enemy) < SimScalar::from_i32(26))
    };
    arena.play_until(3_000, is_out)?;
    assert!(is_out(&arena), "the wave never left");
    let seen = arena.world.current_tick;
    arena.play_until(seen + 1_500, |_| false)?;
    let left = places(&arena, &wave);
    assert!(left.len() >= 6, "only {} of 12 came back", left.len());
    assert!(
        left.iter()
            .all(|place| place.distance(enemy) > SimScalar::from_i32(26)),
        "{left:?}"
    );
    assert_eq!(arena.opponents[0].waves(), 1, "it left again too soon");
    Ok(())
}

/// Fast and slow units leave together and go in together, and an enemy worker looking round the
/// base does not call them back.
#[test]
fn a_wave_closes_up_before_it_goes_in_and_ignores_a_scout() -> TestResult {
    let mut widest = None;
    for loadout in loadouts()? {
        let arena = Arena::new([&loadout, &loadout], &[0], 31)?;
        let kinds = army_kinds(&arena)?;
        let speed = |kind: Option<&UnitTypeId>| -> Result<SimScalar, AnyError> {
            let kind = *kind.ok_or("an army")?;
            Ok(arena.world.catalog.get(kind)?.default_locomotion.max_speed)
        };
        let gap = speed(kinds.last())? - speed(kinds.first())?;
        widest = widest.max(Some((gap, loadout)));
    }
    let (_, loadout) = widest.ok_or("a script ships")?;
    let mut arena = Arena::new([&loadout, &loadout], &[0], 31)?;
    replay_with(&mut arena, march_now)?;
    let kinds = army_kinds(&arena)?;
    let [slow, .., fast] = kinds[..] else {
        return Err("two kinds of fighters".into());
    };
    let (home, enemy) = (hall_of(&arena, HOME)?, hall_of(&arena, AWAY)?);
    let mut wave = muster(&mut arena, HOME, slow, 8, home + SimVec2::from_i32(9, 3))?;
    wave.extend(muster(
        &mut arena,
        HOME,
        fast,
        8,
        home + SimVec2::from_i32(9, 0),
    )?);
    let out = |arena: &Arena, within: i32| {
        places(arena, &wave)
            .iter()
            .any(|place| place.distance(enemy) < SimScalar::from_i32(within))
    };
    arena.play_until(3_000, |arena| out(arena, 40))?;
    let scout = find(&arena, AWAY, |kind| kind.capabilities.harvester.is_some());
    let kind = arena.world.entities[&scout.ok_or("workers")?].unit_type_id;
    arena
        .world
        .spawn_unit(kind, AWAY, home + SimVec2::from_i32(4, 4))?;
    arena.play_until(3_000, |arena| out(arena, 16))?;
    assert!(out(&arena, 16), "the wave never arrived");
    let away: Vec<SimScalar> = places(&arena, &wave)
        .iter()
        .map(|place| place.distance(enemy))
        .collect();
    let near = away
        .iter()
        .filter(|way| **way < SimScalar::from_i32(28))
        .count();
    assert!(near * 4 >= wave.len() * 3, "strung out: {away:?}");
    Ok(())
}

/// An army unit that another turns into is made that way, not only those that are trained.
#[test]
fn an_army_unit_made_by_a_morph_is_made() -> TestResult {
    let library = ScriptLibrary::load(&assets_root())?;
    let arena = |loadout: &str| Arena::new([loadout, loadout], &[0], 41);
    let mut found = None;
    for entry in library.scripts() {
        let loadout = &entry.script.loadout;
        let world = arena(loadout)?.world;
        let units = entry.script.army.iter();
        found = found.or_else(|| {
            units
                .filter_map(|share| world.catalog.get_by_slug(&share.unit))
                .flat_map(|unit| unit.capabilities.morphs.iter().map(move |m| (unit, m)))
                .map(|(unit, morph)| (loadout.clone(), unit.slug.clone(), morph.clone()))
                .next()
        });
    }
    let (loadout, from, morph) = found.ok_or("some army unit turns into another")?;
    let mut arena = arena(&loadout)?;
    replay_with(&mut arena, |script| {
        stay_home(script);
        let (goal, share) = (script.goals[0].clone(), script.army[0].clone());
        // The gas for the morph, wherever the script itself would ask for it.
        let needed = [&script.extractor]
            .into_iter()
            .chain(&morph.requires_structures);
        let needed = needed.map(|slug| ScriptGoal {
            from_supply: 14,
            have: slug.clone(),
            ..goal.clone()
        });
        let needed: Vec<_> = needed.collect();
        script.goals.truncate(4);
        script.goals.extend(needed);
        script.army = [&from, &morph.into]
            .map(|unit| ScriptShare {
                unit: unit.clone(),
                ..share.clone()
            })
            .to_vec();
    })?;
    let has = |arena: &Arena| find(arena, HOME, |kind| kind.slug == morph.into).is_some();
    arena.play_until(IDLE_LIMIT, has)?;
    assert!(has(&arena), "{}: {}", morph.into, arena.census(HOME));
    Ok(())
}

/// With nothing left to mine or make, the army leaves although its wave is far from full: two such
/// players would otherwise wait for each other.
#[test]
fn a_mined_out_army_does_not_wait() -> TestResult {
    let loadout = loadouts()?.into_iter().next().ok_or("a script ships")?;
    let mut arena = Arena::new([&loadout, &loadout], &[0], 43)?;
    replay_with(&mut arena, stay_home)?;
    for node in arena.world.map.resources_mut() {
        if node.kind == ResourceKind::Mineral {
            node.remaining = 0;
        }
    }
    arena.world.player_resources[PlayerSlot::ALL[0]].minerals = 0;
    let fighter = *army_kinds(&arena)?.first().ok_or("an army")?;
    let home = hall_of(&arena, HOME)?;
    muster(
        &mut arena,
        HOME,
        fighter,
        12,
        home + SimVec2::from_i32(9, 3),
    )?;
    arena.play_until(6_000, |_| false)?;
    assert_eq!(arena.winner(), Some(HOME), "{}", arena.census(HOME));
    Ok(())
}
