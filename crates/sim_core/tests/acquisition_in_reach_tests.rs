//! # Integration Test: an Automatic Choice Takes a Top-Rank Candidate Inside Weapon Reach First
//!
//! Rule `D-H29` (plan `2026-11-28-unified-crowd-horizon` Amendment 58, §62.2, tests §62.6): when
//! tick phase 4 chooses a target from its scan for an automatic engagement (an idle or
//! attack-moving unit seeking one, or an automatic chase it re-sorts), it takes the best candidate
//! by the whole key among those its weapon reaches from where it stands, when that candidate has
//! the rank of the scan's best; otherwise it takes the scan's best, as before. `StarCraft` II
//! 5.0.14 sets `ContinuousScan` on no unit weapon the catalog models: a chase switches when a
//! candidate enters weapon range, and the acquisition sorts rank units outside weapon range after
//! those inside it (§31.5, §62.2 item 3). Hold Position, a player's attack order and the
//! attack-move order itself are unchanged.
//!
//! The scenes play the shipped catalog on a flat map and choose their archetypes by properties
//! (tie-break, melee flag, collision radius, acquire level), never by name (charter §3.3, C5).
//! Every rule test runs under `MovementPipeline::Horizon` and `MovementPipeline::Solver`, because
//! phase 4 is shared. Enemies stand on Hold Position so that only the chooser's decisions move
//! the scene. Distances are world units, edge to edge where the text says "reach"; times are
//! ticks.

use sim_core::catalog::{
    AcquireLevel, AcquireTieBreak, ContactRules, MovementPipeline, UnitArchetype,
};
use sim_core::SimWorld;
use sim_map::{CliffLevel, GameMap, MapCell};
use sim_types::{
    AttackOrigin, EntityId, MoverType, PlayerCommand, PlayerId, SimScalar, SimVec2, Tick,
    TickBundle, UnitOrder, UnitTypeId,
};

type TestResult = Result<(), Box<dyn std::error::Error>>;

/// The two pipelines every rule test runs under.
const PIPELINES: [MovementPipeline; 2] = [MovementPipeline::Horizon, MovementPipeline::Solver];

/// The chooser's player.
const ME: PlayerId = PlayerId(0);

/// The enemies' player.
const THEM: PlayerId = PlayerId(1);

/// A flat 64 × 64 world with the shipped catalog under `pipeline`.
fn flat(pipeline: MovementPipeline) -> Result<SimWorld, Box<dyn std::error::Error>> {
    let map = GameMap::new(64, 64, MapCell::default_ground(CliffLevel(0)))?;
    let mut world = sim_fixtures::world(map, 0x0d29_0001);
    let rules = world.catalog.movement_rules();
    let rules = rules
        .with_contact(ContactRules {
            pipeline,
            ..rules.contact()
        })
        .map_err(|e| format!("{e:?}"))?;
    world.catalog.set_movement_rules(rules);
    Ok(world)
}

/// One whole tick with `commands`.
fn step(world: &mut SimWorld, commands: Vec<PlayerCommand>) {
    world.step(&TickBundle {
        tick: Tick(world.current_tick),
        commands,
        state_checksum: None,
    });
}

/// `world` played for `ticks` ticks without commands.
fn run(world: &mut SimWorld, ticks: u32) {
    for _ in 0..ticks {
        step(world, Vec::new());
    }
}

/// The target of `unit`'s automatic attack, if its front order is one.
fn acquired(world: &SimWorld, unit: EntityId) -> Option<EntityId> {
    match world.entities.get(&unit)?.order_queue.front()? {
        UnitOrder::AttackTarget {
            target,
            origin: AttackOrigin::Acquired,
        } => Some(*target),
        _ => None,
    }
}

/// Whether `archetype` is a mobile ground unit that is not a harvester.
fn mobile_ground(archetype: &UnitArchetype) -> bool {
    archetype.default_locomotion.mover_type == MoverType::Ground
        && archetype.default_locomotion.max_speed > SimScalar::ZERO
        && archetype.harvester.is_none()
}

/// Whether `candidate` threatens a ground unit of `chooser` and `chooser`'s ground weapon may
/// strike it: an armed, non-defensive ground archetype each side's weapon can target.
fn engages(chooser: &UnitArchetype, candidate: &UnitArchetype) -> bool {
    mobile_ground(candidate)
        && candidate.acquire_level != AcquireLevel::Defensive
        && candidate
            .weapon_against(MoverType::Ground, None)
            .is_some_and(|w| w.target_flags.intersects(chooser.attributes))
        && chooser
            .weapon_against(MoverType::Ground, None)
            .is_some_and(|w| w.target_flags.intersects(candidate.attributes))
}

/// The shipped mobile ground archetype of lowest type id that `pick` chooses.
fn kind(
    world: &SimWorld,
    what: &str,
    pick: impl Fn(&UnitArchetype) -> bool,
) -> Result<UnitTypeId, String> {
    world
        .catalog
        .archetypes()
        .filter(|archetype| mobile_ground(archetype) && pick(archetype))
        .map(|archetype| archetype.unit_type_id)
        .min()
        .ok_or_else(|| format!("no shipped archetype is {what}"))
}

/// Sets `unit`'s position (and its tick-start position) to `at`.
fn place(world: &mut SimWorld, unit: EntityId, at: SimVec2) -> TestResult {
    let entity = world.entities.get_mut(&unit).ok_or("placed unit")?;
    entity.position = at;
    entity.pos_at_tick_start = at;
    Ok(())
}

/// Puts `unit` on Hold Position.
fn hold(world: &mut SimWorld, unit: EntityId) -> TestResult {
    world
        .entities
        .get_mut(&unit)
        .ok_or("held unit")?
        .order_queue = [UnitOrder::HoldPosition].into_iter().collect();
    Ok(())
}

/// Where `unit` stands.
fn at(world: &SimWorld, unit: EntityId) -> Result<SimVec2, String> {
    world
        .entities
        .get(&unit)
        .map(|e| e.position)
        .ok_or_else(|| "a unit of the scene".to_owned())
}

/// `origin` moved by `distance` along +x (`east`) or +y.
fn offset(origin: SimVec2, distance: SimScalar, east: bool) -> SimVec2 {
    if east {
        SimVec2::new(origin.x + distance, origin.y)
    } else {
        SimVec2::new(origin.x, origin.y + distance)
    }
}

/// Test 1's and test 5's cast: a `LeastTurning` chooser with a melee ground weapon, and an enemy
/// kind of smaller collision radius it engages (both of one rank, as one archetype).
struct MeleeCast {
    /// The `LeastTurning` melee chooser.
    chooser: UnitTypeId,
    /// The enemy kind.
    enemy: UnitTypeId,
    /// Centre distance at which the chooser reaches an enemy: weapon range plus both radii.
    reach: SimScalar,
    /// Centre distance up to which the chooser scans an enemy.
    scan: SimScalar,
}

impl MeleeCast {
    fn find(world: &SimWorld) -> Result<Self, Box<dyn std::error::Error>> {
        let chooser = kind(world, "a LeastTurning melee chooser", |a| {
            a.acquire_tie_break == AcquireTieBreak::LeastTurning
                && a.weapon_against(MoverType::Ground, None)
                    .is_some_and(|w| w.melee && w.min_range <= SimScalar::ZERO)
        })?;
        let chooser_arch = world.catalog.get(chooser)?;
        let enemy = kind(world, "an enemy the melee chooser engages", |a| {
            engages(chooser_arch, a) && a.collision_radius < chooser_arch.collision_radius
        })?;
        let weapon = chooser_arch
            .weapon_against(MoverType::Ground, None)
            .ok_or("the chooser's weapon")?;
        let radii = chooser_arch.collision_radius + world.catalog.get(enemy)?.collision_radius;
        let reach = weapon.max_range + radii;
        let scan = chooser_arch.scan_range.max(weapon.max_range) + radii;
        assert!(
            scan > reach + SimScalar::ONE,
            "premise: room between reach and scan"
        );
        Ok(Self {
            chooser,
            enemy,
            reach,
            scan,
        })
    }

    /// Test 1's scene: the chooser chases an enemy `ahead` (east, out of reach, acquired on the
    /// first tick); after that tick an equal-rank enemy stands `beside` it (north, in reach).
    /// `beside_first` spawns the beside enemy before the ahead one (parked out of scan until
    /// placed), which permutes the two entity ids (test 7). Returns (chooser, ahead, beside).
    fn chase_scene(
        &self,
        world: &mut SimWorld,
        beside_first: bool,
    ) -> Result<(EntityId, EntityId, EntityId), Box<dyn std::error::Error>> {
        let origin = SimVec2::from_i32(16, 32);
        let parked = SimVec2::from_i32(60, 60);
        let chooser = world.spawn_unit(self.chooser, ME, origin)?;
        let ahead_at = offset(origin, (self.reach + self.scan) / 2, true);
        let (ahead, beside) = if beside_first {
            let beside = world.spawn_unit(self.enemy, THEM, parked)?;
            (world.spawn_unit(self.enemy, THEM, ahead_at)?, beside)
        } else {
            let ahead = world.spawn_unit(self.enemy, THEM, ahead_at)?;
            (ahead, world.spawn_unit(self.enemy, THEM, parked)?)
        };
        hold(world, ahead)?;
        hold(world, beside)?;
        step(world, Vec::new());
        assert_eq!(
            acquired(world, chooser),
            Some(ahead),
            "premise: the chooser chases the enemy ahead"
        );
        let here = at(world, chooser)?;
        assert!(
            here.distance(at(world, ahead)?) > self.reach,
            "premise: the enemy ahead is out of reach"
        );
        place(
            world,
            beside,
            offset(here, self.reach - SimScalar::from_num(0.25), false),
        )?;
        Ok((chooser, ahead, beside))
    }
}

/// Tests 2–4's cast: a `Closest` chooser with a ranged ground weapon, and two enemy kinds of one
/// attack target priority it engages, `small` of a smaller collision radius than `large`.
struct RangedCast {
    /// The `Closest` ranged chooser.
    chooser: UnitTypeId,
    /// The enemy kind of smaller radius.
    small: UnitTypeId,
    /// The enemy kind of larger radius.
    large: UnitTypeId,
    /// The chooser's weapon range plus its own radius.
    range: SimScalar,
    /// The small kind's radius.
    small_radius: SimScalar,
    /// The large kind's radius.
    large_radius: SimScalar,
}

impl RangedCast {
    fn find(world: &SimWorld) -> Result<Self, Box<dyn std::error::Error>> {
        let chooser = kind(
            world,
            "a Closest ranged chooser scanning beyond its reach",
            |a| {
                a.acquire_tie_break == AcquireTieBreak::Closest
                    && a.weapon_against(MoverType::Ground, None).is_some_and(|w| {
                        !w.melee
                            && w.min_range <= SimScalar::ZERO
                            && w.max_range >= SimScalar::ONE
                            && a.scan_range > w.max_range + SimScalar::ONE
                    })
            },
        )?;
        let chooser_arch = world.catalog.get(chooser)?;
        let gap = SimScalar::from_num(0.4);
        let kinds: Vec<&UnitArchetype> = world
            .catalog
            .archetypes()
            .filter(|a| engages(chooser_arch, a))
            .collect();
        let (small, large) = kinds
            .iter()
            .flat_map(|s| kinds.iter().map(move |l| (*s, *l)))
            .filter(|(s, l)| {
                s.attack_target_priority == l.attack_target_priority
                    && l.collision_radius > s.collision_radius + gap
            })
            .min_by_key(|(s, l)| (s.unit_type_id, l.unit_type_id))
            .ok_or("two enemy kinds of one priority and different radii")?;
        let weapon = chooser_arch
            .weapon_against(MoverType::Ground, None)
            .ok_or("the chooser's weapon")?;
        let range = weapon.max_range + chooser_arch.collision_radius;
        let scan = chooser_arch.scan_range.max(weapon.max_range) + chooser_arch.collision_radius;
        assert!(
            scan > range + SimScalar::ONE,
            "premise: room between reach and scan"
        );
        Ok(Self {
            chooser,
            small: small.unit_type_id,
            large: large.unit_type_id,
            range,
            small_radius: small.collision_radius,
            large_radius: large.collision_radius,
        })
    }

    /// A quarter of the radius difference: the margin each enemy keeps from its reach boundary.
    fn margin(&self) -> SimScalar {
        (self.large_radius - self.small_radius) / 4
    }

    /// Where the small enemy stands from `here`: east, just out of reach. Its centre is nearer
    /// than the large enemy's ([`Self::large_at`]).
    fn small_at(&self, here: SimVec2) -> SimVec2 {
        offset(here, self.range + self.small_radius + self.margin(), true)
    }

    /// Where the large enemy stands from `here`: north, just inside reach.
    fn large_at(&self, here: SimVec2) -> SimVec2 {
        offset(here, self.range + self.large_radius - self.margin(), false)
    }

    /// Test 2's scene: the chooser chases the small enemy (acquired on the first tick, then
    /// placed just out of reach); the large enemy of equal rank then stands in reach. Returns
    /// (chooser, small, large). `large_first` permutes the two entity ids (test 7).
    fn chase_scene(
        &self,
        world: &mut SimWorld,
        large_first: bool,
    ) -> Result<(EntityId, EntityId, EntityId), Box<dyn std::error::Error>> {
        let origin = SimVec2::from_i32(16, 32);
        let parked = SimVec2::from_i32(60, 60);
        let chooser = world.spawn_unit(self.chooser, ME, origin)?;
        let (small, large) = if large_first {
            let large = world.spawn_unit(self.large, THEM, parked)?;
            (
                world.spawn_unit(self.small, THEM, self.small_at(origin))?,
                large,
            )
        } else {
            let small = world.spawn_unit(self.small, THEM, self.small_at(origin))?;
            (small, world.spawn_unit(self.large, THEM, parked)?)
        };
        hold(world, small)?;
        hold(world, large)?;
        step(world, Vec::new());
        assert_eq!(
            acquired(world, chooser),
            Some(small),
            "premise: the chooser acquires the small enemy"
        );
        let here = at(world, chooser)?;
        place(world, small, self.small_at(here))?;
        place(world, large, self.large_at(here))?;
        assert!(
            here.distance(at(world, small)?) < here.distance(at(world, large)?),
            "premise: the small enemy is the nearer by centre"
        );
        Ok((chooser, small, large))
    }
}

/// Test 1 (red before `D-H29`, B-265): a moving `LeastTurning` melee chooser whose acquired
/// target is out of reach ahead takes the equal-rank enemy in reach beside it on the next phase 4
/// and strikes it.
#[test]
fn a_least_turning_melee_chase_takes_the_enemy_in_reach_beside_it() -> TestResult {
    for pipeline in PIPELINES {
        let mut world = flat(pipeline)?;
        let cast = MeleeCast::find(&world)?;
        let (chooser, _ahead, beside) = cast.chase_scene(&mut world, false)?;
        let life = world.entities.get(&beside).ok_or("beside")?.hp;
        step(&mut world, Vec::new());
        assert_eq!(
            acquired(&world, chooser),
            Some(beside),
            "{pipeline:?}: the chase takes the enemy in reach"
        );
        run(&mut world, 40);
        let now = world
            .entities
            .get(&beside)
            .map_or(SimScalar::ZERO, |e| e.hp);
        assert!(now < life, "{pipeline:?}: the enemy beside is struck");
    }
    Ok(())
}

/// Test 2 (red before `D-H29`, B-398 with mixed radii): a `Closest` ranged chooser chasing the
/// nearest-by-centre enemy, out of reach, takes the larger enemy of equal rank that its weapon
/// reaches. Before the rule `Horizon` kept the held target (`D-H11′`) and `Solver` re-sorted to
/// the same nearer centre.
#[test]
fn a_closest_ranged_chase_takes_the_larger_enemy_in_reach() -> TestResult {
    for pipeline in PIPELINES {
        let mut world = flat(pipeline)?;
        let cast = RangedCast::find(&world)?;
        let (chooser, _small, large) = cast.chase_scene(&mut world, false)?;
        step(&mut world, Vec::new());
        assert_eq!(
            acquired(&world, chooser),
            Some(large),
            "{pipeline:?}: the chase takes the larger enemy in reach"
        );
    }
    Ok(())
}

/// Test 3 (red before `D-H29`, seek): an idle chooser with test 2's two enemies takes the one in
/// reach at its first acquisition and makes no switch on the following 25 ticks.
#[test]
fn an_idle_unit_first_takes_the_enemy_in_reach() -> TestResult {
    for pipeline in PIPELINES {
        let mut world = flat(pipeline)?;
        let cast = RangedCast::find(&world)?;
        let origin = SimVec2::from_i32(16, 32);
        let chooser = world.spawn_unit(cast.chooser, ME, origin)?;
        let small = world.spawn_unit(cast.small, THEM, cast.small_at(origin))?;
        let large = world.spawn_unit(cast.large, THEM, cast.large_at(origin))?;
        hold(&mut world, small)?;
        hold(&mut world, large)?;
        step(&mut world, Vec::new());
        assert_eq!(
            acquired(&world, chooser),
            Some(large),
            "{pipeline:?}: the first acquisition takes the enemy in reach"
        );
        for tick in 0..25 {
            step(&mut world, Vec::new());
            assert_eq!(
                acquired(&world, chooser),
                Some(large),
                "{pipeline:?}: no switch, tick {tick}"
            );
        }
    }
    Ok(())
}

/// Test 4 (green before and after, the rank condition): with an enemy in reach that is no threat
/// (a defensive-level kind, idle) and a threat out of reach, the chooser takes the threat, and
/// over 50 ticks it never takes the non-threat while the threat lives: reach orders candidates
/// only within the top rank, so no two-tick oscillation arises.
#[test]
fn reach_never_lifts_a_lower_rank_over_a_threat() -> TestResult {
    for pipeline in PIPELINES {
        let mut world = flat(pipeline)?;
        let cast = RangedCast::find(&world)?;
        let chooser_arch = world.catalog.get(cast.chooser)?.clone();
        let worker = world
            .catalog
            .archetypes()
            .filter(|a| {
                a.default_locomotion.mover_type == MoverType::Ground
                    && a.acquire_level == AcquireLevel::Defensive
                    && !a.always_a_threat
                    && chooser_arch
                        .weapon_against(MoverType::Ground, None)
                        .is_some_and(|w| w.target_flags.intersects(a.attributes))
            })
            .map(|a| (a.unit_type_id, a.collision_radius))
            .min_by_key(|(id, _)| *id)
            .ok_or("a defensive-level ground kind")?;
        let origin = SimVec2::from_i32(16, 32);
        let chooser = world.spawn_unit(cast.chooser, ME, origin)?;
        let threat = world.spawn_unit(cast.small, THEM, cast.small_at(origin))?;
        let idle = world.spawn_unit(
            worker.0,
            THEM,
            offset(origin, cast.range + worker.1 - cast.margin(), false),
        )?;
        hold(&mut world, threat)?;
        world
            .entities
            .get_mut(&idle)
            .ok_or("idle")?
            .order_queue
            .clear();
        for tick in 0..50 {
            step(&mut world, Vec::new());
            let alive = world
                .entities
                .get(&threat)
                .is_some_and(sim_core::Entity::is_alive);
            if !alive {
                break;
            }
            assert_ne!(
                acquired(&world, chooser),
                Some(idle),
                "{pipeline:?}: tick {tick} took the non-threat"
            );
            if tick == 0 {
                assert_eq!(acquired(&world, chooser), Some(threat), "{pipeline:?}");
            }
        }
    }
    Ok(())
}

/// Test 5 (green before and after, orders): with test 1's two enemies, a chooser on Hold Position
/// never moves, and a player's attack on the enemy out of reach is kept while the other stands in
/// reach.
#[test]
fn hold_position_and_a_players_attack_are_unchanged() -> TestResult {
    for pipeline in PIPELINES {
        let mut world = flat(pipeline)?;
        let cast = MeleeCast::find(&world)?;
        let origin = SimVec2::from_i32(16, 32);
        let holder = world.spawn_unit(cast.chooser, ME, origin)?;
        hold(&mut world, holder)?;
        let ahead = world.spawn_unit(
            cast.enemy,
            THEM,
            offset(origin, (cast.reach + cast.scan) / 2, true),
        )?;
        let beside = world.spawn_unit(
            cast.enemy,
            THEM,
            offset(origin, cast.reach - SimScalar::from_num(0.25), false),
        )?;
        hold(&mut world, ahead)?;
        hold(&mut world, beside)?;
        for tick in 0..30 {
            step(&mut world, Vec::new());
            assert_eq!(
                at(&world, holder)?,
                origin,
                "{pipeline:?}: tick {tick}, Hold Position never moves"
            );
        }

        let mut world = flat(pipeline)?;
        let attacker = world.spawn_unit(cast.chooser, ME, origin)?;
        let ahead = world.spawn_unit(
            cast.enemy,
            THEM,
            offset(origin, (cast.reach + cast.scan) / 2, true),
        )?;
        let beside = world.spawn_unit(
            cast.enemy,
            THEM,
            offset(origin, cast.reach - SimScalar::from_num(0.25), false),
        )?;
        hold(&mut world, ahead)?;
        hold(&mut world, beside)?;
        let order = PlayerCommand {
            player_id: ME,
            entities: vec![attacker],
            order: UnitOrder::attack(ahead),
            queue: false,
        };
        step(&mut world, vec![order]);
        for tick in 0..5 {
            let here = at(&world, attacker)?;
            assert!(
                here.distance(at(&world, ahead)?) > cast.reach,
                "premise: the attacked enemy is still out of reach"
            );
            assert!(
                matches!(
                    world.entities.get(&attacker).and_then(|e| e.order_queue.front()),
                    Some(UnitOrder::AttackTarget { target, origin: AttackOrigin::Explicit })
                        if *target == ahead
                ),
                "{pipeline:?}: tick {tick}, the player's attack is kept"
            );
            step(&mut world, Vec::new());
        }
    }
    Ok(())
}

/// Test 5, attack-move (red before `D-H29` on its choice, which is test 3's seek; its
/// resumption is unchanged): an attack-moving `LeastTurning` chooser with test 1's two enemies
/// takes the one in reach beside it and, once no enemy remains, resumes its attack-move to the
/// same point.
#[test]
fn an_attack_mover_takes_the_enemy_in_reach_and_resumes_its_attack_move() -> TestResult {
    for pipeline in PIPELINES {
        let mut world = flat(pipeline)?;
        let cast = MeleeCast::find(&world)?;
        let origin = SimVec2::from_i32(16, 32);
        let goal = SimVec2::from_i32(56, 32);
        let mover = world.spawn_unit(cast.chooser, ME, origin)?;
        let ahead = world.spawn_unit(
            cast.enemy,
            THEM,
            offset(origin, (cast.reach + cast.scan) / 2, true),
        )?;
        let beside = world.spawn_unit(
            cast.enemy,
            THEM,
            offset(origin, cast.reach - SimScalar::from_num(0.25), false),
        )?;
        hold(&mut world, ahead)?;
        hold(&mut world, beside)?;
        let order = PlayerCommand {
            player_id: ME,
            entities: vec![mover],
            order: UnitOrder::AttackMove { target: goal },
            queue: false,
        };
        step(&mut world, vec![order]);
        assert_eq!(
            acquired(&world, mover),
            Some(beside),
            "{pipeline:?}: the attack-mover takes the enemy in reach"
        );
        let mut cleared = false;
        for _ in 0..1_500 {
            step(&mut world, Vec::new());
            let left = [ahead, beside].iter().any(|id| {
                world
                    .entities
                    .get(id)
                    .is_some_and(sim_core::Entity::is_alive)
            });
            if !left {
                cleared = true;
                break;
            }
        }
        assert!(cleared, "{pipeline:?}: premise: the chooser clears both");
        step(&mut world, Vec::new());
        assert!(
            matches!(
                world.entities.get(&mover).and_then(|e| e.order_queue.front()),
                Some(UnitOrder::AttackMove { target }) if *target == goal
            ),
            "{pipeline:?}: the attack-move resumes to the same point"
        );
    }
    Ok(())
}

/// Test 7 (permutation): test 1's and test 2's scenes with the two enemies' entity ids swapped
/// choose the same enemy by position.
#[test]
fn the_choice_does_not_depend_on_entity_ids() -> TestResult {
    for pipeline in PIPELINES {
        let mut chosen = Vec::new();
        for swapped in [false, true] {
            let mut world = flat(pipeline)?;
            let cast = MeleeCast::find(&world)?;
            let (chooser, _, _) = cast.chase_scene(&mut world, swapped)?;
            step(&mut world, Vec::new());
            let target = acquired(&world, chooser).ok_or("melee choice")?;
            let melee = at(&world, target)?;

            let mut world = flat(pipeline)?;
            let cast = RangedCast::find(&world)?;
            let (chooser, _, _) = cast.chase_scene(&mut world, swapped)?;
            step(&mut world, Vec::new());
            let target = acquired(&world, chooser).ok_or("ranged choice")?;
            chosen.push((melee, at(&world, target)?));
        }
        assert_eq!(chosen[0], chosen[1], "{pipeline:?}");
    }
    Ok(())
}
