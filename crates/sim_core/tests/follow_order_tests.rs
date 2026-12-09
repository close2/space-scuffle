//! The follow order (plan `2026-11-26-follow-order`; B-163, B-166's remaining half, B-187).
//!
//! # Responsibility
//! Checks `UnitOrder::Follow` end to end through `PlayerCommand`s: its admission and typed
//! refusals (P-2), and the takers it filters; following a walking friend within the dead band
//! (P-3); rest, slop and resume (P-4); how a follow ends (P-5); a group bunching round its
//! target (P-6); resting followers yielding as idle bodies (P-8); and the follow-acquire switch
//! of a follower of an enemy it can attack (Amendment 1, B-221), against constructed worlds on
//! open ground.
//!
//! # Invariants
//! Archetypes are chosen by capability (mobility, the A command of the default stance, transport
//! capacity, the structure shape), never by identity. Radii, speeds and margins are read from the
//! catalog, never from a seed's outcome.

use sim_core::movement::{checked_distance, MovementAdmissionError, MovementReceipt};
use sim_core::SimWorld;
use sim_map::{CliffLevel, GameMap, MapCell};
use sim_types::{
    AnimState, AttackCommand, AttackOrigin, EntityId, FollowKind, MoverType, PlayerCommand,
    PlayerId, ShapeKind, SimScalar, SimVec2, StanceOrders, Tick, TickBundle, UnitOrder, UnitTypeId,
};
use std::error::Error;

type TestResult = Result<(), Box<dyn Error>>;

const ME: PlayerId = PlayerId(0);
const THEM: PlayerId = PlayerId(1);
const SIDE: u32 = 48;

/// The movement tuning's `ARRIVAL_TOUCH_MARGIN`, 0.15 world units, in raw Q32.32: the rest band
/// is the radius sum plus this (plan D-4 rule 1).
const TOUCH_MARGIN_RAW: i128 = (15_i128 << 32) / 100;
/// The movement tuning's `STALL_ABANDON_TICKS`: ten seconds of 25 ticks.
const STALL_ABANDON_TICKS: u32 = 250;
/// The movement tuning's `STALL_REPATH_TICKS`: one second of 25 ticks.
const STALL_REPATH_TICKS: u32 = 25;
/// The contact rules' `dead_band_permille` reader: D-α's resting bound, in thousandths of the
/// radius sum.
fn resting_bound_raw(world: &SimWorld, radius_sum: i128) -> i128 {
    radius_sum * i128::from(world.catalog.movement_rules().contact().dead_band_permille) / 1000
}

fn at(x: i32, y: i32) -> SimVec2 {
    SimVec2::new(
        SimScalar::from_num(x) + SimScalar::HALF,
        SimScalar::from_num(y) + SimScalar::HALF,
    )
}

/// The archetypes the tests use, each found by its capabilities.
struct Kinds {
    /// A mobile ground unit whose default stance's A command is Attack, carrying no one.
    soldier: UnitTypeId,
    /// A mobile unit whose default stance's A command is Scan Move (unarmed), carrying no one.
    scanner: UnitTypeId,
    /// A mobile carrier.
    carrier: UnitTypeId,
    /// A structure.
    structure: UnitTypeId,
    /// A mobile ground unit that reaches its top speed and stops within one tick (its
    /// acceleration and deceleration are at least its top speed), so a follower of its own kind
    /// never lags by acceleration.
    sprinter: UnitTypeId,
    /// Another mobile armed ground archetype, its default stance rewritten by the fixture to carry
    /// no A command.
    unarmed_no_a: UnitTypeId,
    /// A mobile unit whose default stance's A command is Attack and whose weapons reach air
    /// units only: it cannot attack a ground unit.
    air_only: UnitTypeId,
}

struct Fixture {
    world: SimWorld,
    kinds: Kinds,
}

fn find(world: &SimWorld, pick: impl Fn(&sim_core::UnitArchetype) -> bool) -> Option<UnitTypeId> {
    world
        .catalog
        .archetypes()
        .find(|archetype| pick(archetype))
        .map(|archetype| archetype.unit_type_id)
}

fn fixture() -> Result<Fixture, Box<dyn Error>> {
    let map = GameMap::new(SIDE, SIDE, MapCell::default_ground(CliffLevel(0)))?;
    let mut world = sim_fixtures::world(map, 41);
    let mobile = |a: &sim_core::UnitArchetype| {
        !a.is_immobile_by_default() && a.capabilities.transport.is_none()
    };
    let soldier = find(&world, |a| {
        mobile(a)
            && a.default_locomotion.mover_type == MoverType::Ground
            && a.stance_orders(None).attack == AttackCommand::Attack
    })
    .ok_or("no mobile armed ground unit")?;
    let scanner = find(&world, |a| {
        mobile(a) && a.stance_orders(None).attack == AttackCommand::ScanMove
    })
    .ok_or("no mobile unarmed unit")?;
    let carrier = find(&world, |a| {
        !a.is_immobile_by_default() && a.capabilities.transport.is_some()
    })
    .ok_or("no carrier")?;
    let sprinter = find(&world, |a| {
        mobile(a)
            && a.default_locomotion.mover_type == MoverType::Ground
            && a.default_locomotion.acceleration >= a.default_locomotion.max_speed
            && a.default_locomotion.deceleration >= a.default_locomotion.max_speed
            && a.stance_orders(None).attack == AttackCommand::Attack
    })
    .ok_or("no instant ground unit")?;
    let structure = find(&world, |a| {
        matches!(a.shape, ShapeKind::BuildingDome { .. })
    })
    .ok_or("no structure")?;
    let other = find(&world, |a| {
        mobile(a)
            && a.unit_type_id != soldier
            && a.default_locomotion.mover_type == MoverType::Ground
            && a.stance_orders(None).attack == AttackCommand::Attack
    })
    .ok_or("no second mobile armed ground unit")?;
    let unarmed_no_a = with_no_a_command(&mut world, other)?;
    let air_only = find(&world, |a| {
        mobile(a)
            && a.stance_orders(None).attack == AttackCommand::Attack
            && a.stance_weapon_against(None, MoverType::Ground).is_none()
            && a.stance_weapon_against(None, MoverType::Air).is_some()
    })
    .ok_or("no mobile unit armed against air only")?;
    Ok(Fixture {
        world,
        kinds: Kinds {
            soldier,
            scanner,
            carrier,
            structure,
            sprinter,
            unarmed_no_a,
            air_only,
        },
    })
}

/// Rewrites `base`'s default stance in `world`'s catalog to carry no A command, and returns it.
fn with_no_a_command(world: &mut SimWorld, base: UnitTypeId) -> Result<UnitTypeId, Box<dyn Error>> {
    let archetype = world.catalog.get_mut(base)?;
    let orders = archetype.stance_orders(None);
    archetype.default_stance_orders = Some(StanceOrders {
        attack: AttackCommand::None,
        ..orders
    });
    Ok(base)
}

impl Fixture {
    fn spawn(
        &mut self,
        unit: UnitTypeId,
        owner: PlayerId,
        pos: SimVec2,
    ) -> Result<EntityId, Box<dyn Error>> {
        Ok(self.world.spawn_unit(unit, owner, pos)?)
    }

    fn command(
        &mut self,
        player: PlayerId,
        entities: Vec<EntityId>,
        order: UnitOrder,
        queue: bool,
    ) {
        let tick = self.world.current_tick;
        self.world.step(&TickBundle {
            tick: Tick(tick),
            commands: vec![PlayerCommand {
                player_id: player,
                entities,
                order,
                queue,
            }],
            state_checksum: None,
        });
    }

    fn follow(&mut self, entities: Vec<EntityId>, target: EntityId, kind: FollowKind, queue: bool) {
        self.command(ME, entities, UnitOrder::Follow { target, kind }, queue);
    }

    /// Admits `order` directly, between ticks, through the public movement admission: a unit
    /// destroyed this tick is still in the table there, as it is when its tick's commands run.
    fn admit(
        &mut self,
        player: PlayerId,
        entities: &[EntityId],
        order: &UnitOrder,
    ) -> Result<MovementReceipt, MovementAdmissionError> {
        self.world
            .try_issue_movement(player, entities, order, false)
    }

    fn outcome(&self) -> Result<MovementReceipt, MovementAdmissionError> {
        self.world
            .movement_outcomes()
            .last()
            .map_or(Err(MovementAdmissionError::EmptySelection), |o| {
                o.result.clone()
            })
    }

    fn idle(&mut self, ticks: u32) {
        for _ in 0..ticks {
            let tick = self.world.current_tick;
            self.world.step(&TickBundle {
                tick: Tick(tick),
                commands: Vec::new(),
                state_checksum: None,
            });
            assert_eq!(self.world.diagnostics(), []);
        }
    }

    fn front(&self, id: EntityId) -> Option<UnitOrder> {
        self.world.entities[&id].order_queue.front().cloned()
    }

    /// `id`'s collision radius, raw Q32.32.
    fn radius(&self, id: EntityId) -> i128 {
        let kind = self.world.entities[&id].unit_type_id;
        self.world
            .catalog
            .get(kind)
            .map_or(0, |a| i128::from(a.collision_radius.raw()))
    }

    /// `id`'s top speed, world units per tick, raw Q32.32.
    fn speed(&self, id: EntityId) -> i128 {
        let kind = self.world.entities[&id].unit_type_id;
        self.world
            .catalog
            .get(kind)
            .map_or(0, |a| i128::from(a.default_locomotion.max_speed.raw()))
    }

    /// The edge gap between `a` and `b`: centre distance less both radii, raw Q32.32.
    fn gap(&self, a: EntityId, b: EntityId) -> i128 {
        let (pa, pb) = (
            self.world.entities[&a].position,
            self.world.entities[&b].position,
        );
        let centre = checked_distance(pa, pb).map_or(i128::MAX, |d| i128::from(d.raw()));
        centre - self.radius(a) - self.radius(b)
    }

    /// The catalog's follow slop, raw Q32.32.
    fn slop(&self) -> i128 {
        i128::from(
            self.world
                .catalog
                .movement_rules()
                .follow_range_slop()
                .raw(),
        )
    }

    /// Whether `id` rests under its follow.
    fn rests(&self, id: EntityId) -> bool {
        self.world.entities[&id].movement.follow_rest.is_some()
    }

    /// Steps until `done` holds, at most `limit` ticks; returns the ticks taken.
    fn idle_until(&mut self, limit: u32, done: impl Fn(&Self) -> bool) -> Option<u32> {
        for tick in 1..=limit {
            self.idle(1);
            if done(self) {
                return Some(tick);
            }
        }
        None
    }

    fn walk(&mut self, id: EntityId, to: SimVec2, queue: bool) {
        self.command(ME, vec![id], UnitOrder::Move { target: to }, queue);
    }

    fn teleport(&mut self, id: EntityId, to: SimVec2) {
        if let Some(entity) = self.world.entities.get_mut(&id) {
            entity.teleport_to(to);
            entity.velocity = SimVec2::ZERO;
        }
    }
}

fn follow_of(target: EntityId, kind: FollowKind) -> UnitOrder {
    UnitOrder::Follow { target, kind }
}

/// P-2: every refusal of the target is typed and leaves every recipient's orders alone.
#[test]
fn a_follow_refuses_a_missing_dead_carried_housed_or_structure_target() -> TestResult {
    let mut f = fixture()?;
    let a = f.spawn(f.kinds.soldier, ME, at(10, 10))?;
    let dead = f.spawn(f.kinds.soldier, ME, at(14, 10))?;
    let housed = f.spawn(f.kinds.soldier, ME, at(16, 10))?;
    let carrier = f.spawn(f.kinds.carrier, ME, at(30, 30))?;
    let passenger = f.spawn(f.kinds.soldier, ME, at(30, 32))?;
    let dome = f.world.spawn_structure(f.kinds.structure, ME, 2, 30)?;
    f.command(ME, vec![passenger], UnitOrder::Load { carrier }, false);
    f.idle(300);
    assert_eq!(
        f.world.entities[&passenger].transport_carrier(),
        Some(carrier),
        "the passenger boards first"
    );
    if let Some(entity) = f.world.entities.get_mut(&dead) {
        entity.hp = SimScalar::ZERO;
    }
    if let Some(entity) = f.world.entities.get_mut(&housed) {
        entity.task.housed_in = Some(dome);
    }
    let cases = [
        (
            EntityId(9_999),
            MovementAdmissionError::FollowTargetMissing(EntityId(9_999)),
        ),
        (dead, MovementAdmissionError::FollowTargetDead(dead)),
        (
            passenger,
            MovementAdmissionError::FollowTargetAway(passenger),
        ),
        (housed, MovementAdmissionError::FollowTargetAway(housed)),
        (dome, MovementAdmissionError::FollowTargetImmobile(dome)),
    ];
    for (target, refusal) in cases {
        let order = follow_of(target, FollowKind::Move);
        assert_eq!(
            f.admit(ME, &[a], &order),
            Err(refusal.clone()),
            "{target:?}"
        );
        assert_eq!(f.front(a), None, "a refused follow changes nothing");
    }
    Ok(())
}

/// P-2: the selection is checked as for a move, before the target.
#[test]
fn a_follow_refuses_a_foreign_dead_or_carried_recipient_and_an_empty_selection() -> TestResult {
    let mut f = fixture()?;
    let target = f.spawn(f.kinds.soldier, ME, at(20, 20))?;
    let mine = f.spawn(f.kinds.soldier, ME, at(10, 10))?;
    let theirs = f.spawn(f.kinds.soldier, THEM, at(40, 40))?;
    let dead = f.spawn(f.kinds.soldier, ME, at(12, 10))?;
    let carrier = f.spawn(f.kinds.carrier, ME, at(30, 30))?;
    let passenger = f.spawn(f.kinds.soldier, ME, at(30, 32))?;
    f.command(ME, vec![passenger], UnitOrder::Load { carrier }, false);
    f.idle(300);
    if let Some(entity) = f.world.entities.get_mut(&dead) {
        entity.hp = SimScalar::ZERO;
    }
    let cases = [
        (
            vec![mine, theirs],
            MovementAdmissionError::ForeignRecipient(theirs),
        ),
        (
            vec![mine, dead],
            MovementAdmissionError::DeadRecipient(dead),
        ),
        (
            vec![mine, passenger],
            MovementAdmissionError::LoadedRecipient(passenger),
        ),
        (Vec::new(), MovementAdmissionError::EmptySelection),
        (
            vec![mine, EntityId(9_999)],
            MovementAdmissionError::MissingRecipient(EntityId(9_999)),
        ),
    ];
    let order = follow_of(target, FollowKind::Move);
    for (selection, refusal) in cases {
        assert_eq!(
            f.admit(ME, &selection, &order),
            Err(refusal.clone()),
            "{refusal:?}"
        );
        assert_eq!(f.front(mine), None, "a refused follow changes nothing");
    }
    assert_eq!(
        f.admit(PlayerId(9), &[mine], &order),
        Err(MovementAdmissionError::InvalidPlayer(PlayerId(9)))
    );
    f.command(ME, vec![mine, theirs], order, false);
    assert_eq!(
        f.outcome(),
        Err(MovementAdmissionError::ForeignRecipient(theirs)),
        "a refusal through a player command is reported as its outcome"
    );
    Ok(())
}

/// P-2: any owner's unit may be followed; the target itself and immobile members are skipped,
/// and the receipt counts the takers.
#[test]
fn the_target_and_immobile_members_are_skipped_and_the_receipt_counts_the_takers() -> TestResult {
    let mut f = fixture()?;
    let target = f.spawn(f.kinds.soldier, ME, at(20, 20))?;
    let enemy = f.spawn(f.kinds.scanner, THEM, at(16, 14))?;
    let a = f.spawn(f.kinds.soldier, ME, at(10, 10))?;
    let b = f.spawn(f.kinds.scanner, ME, at(12, 10))?;
    let anchored = f.spawn(f.kinds.soldier, ME, at(14, 10))?;
    if let Some(entity) = f.world.entities.get_mut(&anchored) {
        entity.is_immobile = true;
    }
    f.follow(
        vec![a, b, anchored, target],
        target,
        FollowKind::Move,
        false,
    );
    assert_eq!(f.outcome(), Ok(MovementReceipt { recipient_count: 2 }));
    for id in [a, b] {
        assert_eq!(f.front(id), Some(follow_of(target, FollowKind::Move)));
    }
    assert_eq!(f.front(target), None, "the clicked unit keeps its orders");
    assert_eq!(f.front(anchored), None, "an anchored member is skipped");

    f.follow(vec![a], enemy, FollowKind::Move, false);
    assert_eq!(f.outcome(), Ok(MovementReceipt { recipient_count: 1 }));
    assert_eq!(f.front(a), Some(follow_of(enemy, FollowKind::Move)));

    f.follow(vec![target], target, FollowKind::Move, false);
    assert_eq!(
        f.outcome(),
        Ok(MovementReceipt { recipient_count: 0 }),
        "a follow of oneself alone is admitted with no taker"
    );
    assert_eq!(f.front(target), None);
    Ok(())
}

/// P-2: `AcquireMove` reaches only the members whose settled stance has an A command.
#[test]
fn acquire_move_skips_members_without_an_a_command() -> TestResult {
    let mut f = fixture()?;
    let target = f.spawn(f.kinds.scanner, ME, at(20, 20))?;
    let no_a = f.spawn(f.kinds.unarmed_no_a, ME, at(10, 10))?;
    let scanner = f.spawn(f.kinds.scanner, ME, at(12, 10))?;
    f.follow(vec![no_a, scanner], target, FollowKind::AcquireMove, false);
    assert_eq!(f.outcome(), Ok(MovementReceipt { recipient_count: 1 }));
    assert_eq!(
        f.front(scanner),
        Some(follow_of(target, FollowKind::AcquireMove))
    );
    assert_eq!(f.front(no_a), None);
    f.follow(vec![no_a], target, FollowKind::Move, false);
    assert_eq!(f.outcome(), Ok(MovementReceipt { recipient_count: 1 }));
    assert_eq!(
        f.front(no_a),
        Some(follow_of(target, FollowKind::Move)),
        "a plain follow needs no A command"
    );
    Ok(())
}

/// P-2: with Shift a follow is queued behind a move, and is the front order once the move ends.
/// A follow is no route order, so it leaves the route-order count alone.
#[test]
fn shift_queues_a_follow_behind_a_move() -> TestResult {
    let mut f = fixture()?;
    let target = f.spawn(f.kinds.soldier, ME, at(30, 10))?;
    let a = f.spawn(f.kinds.soldier, ME, at(10, 10))?;
    f.command(ME, vec![a], UnitOrder::Move { target: at(14, 10) }, false);
    let issued = f.world.entities[&a].route_orders_issued;
    f.follow(vec![a], target, FollowKind::Move, true);
    assert_eq!(f.outcome(), Ok(MovementReceipt { recipient_count: 1 }));
    assert_eq!(f.world.entities[&a].order_queue.len(), 2);
    assert_eq!(f.world.entities[&a].route_orders_issued, issued);
    f.idle(200);
    assert_eq!(f.front(a), Some(follow_of(target, FollowKind::Move)));
    Ok(())
}

/// P-3: a follower of a friend walking a polyline at its own top speed stays within the dead
/// band: from the first tick it comes within the rest band until the target stops, its edge gap
/// is at most the slop plus the target's step and the touch margin (D-3, D-4). Both are of a kind
/// that reaches its top speed and stops within one tick, so no acceleration lag enters the bound.
#[test]
fn a_follower_keeps_within_the_dead_band_of_a_walking_friend() -> TestResult {
    let mut f = fixture()?;
    let target = f.spawn(f.kinds.sprinter, ME, at(10, 12))?;
    let follower = f.spawn(f.kinds.sprinter, ME, at(5, 12))?;
    f.follow(vec![follower], target, FollowKind::Move, false);
    f.walk(target, at(24, 12), false);
    f.walk(target, at(24, 30), true);
    f.walk(target, at(40, 30), true);
    let bound = f.slop() + f.speed(target) + TOUCH_MARGIN_RAW;
    let mut touched = false;
    for tick in 0..900 {
        f.idle(1);
        let walking = !f.world.entities[&target].order_queue.is_empty();
        let gap = f.gap(follower, target);
        touched |= gap <= TOUCH_MARGIN_RAW;
        if touched && walking {
            assert!(gap <= bound, "tick {tick}: gap {gap} above {bound}");
        }
        assert_eq!(
            f.front(follower),
            Some(follow_of(target, FollowKind::Move)),
            "tick {tick}"
        );
        if !walking && touched {
            return Ok(());
        }
    }
    Err("the target never finished its walk with the follower in the band".into())
}

/// P-4: by a standing target the follower rests within the band (no velocity after its glide,
/// `Idle`, its order kept); a displacement of the target by exactly the slop keeps it resting,
/// one raw unit more walks it on the next tick, and it rests touching the target again.
#[test]
fn a_follower_rests_by_a_standing_target_and_resumes_only_past_the_slop() -> TestResult {
    let mut f = fixture()?;
    let target = f.spawn(f.kinds.soldier, ME, at(24, 24))?;
    let follower = f.spawn(f.kinds.soldier, ME, at(14, 24))?;
    f.follow(vec![follower], target, FollowKind::Move, false);
    let settled =
        |f: &Fixture| f.rests(follower) && f.world.entities[&follower].velocity == SimVec2::ZERO;
    f.idle_until(400, settled)
        .ok_or("the follower never came to rest")?;
    let entity = &f.world.entities[&follower];
    assert_eq!(entity.current_anim, AnimState::Idle);
    assert_eq!(f.front(follower), Some(follow_of(target, FollowKind::Move)));
    assert!(f.gap(follower, target) <= TOUCH_MARGIN_RAW);
    let anchor = entity.movement.follow_rest.ok_or("rests")?;
    let slop = f.world.catalog.movement_rules().follow_range_slop();

    f.teleport(target, SimVec2::new(anchor.x + slop, anchor.y));
    for tick in 0..50 {
        f.idle(1);
        assert_eq!(
            f.world.entities[&follower].movement.follow_rest,
            Some(anchor),
            "tick {tick}: a drift of exactly the slop keeps the rest"
        );
        assert_eq!(f.world.entities[&follower].velocity, SimVec2::ZERO);
    }

    let beyond = SimScalar::from_raw(slop.raw() + 1);
    f.teleport(target, SimVec2::new(anchor.x + beyond, anchor.y));
    f.idle(1);
    assert!(!f.rests(follower), "one raw unit past the slop walks it");
    assert_ne!(f.world.entities[&follower].velocity, SimVec2::ZERO);
    f.idle_until(200, settled)
        .ok_or("the follower never rested again")?;
    assert!(f.gap(follower, target) <= TOUCH_MARGIN_RAW);
    assert_eq!(f.front(follower), Some(follow_of(target, FollowKind::Move)));
    Ok(())
}

/// P-5: the follow ends when its target dies or boards a carrier, the follower gliding to rest.
#[test]
fn a_follow_ends_when_its_target_dies_or_boards() -> TestResult {
    let mut f = fixture()?;
    let doomed = f.spawn(f.kinds.soldier, ME, at(30, 10))?;
    let mourner = f.spawn(f.kinds.soldier, ME, at(10, 10))?;
    let boarder = f.spawn(f.kinds.soldier, ME, at(30, 30))?;
    let escort = f.spawn(f.kinds.soldier, ME, at(10, 30))?;
    let carrier = f.spawn(f.kinds.carrier, ME, at(36, 36))?;
    f.follow(vec![mourner], doomed, FollowKind::Move, false);
    f.follow(vec![escort], boarder, FollowKind::Move, false);
    f.idle(20);
    assert!(
        f.world.entities[&mourner].velocity != SimVec2::ZERO,
        "it walks"
    );
    if let Some(entity) = f.world.entities.get_mut(&doomed) {
        entity.hp = SimScalar::ZERO;
    }
    f.idle(2);
    assert_eq!(f.front(mourner), None, "the follow ended with its target");
    f.idle_until(25, |f| f.world.entities[&mourner].velocity == SimVec2::ZERO)
        .ok_or("the follower glides to rest")?;

    f.command(ME, vec![boarder], UnitOrder::Load { carrier }, false);
    f.idle_until(400, |f| {
        f.world.entities[&boarder].transport_carrier() == Some(carrier)
    })
    .ok_or("the target boards")?;
    f.idle(1);
    assert_eq!(
        f.front(escort),
        None,
        "the follow ended when its target boarded"
    );
    Ok(())
}

/// P-5: with a move queued behind it the follow ends once its target is reached, or at once when
/// the target dies first, and the move runs; alone it lasts.
#[test]
fn a_follow_with_an_order_behind_it_ends_on_reaching_its_target() -> TestResult {
    let mut f = fixture()?;
    let leader_a = f.spawn(f.kinds.soldier, ME, at(20, 10))?;
    let walker = f.spawn(f.kinds.soldier, ME, at(8, 10))?;
    let spot_p = at(20, 30);
    f.follow(vec![walker], leader_a, FollowKind::Move, false);
    f.walk(walker, spot_p, true);
    f.idle_until(300, |f| {
        !matches!(f.front(walker), Some(UnitOrder::Follow { .. }))
    })
    .ok_or("the follow never ended")?;
    assert!(
        f.gap(walker, leader_a) <= TOUCH_MARGIN_RAW + f.speed(walker),
        "it reached A"
    );
    assert_eq!(f.front(walker), Some(UnitOrder::Move { target: spot_p }));
    f.idle_until(400, |f| f.front(walker).is_none())
        .ok_or("the move behind the follow never ended")?;

    let leader_b = f.spawn(f.kinds.soldier, ME, at(40, 40))?;
    let second = f.spawn(f.kinds.soldier, ME, at(8, 40))?;
    let spot_q = at(8, 30);
    f.follow(vec![second], leader_b, FollowKind::Move, false);
    f.walk(second, spot_q, true);
    f.idle(5);
    if let Some(entity) = f.world.entities.get_mut(&leader_b) {
        entity.hp = SimScalar::ZERO;
    }
    f.idle(2);
    assert_eq!(f.front(second), Some(UnitOrder::Move { target: spot_q }));

    let leader = f.spawn(f.kinds.soldier, ME, at(30, 20))?;
    let loyal = f.spawn(f.kinds.soldier, ME, at(36, 20))?;
    f.follow(vec![loyal], leader, FollowKind::Move, false);
    f.walk(leader, at(30, 34), false);
    f.idle_until(300, |f| f.world.entities[&leader].order_queue.is_empty())
        .ok_or("the leader never stopped")?;
    f.idle(500);
    assert_eq!(f.front(loyal), Some(follow_of(leader, FollowKind::Move)));
    assert!(f.rests(loyal));
    Ok(())
}

/// The ids reachable from `root` through the "rests touching" relation of D-4: a follower within
/// the rest band of the target, or of a resting follower.
fn touching_graph(f: &Fixture, root: EntityId, followers: &[EntityId]) -> Vec<EntityId> {
    let mut reached = vec![root];
    let mut frontier = vec![root];
    while let Some(node) = frontier.pop() {
        for &id in followers {
            if !reached.contains(&id) && f.gap(id, node) <= TOUCH_MARGIN_RAW {
                reached.push(id);
                frontier.push(id);
            }
        }
    }
    reached
}

/// The 12 points of a ring of `radius` cells round `centre`, by whole-cell offsets.
fn ring(centre: (i32, i32), radius: i32) -> Vec<SimVec2> {
    let r = radius;
    let h = radius * 7 / 10;
    let q = radius / 2;
    let s = radius * 87 / 100;
    [
        (r, 0),
        (s, q),
        (h, h),
        (q, s),
        (0, r),
        (-q, s),
        (-h, h),
        (-s, q),
        (-r, 0),
        (-s, -q),
        (0, -r),
        (q, -s),
    ]
    .into_iter()
    .map(|(dx, dy)| at(centre.0 + dx, centre.1 + dy))
    .collect()
}

/// Asserts P-6's settled state: every follower rests with its order, the touching graph reaches
/// all of them, and the target stands within D-α's resting bound of `home`.
fn assert_bunched(f: &Fixture, target: EntityId, followers: &[EntityId], home: SimVec2) {
    for &id in followers {
        assert!(f.rests(id), "{id:?} rests");
        assert_eq!(f.front(id), Some(follow_of(target, FollowKind::Move)));
    }
    let reached = touching_graph(f, target, followers);
    assert_eq!(
        reached.len(),
        followers.len() + 1,
        "the rest graph is connected"
    );
    let sum = f.radius(target) + f.radius(followers[0]);
    let moved = checked_distance(f.world.entities[&target].position, home)
        .map_or(i128::MAX, |d| i128::from(d.raw()));
    assert!(
        moved <= resting_bound_raw(&f.world, sum),
        "the target was pushed {moved} raw units"
    );
}

/// P-6: twelve followers started on a ring of radius 10 round a standing target all rest within
/// the walk plus the stall limit, connected to the target through touching rests, none giving its
/// order up and none pushing the target beyond D-α's resting bound; after the target walks 20 and
/// stops, they bunch round it again.
#[test]
fn twelve_followers_bunch_round_their_target_and_again_after_it_moves() -> TestResult {
    let mut f = fixture()?;
    let target = f.spawn(f.kinds.soldier, ME, at(24, 14))?;
    let mut followers = Vec::new();
    for point in ring((24, 14), 10) {
        followers.push(f.spawn(f.kinds.soldier, ME, point)?);
    }
    f.follow(followers.clone(), target, FollowKind::Move, false);
    let walk = u32::try_from((10_i128 << 32) / f.speed(target).max(1) + 1)?;
    let budget = walk + STALL_ABANDON_TICKS;
    let all = |f: &Fixture| followers.iter().all(|&id| f.rests(id));
    let home = f.world.entities[&target].position;
    f.idle_until(budget, |f| all(f))
        .ok_or("not every follower rested")?;
    f.idle(25);
    assert_bunched(&f, target, &followers, home);

    f.walk(target, at(24, 34), false);
    f.idle_until(400, |f| f.world.entities[&target].order_queue.is_empty())
        .ok_or("the target never arrived")?;
    let home = f.world.entities[&target].position;
    f.idle_until(budget, |f| all(f))
        .ok_or("not every follower rested again")?;
    f.idle(25);
    assert_bunched(&f, target, &followers, home);
    Ok(())
}

/// P-8: a resting follower stands as an idle body and a walking one does not; a target walking
/// back through two resting followers gets through as through idle units, in at most the ticks
/// of the same walk unobstructed plus `STALL_REPATH_TICKS`.
#[test]
fn resting_followers_yield_to_their_target_walking_back_through_them() -> TestResult {
    let goal = at(6, 24);
    let mut alone = fixture()?;
    let solo = alone.spawn(alone.kinds.soldier, ME, at(24, 24))?;
    alone.walk(solo, goal, false);
    let free = alone
        .idle_until(600, |f| f.world.entities[&solo].order_queue.is_empty())
        .ok_or("the unobstructed walk never ended")?;

    let mut f = fixture()?;
    let target = f.spawn(f.kinds.soldier, ME, at(24, 24))?;
    let first = f.spawn(f.kinds.soldier, ME, at(18, 24))?;
    let second = f.spawn(f.kinds.soldier, ME, at(14, 24))?;
    f.follow(vec![first, second], target, FollowKind::Move, false);
    assert!(
        !f.world.entities[&first].stands_idle(),
        "a walking follower is no idle body"
    );
    f.idle_until(400, |f| f.rests(first) && f.rests(second))
        .ok_or("the followers never rested")?;
    assert!(f.world.entities[&first].stands_idle());
    assert!(f.world.entities[&second].stands_idle());
    assert!(
        !f.world.entities[&first].is_idle(),
        "acquisition still sees an order"
    );

    let start = f.world.entities[&target].position;
    f.walk(target, goal, false);
    let taken = f
        .idle_until(600, |f| f.world.entities[&target].order_queue.is_empty())
        .ok_or("the target never got through")?;
    assert!(
        taken <= free + STALL_REPATH_TICKS,
        "through its followers in {taken} ticks, {free} alone"
    );
    let arrived = f.world.entities[&target].position;
    assert_ne!(arrived, start);
    Ok(())
}

/// The scene of P-7: a friend to follow at the far end of open ground, and an enemy of the
/// soldier's kind holding position beside the follower's way, nearer than the follower's scan
/// range but out of the enemy's own weapon reach, with one hit point. Returns the follower,
/// the friend and the enemy.
fn passing_scene(f: &mut Fixture, kind: FollowKind) -> Result<[EntityId; 3], Box<dyn Error>> {
    let arch = f.world.catalog.get(f.kinds.soldier)?;
    let weapon = arch
        .weapon
        .as_ref()
        .or(arch.ground_weapon.as_ref())
        .ok_or("armed")?;
    let reach = weapon.max_range + arch.collision_radius + arch.collision_radius;
    let scan = arch.scan_range + arch.collision_radius + arch.collision_radius;
    // Whole cells past the reach plus one: the raw value rounded up to the next whole unit.
    let offset = i32::try_from(((reach + SimScalar::ONE).raw() >> 32) + 1)?;
    if SimScalar::from_num(offset) + SimScalar::ONE > scan {
        return Err("the soldier's scan range does not exceed its reach by two".into());
    }
    let friend = f.spawn(f.kinds.soldier, ME, at(40, 10))?;
    let follower = f.spawn(f.kinds.soldier, ME, at(6, 10))?;
    let enemy = f.spawn(f.kinds.soldier, THEM, at(20, 10 + offset))?;
    f.command(THEM, vec![enemy], UnitOrder::HoldPosition, false);
    if let Some(entity) = f.world.entities.get_mut(&enemy) {
        entity.hp = SimScalar::ONE;
    }
    f.follow(vec![follower], friend, kind, false);
    Ok([follower, friend, enemy])
}

/// P-7 (D-6; S7 "the attack command will stick"): a Scan Move on a unit acquires an enemy in scan
/// range, fights it, and once it is dead follows again and rests by its target.
#[test]
fn a_scan_move_follower_fights_on_the_way_and_follows_again() -> TestResult {
    let mut f = fixture()?;
    let [follower, friend, enemy] = passing_scene(&mut f, FollowKind::AcquireMove)?;
    let mut fought = false;
    for _ in 0..800 {
        f.idle(1);
        fought |= matches!(
            f.front(follower),
            Some(UnitOrder::AttackTarget { target, .. }) if target == enemy
        );
        if fought && !f.world.entities.contains_key(&enemy) && f.rests(follower) {
            assert_eq!(
                f.front(follower),
                Some(follow_of(friend, FollowKind::AcquireMove))
            );
            assert!(f.gap(follower, friend) <= TOUCH_MARGIN_RAW);
            return Ok(());
        }
    }
    Err(format!("fought {fought}; the follower never rested by its friend after the fight").into())
}

/// P-7 (D-6): a plain follow acquires nothing: in the same scene the follower walks past the
/// enemy, its order the follow on every tick, and the enemy lives.
#[test]
fn a_plain_follower_acquires_nothing() -> TestResult {
    let mut f = fixture()?;
    let [follower, friend, enemy] = passing_scene(&mut f, FollowKind::Move)?;
    for tick in 0..800 {
        f.idle(1);
        assert_eq!(
            f.front(follower),
            Some(follow_of(friend, FollowKind::Move)),
            "tick {tick}"
        );
        if f.rests(follower) {
            assert!(f.world.entities.contains_key(&enemy), "the enemy lives");
            return Ok(());
        }
    }
    Err("the follower never rested by its friend".into())
}

/// P-7 (D-5, the B-195 rule): a follow of an enemy lost to fog walks to where the enemy was last
/// seen and ends there; a follow of an enemy never seen under the order ends at once.
#[test]
fn a_follow_of_an_enemy_lost_to_fog_ends_at_its_last_seen_point() -> TestResult {
    let mut f = fixture()?;
    let follower = f.spawn(f.kinds.soldier, ME, at(6, 10))?;
    let enemy = f.spawn(f.kinds.scanner, THEM, at(12, 10))?;
    f.follow(vec![follower], enemy, FollowKind::Move, false);
    f.idle(5);
    let seen = f.world.entities[&follower]
        .movement
        .last_seen
        .ok_or("the enemy is seen under the follow")?;
    assert_eq!(seen.target, enemy);
    let last = f.world.entities[&enemy].position;
    f.teleport(enemy, at(44, 44));
    f.idle_until(400, |f| f.front(follower).is_none())
        .ok_or("the follow never ended")?;
    let reached = checked_distance(f.world.entities[&follower].position, last)
        .map_or(i128::MAX, |d| i128::from(d.raw()));
    assert!(
        reached <= 3_i128 << 32,
        "it walked to the last-seen point ({reached})"
    );

    let unseen = f.spawn(f.kinds.scanner, THEM, at(44, 4))?;
    let second = f.spawn(f.kinds.soldier, ME, at(4, 44))?;
    f.follow(vec![second], unseen, FollowKind::Move, false);
    assert_eq!(
        f.outcome(),
        Ok(MovementReceipt { recipient_count: 1 }),
        "visibility is not checked at admission"
    );
    f.idle(1);
    assert_eq!(
        f.front(second),
        None,
        "a follow of an enemy never seen ends"
    );
    Ok(())
}

/// A completed producer of `ME` that trains a mobile ground product without the harvest
/// capability or prerequisites, a town hall of its faction for supply, and that product.
fn barracks(f: &mut Fixture) -> Result<(EntityId, UnitTypeId), Box<dyn Error>> {
    let found = f.world.catalog.archetypes().find_map(|producer| {
        if !matches!(producer.shape, ShapeKind::BuildingDome { .. })
            || producer.capabilities.auto_rally.is_some()
        {
            return None;
        }
        producer.trains_units.iter().find_map(|slug| {
            let product = f.world.catalog.get_by_slug(slug)?;
            (product.default_locomotion.mover_type == MoverType::Ground
                && !product.is_immobile_by_default()
                && product.capabilities.harvester.is_none()
                && product.requires_structures.is_empty())
            .then_some((
                producer.unit_type_id,
                producer.faction,
                product.unit_type_id,
            ))
        })
    });
    let (producer, faction, product) = found.ok_or("no producer of a ground soldier")?;
    let hall = find(&f.world, |a| {
        a.faction == faction && a.capabilities.auto_rally.is_some()
    })
    .ok_or("no town hall")?;
    f.world.spawn_structure(hall, ME, 2, 2)?;
    let barracks = f.world.spawn_structure(producer, ME, 2, 36)?;
    let bank = &mut f.world.player_resources[sim_types::PlayerSlot::ALL[0]];
    bank.minerals = 100_000;
    bank.gas = 100_000;
    Ok((barracks, product))
}

/// P-10: the follow through player commands alone. Three soldiers and a carrier follow a walking
/// soldier, an unarmed unit Scan-Moves on it, a structure rallies to it and trains a unit; the
/// soldier walks a route and stops, and all of them rest round it; when enemies kill it, every
/// follower's orders are empty.
#[test]
fn the_follow_works_through_player_commands_alone() -> TestResult {
    let mut f = fixture()?;
    let (producer, product) = barracks(&mut f)?;
    let leader = f.spawn(f.kinds.soldier, ME, at(12, 20))?;
    let mut followers = Vec::new();
    for (x, y) in [(6, 18), (6, 20), (6, 22)] {
        followers.push(f.spawn(f.kinds.soldier, ME, at(x, y))?);
    }
    let carrier = f.spawn(f.kinds.carrier, ME, at(4, 20))?;
    let scanner = f.spawn(f.kinds.scanner, ME, at(4, 24))?;
    let mut enemies = Vec::new();
    for x in 40..46 {
        enemies.push(f.spawn(f.kinds.soldier, THEM, at(x, 44))?);
    }
    f.command(THEM, enemies.clone(), UnitOrder::HoldPosition, false);
    let mut walkers = followers.clone();
    walkers.push(carrier);
    f.follow(walkers, leader, FollowKind::Move, false);
    f.follow(vec![scanner], leader, FollowKind::AcquireMove, false);
    f.command(
        ME,
        vec![producer],
        UnitOrder::SetRally {
            target: sim_types::RallyTarget::Unit(leader),
            slot: None,
        },
        false,
    );
    f.command(
        ME,
        vec![producer],
        UnitOrder::Produce { unit_type: product },
        false,
    );
    f.walk(leader, at(24, 20), false);
    f.walk(leader, at(24, 30), true);
    let next = f.world.next_entity_id;
    let child = EntityId(next);
    f.idle_until(1_000, |f| f.world.entities.contains_key(&child))
        .ok_or("the unit was never trained")?;
    assert_eq!(f.front(child), Some(follow_of(leader, FollowKind::Move)));
    followers.extend([carrier, scanner, child]);
    let all = |f: &Fixture| followers.iter().all(|&id| f.rests(id));
    f.idle_until(1_500, |f| {
        f.world.entities[&leader].order_queue.is_empty() && all(f)
    })
    .ok_or("not every follower rested round the leader")?;
    let reached = touching_graph(&f, leader, &followers);
    assert_eq!(reached.len(), followers.len() + 1, "they rest round it");

    f.command(THEM, enemies, UnitOrder::attack(leader), false);
    f.idle_until(1_500, |f| !f.world.entities.contains_key(&leader))
        .ok_or("the enemies never killed the leader")?;
    // The follows end in the movement phase after the leader's death; a tick later an idle
    // follower may acquire an enemy by itself.
    f.idle(1);
    for id in followers {
        if let Some(entity) = f.world.entities.get(&id) {
            assert!(
                entity.order_queue.is_empty(),
                "{id:?}: {:?}",
                entity.order_queue
            );
        }
    }
    Ok(())
}

/// The point `gap` world units, edge to edge, east of `follower`'s centre for a unit of `kind`.
fn east_at_gap(
    f: &Fixture,
    follower: EntityId,
    kind: UnitTypeId,
    gap: SimScalar,
) -> Result<SimVec2, Box<dyn Error>> {
    let from = f.world.entities[&follower].position;
    let radii = f
        .world
        .catalog
        .get(f.world.entities[&follower].unit_type_id)?
        .collision_radius
        + f.world.catalog.get(kind)?.collision_radius;
    Ok(SimVec2::new(from.x + radii + gap, from.y))
}

/// An enemy soldier holding position, placed `gap` world units, edge to edge, east of a new
/// follower of `kind` at `home`; the follower is then ordered to follow it (with `then` queued
/// behind, if any). Returns the follower and the enemy.
fn enemy_ahead(
    f: &mut Fixture,
    kind: UnitTypeId,
    home: SimVec2,
    gap: SimScalar,
    then: Option<UnitOrder>,
) -> Result<[EntityId; 2], Box<dyn Error>> {
    let follower = f.spawn(kind, ME, home)?;
    let enemy = f.spawn(f.kinds.soldier, THEM, at(46, 46))?;
    f.command(THEM, vec![enemy], UnitOrder::HoldPosition, false);
    let place = east_at_gap(f, follower, f.kinds.soldier, gap)?;
    f.teleport(enemy, place);
    if let Some(entity) = f.world.entities.get_mut(&enemy) {
        entity.hp = SimScalar::from_num(10_000);
    }
    f.follow(vec![follower], enemy, FollowKind::Move, false);
    let followed = matches!(f.front(follower), Some(UnitOrder::Follow { .. }));
    let attacks = matches!(f.front(follower), Some(UnitOrder::AttackTarget { .. }));
    if !followed && !attacks {
        return Err(format!("the follow was not kept: {:?}", f.front(follower)).into());
    }
    if let Some(order) = then {
        f.command(ME, vec![follower], order, true);
    }
    Ok([follower, enemy])
}

/// Steps until `follower`'s front order is an attack on `enemy`, at most `limit` ticks. Returns
/// the edge gap at the start of the tick it switched in and at the start of the tick before,
/// raw Q32.32; every earlier tick's front order is the follow.
fn switch_gaps(
    f: &mut Fixture,
    follower: EntityId,
    enemy: EntityId,
    limit: u32,
) -> Result<(i128, i128), Box<dyn Error>> {
    let mut before = i128::MAX;
    for tick in 0..limit {
        let start = f.gap(follower, enemy);
        f.idle(1);
        match f.front(follower) {
            Some(UnitOrder::AttackTarget { target, origin }) if target == enemy => {
                assert_eq!(origin, AttackOrigin::Explicit, "the attack is the player's");
                return Ok((start, before));
            }
            Some(UnitOrder::Follow { target, .. }) if target == enemy => before = start,
            other => return Err(format!("tick {tick}: front order {other:?}").into()),
        }
    }
    Err("the follower never switched to attacking".into())
}

/// The catalog's follow-acquire range, raw Q32.32.
fn acquire_range(f: &Fixture) -> i128 {
    i128::from(
        f.world
            .catalog
            .movement_rules()
            .follow_acquire_range()
            .raw(),
    )
}

/// Amendment 1 test 1 (B-221; §2.2 rule 7, S2, S5, S6): an armed follower of an enemy it can hit
/// switches to attacking it once the edge gap is 6, the shipped `FollowAcquireRange`, and not at
/// 6.5: placed 6.5 away it still follows after its first tick and switches only once the gap at
/// a tick's start is at most 6; placed 6 away it switches on its first tick.
#[test]
fn an_armed_follower_switches_to_attacking_its_enemy_within_the_acquire_range() -> TestResult {
    let mut f = fixture()?;
    assert_eq!(
        acquire_range(&f),
        6_i128 << 32,
        "the shipped range is 5.0.14's 6"
    );
    let six_and_a_half = SimScalar::from_num(6) + SimScalar::HALF;
    let kind = f.kinds.soldier;
    let [follower, enemy] = enemy_ahead(&mut f, kind, at(4, 10), six_and_a_half, None)?;
    f.idle(1);
    assert_eq!(
        f.front(follower),
        Some(follow_of(enemy, FollowKind::Move)),
        "at 6.5 the follow stands"
    );
    let (at_switch, before) = switch_gaps(&mut f, follower, enemy, 200)?;
    assert!(at_switch <= acquire_range(&f), "switched at {at_switch}");
    assert!(before > acquire_range(&f), "still followed at {before}");
    assert_eq!(f.world.entities[&follower].current_target, Some(enemy));

    let six = SimScalar::from_num(6);
    let kind = f.kinds.soldier;
    // The follow's own tick reads the gap of 6 before anything moves: it switches at once.
    let [second, other] = enemy_ahead(&mut f, kind, at(4, 30), six, None)?;
    assert_eq!(
        f.front(second),
        Some(UnitOrder::AttackTarget {
            target: other,
            origin: AttackOrigin::Explicit
        }),
        "at 6 it attacks on the follow's own tick"
    );
    Ok(())
}

/// Amendment 1 test 2: a follower whose weapons reach air units only cannot attack the ground
/// enemy it follows, so it keeps following it until it rests by it.
#[test]
fn a_follower_that_cannot_hit_its_enemy_keeps_following() -> TestResult {
    let mut f = fixture()?;
    let kind = f.kinds.air_only;
    let [follower, enemy] = enemy_ahead(&mut f, kind, at(4, 10), SimScalar::from_num(7), None)?;
    for tick in 0..400 {
        f.idle(1);
        assert_eq!(
            f.front(follower),
            Some(follow_of(enemy, FollowKind::Move)),
            "tick {tick}"
        );
        if f.rests(follower) {
            return Ok(());
        }
    }
    Err("the follower never rested by its enemy".into())
}

/// Amendment 1 test 3: the switch replaces only the front follow; an order queued behind it
/// stays behind the attack.
#[test]
fn the_switch_keeps_the_orders_queued_behind_the_follow() -> TestResult {
    let mut f = fixture()?;
    let later = UnitOrder::Move { target: at(4, 40) };
    let kind = f.kinds.soldier;
    let [follower, enemy] = enemy_ahead(
        &mut f,
        kind,
        at(4, 10),
        SimScalar::from_num(7),
        Some(later.clone()),
    )?;
    switch_gaps(&mut f, follower, enemy, 200)?;
    let queue: Vec<UnitOrder> = f.world.entities[&follower]
        .order_queue
        .iter()
        .cloned()
        .collect();
    assert_eq!(
        queue,
        vec![
            UnitOrder::AttackTarget {
                target: enemy,
                origin: AttackOrigin::Explicit
            },
            later
        ]
    );
    Ok(())
}

/// Amendment 1 test 4: the range is read from the catalog's movement rules: with a range of 3
/// the follower switches once the gap at a tick's start is at most 3, and not while it is more.
#[test]
fn the_acquire_range_is_read_from_the_movement_rules() -> TestResult {
    let mut f = fixture()?;
    let rules = f
        .world
        .catalog
        .movement_rules()
        .with_follow_acquire_range(3)?;
    f.world.catalog.set_movement_rules(rules);
    assert_eq!(acquire_range(&f), 3_i128 << 32);
    let kind = f.kinds.soldier;
    let [follower, enemy] = enemy_ahead(&mut f, kind, at(4, 10), SimScalar::from_num(5), None)?;
    let (at_switch, before) = switch_gaps(&mut f, follower, enemy, 200)?;
    assert!(at_switch <= 3_i128 << 32, "switched at {at_switch}");
    assert!(before > 3_i128 << 32, "still followed at {before}");
    Ok(())
}

/// Amendment 1 test 5: a follow of one's own unit never switches, however close: an armed
/// follower of a friend rests by it with the follow its order on every tick.
#[test]
fn a_follow_of_a_friend_never_switches() -> TestResult {
    let mut f = fixture()?;
    let follower = f.spawn(f.kinds.soldier, ME, at(4, 10))?;
    let friend = f.spawn(f.kinds.soldier, ME, at(12, 10))?;
    f.follow(vec![follower], friend, FollowKind::Move, false);
    for tick in 0..400 {
        f.idle(1);
        assert_eq!(
            f.front(follower),
            Some(follow_of(friend, FollowKind::Move)),
            "tick {tick}"
        );
        if f.rests(follower) {
            f.idle(25);
            assert_eq!(f.front(follower), Some(follow_of(friend, FollowKind::Move)));
            return Ok(());
        }
    }
    Err("the follower never rested by its friend".into())
}
