//! Behavioural tests for cast facing (plan `2026-12-14-cast-facing`, B-367; `StarCraft` II
//! 5.0.14's `Arc` of a `CAbilEffect` ability).
//!
//! # Responsibility
//! Pins the rules of plan §2.2 through the public world API: a caster whose target bears outside
//! half its ability's arc turns its hull at its own rate and casts on the tick the turn brings the
//! target inside (P-1, P-4, P-6); a caster that already faces casts on the order's tick (P-2); an
//! unrestricted arc never turns (P-3); a holding caster turns in place (P-5); a teleport aimed at
//! a point turns to it too, keeps the caster's other orders and turns in place on Hold Position
//! (Amendment 1, B-371); the heading the gate
//! predicts is the one the motion commit makes, tick by tick (P-7); a target that leaves the range
//! while the caster turns makes it approach, and the energy is paid once (P-8); the automatic
//! re-cast of a re-executable channel faces its target too (P-11, see the plan's `## As built`).
//!
//! # How it fits
//! Round A of the plan (WP2) wires the gate with every shipped arc at `360`; these tests author
//! the arcs they need on scratch abilities or on a scratch copy of a shipped ability, so they
//! measure the gate before WP3 authors the 5.0.14 arcs.
//!
//! # Invariants
//! Casters are scratch archetypes cloned from the first shipped mobile ground or air unit, given
//! the hull rates each test needs, never a shipped identity (charter C5), except P-4 and P-11,
//! which edit the shipped Liberator and Phoenix analogues' rows by slug. Angles are binary angle
//! units (65 536 per turn); ticks are steps of the world.

#![allow(clippy::expect_used, clippy::too_many_lines)]

#[path = "support/effect_world.rs"]
mod support;

use sim_core::catalog::UnitArchetype;
use sim_core::SimWorld;
use sim_types::{
    AbilityEffectSpec, AbilitySpec, AbilityTargetKind, ChannelSpec, EntityId, ModeDirection,
    MoverType, PlayerCommand, PlayerId, ShapeKind, SimAngle, SimScalar, SimVec2, Tick, TickBundle,
    UnitOrder, UnitTypeId,
};

type TestResult = Result<(), Box<dyn std::error::Error>>;

const STATUSES: &str = r#"(name: "facing_hold", duration_ticks: 1000.0, channelled: true)"#;

/// A long-lived area at the cast's point that hurts nothing, and a channelled hold on a unit.
const EFFECTS: &str = r#"
    (name: "facing_zone", node: Persistent((anchor: TargetPoint, period_ticks: 1000.0, count: 1,
        periodic: Some(Search((radius: 1.0, child: Damage((amount: 0.0)))))))),
    (name: "facing_beam", node: Persistent((anchor: TargetUnit, channelled: true,
        initial: Some(ApplyStatus((status: "facing_hold"))),
        periodic: Some(ApplyStatus((status: "facing_hold"))), period_ticks: 10.0, count: 4))),
"#;

/// 55.99° per tick, the hull rate of the High Templar, Infestor and Viper analogues, in binary
/// units (`units.ron` `turn_rate_deg_per_tick`, rounded to the nearest unit).
const TEMPLAR_RATE: u16 = 10_193;

/// The scratch abilities' cost and the casters' pool.
const COST: i32 = 50;
const POOL: i32 = 200;

/// The scratch casts' range, world units from the caster's edge.
const RANGE: i32 = 6;

fn n(value: i32) -> SimScalar {
    SimScalar::from_i32(value)
}

fn at(x: f32, y: f32) -> SimVec2 {
    SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(y))
}

fn world() -> SimWorld {
    let mut w = support::world(STATUSES, EFFECTS);
    // One tick computes vision, which a cast on a unit needs.
    step(&mut w, Vec::new());
    w
}

fn step(w: &mut SimWorld, commands: Vec<PlayerCommand>) {
    let tick = Tick(w.current_tick);
    w.step(&TickBundle {
        tick,
        commands,
        state_checksum: None,
    });
    let diagnostics: Vec<_> = w.drain_diagnostics().collect();
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

fn command(unit: EntityId, order: UnitOrder) -> PlayerCommand {
    PlayerCommand {
        player_id: PlayerId(0),
        entities: vec![unit],
        order,
        queue: false,
    }
}

fn cast_at(unit: EntityId, point: SimVec2) -> PlayerCommand {
    command(
        unit,
        UnitOrder::CastAbility {
            ability_index: 0,
            target_pos: Some(point),
            target_entity: None,
        },
    )
}

fn cast_on(unit: EntityId, target: EntityId) -> PlayerCommand {
    command(
        unit,
        UnitOrder::CastAbility {
            ability_index: 0,
            target_pos: None,
            target_entity: Some(target),
        },
    )
}

/// The bearing from `from` to `to`, as the gate measures it.
fn bearing(from: SimVec2, to: SimVec2) -> SimAngle {
    let d = to - from;
    SimAngle::atan2(d.y, d.x)
}

/// A scratch ability of `target_kind` rooted at `effect`, with the arc `arc_deg`.
fn ability(target_kind: AbilityTargetKind, effect: &str, arc_deg: i32) -> AbilitySpec {
    AbilitySpec {
        name: format!("Facing {effect}"),
        target_kind,
        energy_cost: n(COST),
        cooldown_ticks: 0,
        cast_range: n(RANGE),
        effect: AbilityEffectSpec::Effect(effect.into()),
        leave_name: None,
        cast_backswing_ticks: 0,
        single_caster: false,
        target_filter: None,
        origin: None,
        usage: sim_types::AbilityUsage::default(),
        stops_without_deceleration: false,
        casts_while_moving: false,
        facing_arc_deg: n(arc_deg),
        transient: false,
        channel: None,
    }
}

/// The first shipped mobile archetype on `mover`, the template of a scratch caster.
fn template(w: &SimWorld, mover: MoverType) -> Result<UnitArchetype, Box<dyn std::error::Error>> {
    Ok(w.catalog
        .archetypes()
        .filter(|a| !matches!(a.shape, ShapeKind::BuildingDome { .. }))
        .find(|a| {
            a.default_locomotion.mover_type == mover
                && a.default_locomotion.max_speed > SimScalar::ZERO
        })
        .ok_or("a shipped mobile unit")?
        .clone())
}

/// How a scratch caster moves and what it casts.
struct Caster {
    mover: MoverType,
    /// Hull rate, binary units per tick, moving and stationary.
    rate: u16,
    /// Deceleration, world units per tick per tick; `None` keeps the template's speed as an
    /// instant stop.
    deceleration: Option<f32>,
    ability: AbilitySpec,
}

/// Registers the scratch caster archetype of `caster`; its id.
fn register(w: &mut SimWorld, caster: Caster) -> Result<UnitTypeId, Box<dyn std::error::Error>> {
    let mut arch = template(w, caster.mover)?;
    let kind = (1..=u16::MAX)
        .map(UnitTypeId)
        .find(|id| w.catalog.get(*id).is_err())
        .ok_or("a free id")?;
    arch.unit_type_id = kind;
    arch.slug = format!("facing_scratch_{}", kind.0);
    arch.collision_radius = SimScalar::from_num(0.5);
    let loco = &mut arch.default_locomotion;
    loco.terrain_radius = SimScalar::from_num(0.5);
    loco.max_speed = SimScalar::from_num(0.15);
    loco.acceleration = SimScalar::from_num(0.01);
    loco.deceleration = SimScalar::from_num(caster.deceleration.unwrap_or(0.15));
    loco.turn_rate = SimAngle::from_raw(caster.rate);
    loco.stationary_turn_rate = SimAngle::from_raw(caster.rate);
    loco.turn_before_move = false;
    arch.weapon = None;
    arch.ground_weapon = None;
    arch.air_weapon = None;
    arch.max_energy = n(POOL);
    arch.energy_regen_per_tick = SimScalar::ZERO;
    arch.abilities = vec![caster.ability];
    arch.modes.clear();
    arch.capabilities.attack_dash = None;
    w.catalog.register(arch);
    Ok(kind)
}

/// Spawns a caster of `kind` at `position` facing `heading`, with a full pool.
fn spawn(
    w: &mut SimWorld,
    kind: UnitTypeId,
    position: SimVec2,
    heading: SimAngle,
) -> Result<EntityId, Box<dyn std::error::Error>> {
    let id = w.spawn_unit(kind, PlayerId(0), position)?;
    let entity = w.entities.get_mut(&id).ok_or("spawned")?;
    entity.energy = n(POOL);
    entity.heading = heading;
    Ok(id)
}

fn energy(w: &SimWorld, id: EntityId) -> SimScalar {
    w.entities[&id].energy
}

fn heading(w: &SimWorld, id: EntityId) -> SimAngle {
    w.entities[&id].heading
}

/// A halting ground caster of the Templar's rate with a point cast of `arc_deg`.
fn templar(w: &mut SimWorld, arc_deg: i32) -> Result<UnitTypeId, Box<dyn std::error::Error>> {
    register(
        w,
        Caster {
            mover: MoverType::Ground,
            rate: TEMPLAR_RATE,
            deceleration: None,
            ability: ability(AbilityTargetKind::TargetPosition, "facing_zone", arc_deg),
        },
    )
}

/// P-1 and P-7 (halting): a caster facing east, ordered to cast at a point due west in range,
/// turns 55.99° a tick, the predicted turn each tick, and casts on the 4th tick, facing the point.
#[test]
fn storm_turns_then_casts() -> TestResult {
    let mut w = world();
    let kind = templar(&mut w, 0)?;
    let caster = spawn(&mut w, kind, at(30.0, 30.0), SimAngle::ZERO)?;
    let point = at(26.0, 30.0);
    let west = bearing(at(30.0, 30.0), point);
    let mut commands = vec![cast_at(caster, point)];
    for tick in 1..=4 {
        let before = heading(&w, caster);
        step(&mut w, std::mem::take(&mut commands));
        let after = heading(&w, caster);
        assert_eq!(
            after,
            before.rotate_towards(west, TEMPLAR_RATE),
            "tick {tick}"
        );
        assert_eq!(
            w.entities[&caster].position,
            at(30.0, 30.0),
            "it never moves"
        );
        let paid = energy(&w, caster) == n(POOL - COST);
        assert_eq!(paid, tick == 4, "tick {tick}: cast only once it faces");
    }
    assert_eq!(heading(&w, caster), west);
    assert!(w.entities[&caster].order_queue.is_empty());
    Ok(())
}

/// P-2: the same caster already facing the point casts on the order's tick and never turns.
#[test]
fn facing_caster_casts_at_once() -> TestResult {
    let mut w = world();
    let kind = templar(&mut w, 0)?;
    let point = at(26.0, 30.0);
    let west = bearing(at(30.0, 30.0), point);
    let caster = spawn(&mut w, kind, at(30.0, 30.0), west)?;
    step(&mut w, vec![cast_at(caster, point)]);
    assert_eq!(energy(&w, caster), n(POOL - COST));
    assert_eq!(heading(&w, caster), west);
    Ok(())
}

/// P-3: an unrestricted arc (360°, every shipped arc in round A) casts on the order's tick with
/// the target behind and does not turn, as before the gate; so does a teleport aimed at a point
/// with `Arc 360` (Blink, `liberty` AbilData:3050–3063; Amendment 1).
#[test]
fn an_unrestricted_arc_never_turns() -> TestResult {
    let mut w = world();
    let kind = templar(&mut w, 360)?;
    let caster = spawn(&mut w, kind, at(30.0, 30.0), SimAngle::ZERO)?;
    step(&mut w, vec![cast_at(caster, at(26.0, 30.0))]);
    assert_eq!(energy(&w, caster), n(POOL - COST));
    assert_eq!(heading(&w, caster), SimAngle::ZERO);

    let kind = teleporter(&mut w, 360)?;
    let blinker = spawn(&mut w, kind, at(30.0, 45.0), SimAngle::ZERO)?;
    step(&mut w, vec![cast_at(blinker, at(25.0, 45.0))]);
    assert_eq!(
        w.entities[&blinker].position,
        at(25.0, 45.0),
        "blinked at once"
    );
    assert_eq!(heading(&w, blinker), SimAngle::ZERO);
    assert!(w.entities[&blinker].order_queue.is_empty());
    Ok(())
}

/// A halting ground caster of the Templar's rate with a teleport aimed at a point (5.0.14
/// `CEffectTeleport`, lands within 8) of `arc_deg`.
fn teleporter(w: &mut SimWorld, arc_deg: i32) -> Result<UnitTypeId, Box<dyn std::error::Error>> {
    let mut blink = ability(AbilityTargetKind::TargetPosition, "facing_zone", arc_deg);
    blink.energy_cost = SimScalar::ZERO;
    blink.cast_range = SimScalar::ZERO;
    blink.effect = AbilityEffectSpec::BlinkTeleport {
        max_range: n(8),
        cooldown_ticks: 0,
        placement_range: SimScalar::ZERO,
        after_effect: None,
    };
    register(
        w,
        Caster {
            mover: MoverType::Ground,
            rate: TEMPLAR_RATE,
            deceleration: None,
            ability: blink,
        },
    )
}

/// Amendment 1 (B-371): a teleport aimed at a point with `Arc 0` (Shadow Stride under Q0220
/// U-58) turns its caster first. Facing east with its point due west, it turns 55.99° a tick,
/// the predicted turn each tick, stays where it stands, and teleports on the 4th tick, facing
/// the point; the order is then gone.
#[test]
fn a_teleport_turns_to_its_point() -> TestResult {
    let mut w = world();
    let kind = teleporter(&mut w, 0)?;
    let start = at(30.0, 45.0);
    let point = at(25.0, 45.0);
    let west = bearing(start, point);
    let blinker = spawn(&mut w, kind, start, SimAngle::ZERO)?;
    let mut commands = vec![cast_at(blinker, point)];
    for tick in 1..=4 {
        let before = heading(&w, blinker);
        step(&mut w, std::mem::take(&mut commands));
        assert_eq!(
            heading(&w, blinker),
            before.rotate_towards(west, TEMPLAR_RATE),
            "tick {tick}"
        );
        let landed = w.entities[&blinker].position == point;
        assert_eq!(
            landed,
            tick == 4,
            "tick {tick}: teleports only once it faces"
        );
        if !landed {
            assert_eq!(w.entities[&blinker].position, start, "tick {tick}");
        }
    }
    assert_eq!(heading(&w, blinker), west);
    assert!(w.entities[&blinker].order_queue.is_empty());
    Ok(())
}

/// Amendment 1: a teleport given without Shift to a walking caster that does not face its
/// point leaves the walk behind it, as a teleport cast at once does: the caster turns, teleports,
/// and then walks on to the goal of its move.
#[test]
fn a_teleport_keeps_the_orders_behind_it() -> TestResult {
    let mut w = world();
    let kind = teleporter(&mut w, 0)?;
    let blinker = spawn(&mut w, kind, at(30.0, 45.0), SimAngle::ZERO)?;
    let goal = at(60.0, 45.0);
    step(
        &mut w,
        vec![command(blinker, UnitOrder::Move { target: goal })],
    );
    let from = w.entities[&blinker].position;
    let point = SimVec2::new(from.x - n(5), from.y);
    let mut commands = vec![cast_at(blinker, point)];
    let mut ticks = 0;
    while w.entities[&blinker].position.x > point.x {
        ticks += 1;
        assert!(ticks <= 6, "teleports within 6 ticks");
        step(&mut w, std::mem::take(&mut commands));
        let front = w.entities[&blinker].order_queue.back().cloned();
        assert_eq!(
            front,
            Some(UnitOrder::Move { target: goal }),
            "tick {ticks}"
        );
    }
    assert!(ticks > 1, "it turned first");
    assert_eq!(
        w.entities[&blinker].order_queue.front(),
        Some(&UnitOrder::Move { target: goal }),
        "the walk resumes"
    );
    Ok(())
}

/// Amendment 1 and §2.2 rule 6: a teleporter on Hold Position turns in place towards its point
/// and teleports once it faces.
#[test]
fn a_holding_teleporter_turns_in_place() -> TestResult {
    let mut w = world();
    let kind = teleporter(&mut w, 0)?;
    let start = at(30.0, 45.0);
    let point = at(30.0, 40.0);
    let blinker = spawn(&mut w, kind, start, SimAngle::ZERO)?;
    w.entities
        .get_mut(&blinker)
        .ok_or("blinker")?
        .issue_order(UnitOrder::HoldPosition, false)?;
    step(&mut w, Vec::new());
    let toward = bearing(start, point);
    let mut commands = vec![cast_at(blinker, point)];
    let mut ticks = 0;
    while w.entities[&blinker].position != point {
        ticks += 1;
        assert!(ticks <= 4, "teleports within 4 ticks");
        let before = heading(&w, blinker);
        step(&mut w, std::mem::take(&mut commands));
        assert_eq!(
            heading(&w, blinker),
            before.rotate_towards(toward, TEMPLAR_RATE),
            "tick {ticks}"
        );
        if w.entities[&blinker].position != point {
            assert_eq!(w.entities[&blinker].position, start, "never moves");
        }
    }
    assert_eq!(ticks, 2, "90° at 55.99° a tick");
    Ok(())
}

/// P-4 and P-7 (a zoned switch): the Liberator analogue's Defender Mode with `Arc 0` (the 5.0.14
/// value WP3 authors) turns at 84° a tick towards its point behind it and starts its entering
/// channel on the tick it faces the point exactly (3 ticks for 180°).
#[test]
fn defender_mode_faces_its_point() -> TestResult {
    let mut w = world();
    let kind = w
        .catalog
        .id_by_slug("sky_bastion")
        .ok_or("the Liberator analogue")?;
    let arch = w.catalog.get_mut(kind)?;
    let index = arch
        .abilities
        .iter()
        .position(|a| matches!(a.effect, AbilityEffectSpec::SwitchMode { .. }))
        .ok_or("Defender Mode")?;
    arch.abilities[index].facing_arc_deg = SimScalar::ZERO;
    let rate = arch.default_locomotion.stationary_turn_rate.raw();
    let index = u8::try_from(index)?;
    let start = at(30.0, 30.0);
    let defender = spawn(&mut w, kind, start, SimAngle::ZERO)?;
    let point = at(27.0, 30.0);
    let west = bearing(start, point);
    let mut commands = vec![command(
        defender,
        UnitOrder::SwitchMode {
            ability_index: index,
            direction: ModeDirection::Enter,
            target: Some(point),
        },
    )];
    for tick in 1..=3 {
        let before = heading(&w, defender);
        step(&mut w, std::mem::take(&mut commands));
        assert_eq!(
            heading(&w, defender),
            before.rotate_towards(west, rate),
            "tick {tick}"
        );
        let channelling = w.entities[&defender].mode_zone.is_some();
        assert_eq!(
            channelling,
            tick == 3,
            "tick {tick}: the channel starts once it faces"
        );
    }
    assert_eq!(heading(&w, defender), west);
    assert_eq!(w.entities[&defender].mode_zone, Some(point));
    Ok(())
}

/// P-5 and P-7 (anchored): a caster holding position casts on a unit behind it: it turns in
/// place, never moves, and casts once it faces.
#[test]
fn holding_caster_turns_in_place() -> TestResult {
    let mut w = world();
    let kind = register(
        &mut w,
        Caster {
            mover: MoverType::Ground,
            rate: TEMPLAR_RATE,
            deceleration: None,
            ability: ability(AbilityTargetKind::TargetEntity, "facing_beam", 0),
        },
    )?;
    let start = at(30.0, 30.0);
    let caster = spawn(&mut w, kind, start, SimAngle::ZERO)?;
    let target = support::unit(&mut w, 0, 26, 33);
    w.entities
        .get_mut(&target)
        .ok_or("target")?
        .issue_order(UnitOrder::HoldPosition, false)?;
    let order = UnitOrder::CastAbility {
        ability_index: 0,
        target_pos: None,
        target_entity: Some(target),
    };
    let entity = w.entities.get_mut(&caster).ok_or("caster")?;
    entity.issue_order(order, false)?;
    entity.is_holding_position = true;
    let toward = bearing(start, w.entities[&target].position);
    let mut ticks = 0;
    while energy(&w, caster) == n(POOL) {
        ticks += 1;
        assert!(ticks <= 4, "casts within 4 ticks");
        let before = heading(&w, caster);
        step(&mut w, Vec::new());
        assert_eq!(w.entities[&caster].position, start, "it never moves");
        if energy(&w, caster) == n(POOL) {
            assert_eq!(
                heading(&w, caster),
                before.rotate_towards(toward, TEMPLAR_RATE)
            );
        }
    }
    assert_eq!(heading(&w, caster), toward);
    assert_eq!(energy(&w, caster), n(POOL - COST), "cast once");
    Ok(())
}

/// P-6 and P-7 (gliding): an air caster that casts while it glides (`AllowMovement`), running
/// east at top speed, is ordered to cast at a point to its side within reach: it turns towards
/// the point while it glides, re-aiming each tick as the bearing changes, and casts within 4
/// ticks on the tick it faces the point exactly.
#[test]
fn gliding_caster_turns_to_cast() -> TestResult {
    let mut w = world();
    let mut spec = ability(AbilityTargetKind::TargetPosition, "facing_zone", 0);
    spec.casts_while_moving = true;
    let kind = register(
        &mut w,
        Caster {
            mover: MoverType::Air,
            rate: TEMPLAR_RATE,
            deceleration: Some(0.01),
            ability: spec,
        },
    )?;
    let caster = spawn(&mut w, kind, at(8.0, 30.0), SimAngle::ZERO)?;
    step(
        &mut w,
        vec![command(
            caster,
            UnitOrder::Move {
                target: at(60.0, 30.0),
            },
        )],
    );
    for _ in 0..30 {
        step(&mut w, Vec::new());
    }
    assert!(w.entities[&caster].own_velocity.length() > SimScalar::from_num(0.1));
    let from = w.entities[&caster].position;
    let point = SimVec2::new(from.x - SimScalar::from_num(1.0), from.y - n(3));
    let mut commands = vec![cast_at(caster, point)];
    let mut ticks = 0;
    loop {
        ticks += 1;
        assert!(ticks <= 4, "casts within 4 ticks");
        let entity = &w.entities[&caster];
        let (before, aim) = (entity.heading, bearing(entity.position, point));
        step(&mut w, std::mem::take(&mut commands));
        let after = heading(&w, caster);
        assert_eq!(
            after,
            before.rotate_towards(aim, TEMPLAR_RATE),
            "tick {ticks}"
        );
        if energy(&w, caster) < n(POOL) {
            assert_eq!(after, aim, "cast on the tick it faces the point");
            break;
        }
        assert!(
            w.entities[&caster].own_velocity != SimVec2::ZERO,
            "it glides on while it turns"
        );
    }
    assert!(ticks > 1, "the point lay outside the arc");
    Ok(())
}

/// P-8: a target that walks out of range while its slow-turning caster turns makes the caster
/// approach again; the energy is paid once, on the tick the cast starts.
#[test]
fn target_leaves_range_while_turning() -> TestResult {
    let mut w = world();
    let kind = register(
        &mut w,
        Caster {
            mover: MoverType::Ground,
            rate: SimAngle::from_degrees(5).raw(),
            deceleration: None,
            ability: ability(AbilityTargetKind::TargetEntity, "facing_beam", 0),
        },
    )?;
    let start = at(30.0, 30.0);
    let caster = spawn(&mut w, kind, start, SimAngle::ZERO)?;
    let target = support::unit(&mut w, 0, 25, 30);
    step(
        &mut w,
        vec![
            cast_on(caster, target),
            command(
                target,
                UnitOrder::Move {
                    target: at(5.0, 30.0),
                },
            ),
        ],
    );
    let mut moved = false;
    let mut cast_tick = None;
    for tick in 0..400 {
        moved |= w.entities[&caster].position != start;
        if energy(&w, caster) < n(POOL) {
            cast_tick = Some(tick);
            break;
        }
        step(&mut w, Vec::new());
    }
    assert!(cast_tick.is_some(), "the cast starts in the end");
    assert!(moved, "the caster approached its target again");
    assert_eq!(energy(&w, caster), n(POOL - COST), "paid once");
    Ok(())
}

/// P-11: the shipped catalog has no targeted autocast; the one cast the simulation gives a unit
/// by itself on a target, the re-cast of a re-executable channel (plan
/// `2026-12-13-sc2-ability-mode-and-slop-gaps` D-5), faces its target as an ordered cast does:
/// with the caster turned away when the channel ends, the re-cast starts only once it faces.
#[test]
fn the_automatic_re_cast_faces_its_target() -> TestResult {
    let mut w = world();
    let mut spec = ability(AbilityTargetKind::TargetEntity, "facing_beam", 0);
    spec.channel = Some(ChannelSpec {
        range_slop: n(1),
        cancelable: true,
        uninterruptible: false,
        requires_target_visible: false,
        re_executable: true,
    });
    let kind = register(
        &mut w,
        Caster {
            mover: MoverType::Ground,
            rate: TEMPLAR_RATE,
            deceleration: None,
            ability: spec,
        },
    )?;
    let start = at(30.0, 30.0);
    let target = support::unit(&mut w, 0, 33, 30);
    w.entities
        .get_mut(&target)
        .ok_or("target")?
        .issue_order(UnitOrder::HoldPosition, false)?;
    let caster = spawn(&mut w, kind, start, SimAngle::ZERO)?;
    step(&mut w, vec![cast_on(caster, target)]);
    assert!(
        w.entities[&caster].channel.is_some(),
        "facing: cast at once"
    );
    // Turn the caster away while it channels; nothing turns a channelling unit without a weapon.
    let away = SimAngle::DEG_180;
    w.entities.get_mut(&caster).ok_or("caster")?.heading = away;
    let mut ended_at = None;
    for tick in 0..200 {
        step(&mut w, Vec::new());
        if w.entities[&caster].channel.is_none() {
            ended_at = Some(tick);
            break;
        }
    }
    assert!(ended_at.is_some(), "the channel finishes");
    assert_eq!(
        energy(&w, caster),
        n(POOL - COST),
        "no re-cast while it faces away"
    );
    let toward = bearing(start, w.entities[&target].position);
    let mut ticks = 0;
    while w.entities[&caster].channel.is_none() {
        ticks += 1;
        assert!(ticks <= 4, "re-cast within 4 ticks");
        step(&mut w, Vec::new());
    }
    assert!(ticks >= 2, "it turned first");
    assert_eq!(heading(&w, caster), toward);
    assert_eq!(
        energy(&w, caster),
        n(POOL - 2 * COST),
        "paid again on the re-cast"
    );
    Ok(())
}
