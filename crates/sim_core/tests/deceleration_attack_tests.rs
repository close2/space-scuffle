//! Behavioural tests for stopping to attack (plan `2026-12-03-slowing-and-no-deceleration`,
//! B-178, B-181).
//!
//! # Responsibility
//! Pins the rule of plan §2.2: a unit that decides to attack stops once it stands within its
//! weapon's band of the target, not before it. A unit with a finite deceleration chases at its
//! accelerated step up to the band (P-1), then glides to rest at its deceleration, its centre kept
//! within the band (P-2); a weapon with `StarCraft` II's `NoDeceleration` halts it at once (P-3);
//! a unit whose deceleration is instant attacks exactly as before (P-4). A `Slowing` weapon starts
//! while its unit glides and the glide goes on through the wind-up; a `Stopped` one waits for
//! rest; a `Moving` one is unchanged (P-5 to P-7). A friend's nudge is not own motion (P-8), and
//! the owner's contact rules hold while units glide (P-9). Every world is replayed under the
//! movement order rotations 0, 1 and 7 and must give one checksum (P-13).
//!
//! # How it fits
//! The tests drive the public world API (`SimWorld::step`) on a flat map of the shipped catalog,
//! under its shipped movement pipeline (`Horizon`), and read each unit's own motion
//! (`Entity::own_velocity`), position and weapon phase between ticks.
//!
//! # Invariants
//! Every unit is a scratch archetype cloned from the first shipped armed mobile unit with the
//! values each test needs, never a shipped identity (charter C5). Speeds are world units per tick,
//! decelerations world units per tick per tick, and ticks are the 0-based index of the step after
//! which a state holds.

use sim_core::catalog::UnitArchetype;
use sim_core::{SimWorld, WeaponPhase};
use sim_map::{CliffLevel, GameMap, MapCell};
use sim_types::{
    AllowedMovement, EntityId, PlayerId, SimScalar, SimVec2, Tick, TickBundle, UnitOrder,
    UnitTypeId,
};

type TestResult = Result<(), Box<dyn std::error::Error>>;

/// Tolerance for comparing fixed-point speeds with their exact values, world units per tick.
const EPSILON: f64 = 1e-6;

/// The chaser's top speed, world units per tick, reached within one tick.
const TOP: f32 = 0.1;

/// A finite deceleration, world units per tick per tick: a glide of 9 ticks from top speed.
const DECELERATION: f32 = 0.01;

/// The weapon's reach, world units; with both radii of 0.5 the band's outer edge is a centre
/// separation of 3.
const REACH: f32 = 2.0;

/// The outer edge of the band, centre to centre, world units.
const BAND: f64 = 3.0;

/// How a scratch chaser stops and fires.
#[derive(Debug, Clone, Copy)]
struct Chaser {
    /// Speed lost per tick when it stops, world units per tick per tick; `TOP` is instant.
    deceleration: f32,
    /// Its weapon's `AllowedMovement`.
    movement: AllowedMovement,
    /// Its weapon's `NoDeceleration`.
    no_deceleration: bool,
    /// Its weapon's wind-up, ticks.
    damage_point: u16,
}

impl Chaser {
    /// A gliding chaser whose weapon fires on the move, so no wind-up holds it.
    const MOVING: Self = Self {
        deceleration: DECELERATION,
        movement: AllowedMovement::Moving,
        no_deceleration: false,
        damage_point: 4,
    };
}

/// The scratch world: the chaser at (8, 24), a passive holding target at (20, 24), the chaser
/// ordered to attack it, and extra scratch bodies placed by `extra`.
struct Arena {
    world: SimWorld,
    chaser: EntityId,
    target: EntityId,
    tick: u32,
}

/// The first shipped armed mobile archetype, the template of every scratch unit.
fn template(world: &SimWorld) -> Result<UnitArchetype, Box<dyn std::error::Error>> {
    Ok(world
        .catalog
        .archetypes()
        .find(|arch| arch.weapon.is_some() && arch.default_locomotion.max_speed > SimScalar::ZERO)
        .ok_or("a shipped armed unit")?
        .clone())
}

/// `count` unit type ids the catalog does not use.
fn free_ids(world: &SimWorld, count: usize) -> Vec<UnitTypeId> {
    (1..=u16::MAX)
        .map(UnitTypeId)
        .filter(|id| world.catalog.get(*id).is_err())
        .take(count)
        .collect()
}

/// A scratch body of radius 0.5 cloned from `base`, with no weapon, a deep life pool and the
/// chaser's top speed, reached and lost within one tick.
fn body(base: &UnitArchetype, id: UnitTypeId, slug: &str) -> UnitArchetype {
    let mut arch = base.clone();
    arch.unit_type_id = id;
    arch.slug = slug.to_string();
    arch.collision_radius = SimScalar::from_num(0.5);
    arch.default_locomotion.terrain_radius = SimScalar::from_num(0.5);
    arch.weapon = None;
    arch.ground_weapon = None;
    arch.air_weapon = None;
    arch.max_hp = SimScalar::from_num(100_000);
    arch.default_locomotion.max_speed = SimScalar::from_num(TOP);
    arch.default_locomotion.acceleration = SimScalar::from_num(TOP);
    arch.default_locomotion.deceleration = SimScalar::from_num(TOP);
    arch.default_locomotion.turn_before_move = false;
    arch.capabilities.attack_dash = None;
    arch
}

fn at(x: f32, y: f32) -> SimVec2 {
    SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(y))
}

impl Arena {
    /// The arena with the chaser described by `chaser`.
    fn new(chaser: Chaser) -> Result<Self, Box<dyn std::error::Error>> {
        let map = GameMap::new(64, 48, MapCell::default_ground(CliffLevel(0)))?;
        let mut world = sim_fixtures::world(map, 11);
        let base = template(&world)?;
        let ids = free_ids(&world, 3);
        let mut arch = base.clone();
        arch.unit_type_id = ids[0];
        arch.slug = "stopping_chaser".to_string();
        arch.collision_radius = SimScalar::from_num(0.5);
        arch.default_locomotion.terrain_radius = SimScalar::from_num(0.5);
        arch.default_locomotion.max_speed = SimScalar::from_num(TOP);
        arch.default_locomotion.acceleration = SimScalar::from_num(TOP);
        arch.default_locomotion.deceleration = SimScalar::from_num(chaser.deceleration);
        arch.default_locomotion.turn_before_move = false;
        arch.capabilities.attack_dash = None;
        for weapon in [
            &mut arch.weapon,
            &mut arch.ground_weapon,
            &mut arch.air_weapon,
        ]
        .into_iter()
        .flatten()
        {
            weapon.max_range = SimScalar::from_num(REACH);
            weapon.min_range = SimScalar::ZERO;
            // A ranged weapon: a melee attacker walks on to its place round the target.
            weapon.melee = false;
            weapon.allowed_movement = chaser.movement;
            weapon.stops_without_deceleration = chaser.no_deceleration;
            weapon.damage_point_ticks = chaser.damage_point;
            weapon.random_delay_min = SimScalar::ZERO;
            weapon.random_delay_max = SimScalar::ZERO;
            weapon.firing_arc = sim_types::SimAngle::PI;
            weapon.acquire_arc = sim_types::SimAngle::PI;
        }
        world.catalog.register(arch);
        world
            .catalog
            .register(body(&base, ids[1], "stopping_target"));
        world
            .catalog
            .register(body(&base, ids[2], "stopping_bystander"));
        let chaser = world.spawn_unit(ids[0], PlayerId(0), at(8.0, 24.0))?;
        let target = world.spawn_unit(ids[1], PlayerId(1), at(20.0, 24.0))?;
        world
            .entities
            .get_mut(&target)
            .ok_or("target")?
            .issue_order(UnitOrder::HoldPosition, false)?;
        world
            .entities
            .get_mut(&chaser)
            .ok_or("chaser")?
            .issue_order(UnitOrder::attack(target), false)?;
        Ok(Self {
            world,
            chaser,
            target,
            tick: 0,
        })
    }

    /// Spawns a weaponless scratch bystander for `player` at `position`, holding when `hold`.
    fn bystander(
        &mut self,
        player: u8,
        position: SimVec2,
        hold: bool,
    ) -> Result<EntityId, Box<dyn std::error::Error>> {
        let kind = self
            .world
            .catalog
            .id_by_slug("stopping_bystander")
            .ok_or("bystander")?;
        let id = self.world.spawn_unit(kind, PlayerId(player), position)?;
        if hold {
            self.world
                .entities
                .get_mut(&id)
                .ok_or("bystander")?
                .issue_order(UnitOrder::HoldPosition, false)?;
        }
        Ok(id)
    }

    fn step(&mut self) {
        self.world.step(&TickBundle {
            tick: Tick(self.tick),
            commands: Vec::new(),
            state_checksum: None,
        });
        self.tick += 1;
    }

    fn position(&self, id: EntityId) -> Result<SimVec2, Box<dyn std::error::Error>> {
        Ok(self.world.entities.get(&id).ok_or("unit")?.position)
    }

    /// The chaser's own speed on the last tick, world units per tick.
    fn own_speed(&self) -> Result<f64, Box<dyn std::error::Error>> {
        let own = self
            .world
            .entities
            .get(&self.chaser)
            .ok_or("chaser")?
            .own_velocity;
        Ok(f64::from(own.length().to_f32()))
    }

    /// The chaser's centre separation from the target, world units.
    fn separation(&self) -> Result<f64, Box<dyn std::error::Error>> {
        let d = self
            .position(self.chaser)?
            .distance(self.position(self.target)?);
        Ok(f64::from(d.to_f32()))
    }

    /// Whether the chaser's own speed on the last tick is at most its deceleration, compared in
    /// fixed point: its next glide step is zero (plan D-6's "at rest").
    fn at_rest(&self) -> Result<bool, Box<dyn std::error::Error>> {
        let chaser = self.world.entities.get(&self.chaser).ok_or("chaser")?;
        let arch = self.world.catalog.get(chaser.unit_type_id)?;
        Ok(chaser.own_velocity.length() <= arch.default_locomotion.deceleration)
    }

    /// Whether the chaser's weapon is in a swing (wind-up or backswing).
    fn swinging(&self) -> Result<bool, Box<dyn std::error::Error>> {
        Ok(matches!(
            self.world
                .entities
                .get(&self.chaser)
                .ok_or("chaser")?
                .weapon_phase,
            WeaponPhase::Windup { .. } | WeaponPhase::Backswing { .. }
        ))
    }
}

/// One tick of the chaser's record.
#[derive(Debug, Clone, Copy)]
struct Sample {
    own_speed: f64,
    separation: f64,
    swinging: bool,
    at_rest: bool,
}

/// Plays `arena` for `ticks` ticks and records the chaser after each.
fn record(arena: &mut Arena, ticks: u32) -> Result<Vec<Sample>, Box<dyn std::error::Error>> {
    let mut samples = Vec::new();
    for _ in 0..ticks {
        arena.step();
        samples.push(Sample {
            own_speed: arena.own_speed()?,
            separation: arena.separation()?,
            swinging: arena.swinging()?,
            at_rest: arena.at_rest()?,
        });
    }
    Ok(samples)
}

/// The first tick whose sample ends inside the band.
fn entry_tick(samples: &[Sample]) -> Result<usize, Box<dyn std::error::Error>> {
    Ok(samples
        .iter()
        .position(|s| s.separation <= BAND + EPSILON)
        .ok_or("the chaser never entered its band")?)
}

/// P-13: the final checksum of `build`'s world after `ticks` ticks is the same for the movement
/// order rotations 0, 1 and 7.
fn assert_rotation_free(
    build: impl Fn() -> Result<Arena, Box<dyn std::error::Error>>,
    ticks: u32,
) -> TestResult {
    let mut checksums = Vec::new();
    for offset in [0, 1, 7] {
        let mut arena = build()?;
        arena.world.set_movement_order_rotation(offset);
        for _ in 0..ticks {
            arena.step();
        }
        checksums.push((offset, arena.world.compute_checksum()));
    }
    assert!(
        checksums.windows(2).all(|w| w[0].1 == w[1].1),
        "movement order rotations disagree: {checksums:?}"
    );
    Ok(())
}

#[test]
fn a_chase_runs_at_speed_to_the_band() -> TestResult {
    // P-1: no tick of the chase is braked below its accelerated step, here top speed.
    let mut arena = Arena::new(Chaser::MOVING)?;
    let samples = record(&mut arena, 150)?;
    let entry = entry_tick(&samples)?;
    for (tick, sample) in samples[..entry].iter().enumerate() {
        assert!(
            (sample.own_speed - f64::from(TOP)).abs() < EPSILON,
            "tick {tick} of the chase ran at {} (entry {entry}): {samples:?}",
            sample.own_speed
        );
    }
    assert_rotation_free(|| Arena::new(Chaser::MOVING), 150)
}

#[test]
fn in_the_band_a_unit_glides_to_rest_inside_its_band() -> TestResult {
    // P-2: from the first tick that starts in the band, its own speed falls by exactly its
    // deceleration per tick until zero, and its centre never leaves the band.
    let mut arena = Arena::new(Chaser::MOVING)?;
    let samples = record(&mut arena, 150)?;
    let entry = entry_tick(&samples)?;
    let mut previous = samples[entry].own_speed;
    for (offset, sample) in samples[entry + 1..].iter().enumerate() {
        let want = (previous - f64::from(DECELERATION)).max(0.0);
        assert!(
            (sample.own_speed - want).abs() < EPSILON,
            "tick {} after entry: own speed {}, expected {want}: {samples:?}",
            offset + 1,
            sample.own_speed
        );
        assert!(
            sample.separation <= BAND + EPSILON,
            "tick {} after entry left the band: {}",
            offset + 1,
            sample.separation
        );
        previous = sample.own_speed;
    }
    assert!(
        samples[entry + 1].own_speed > 0.0,
        "it glides, not halts: {samples:?}"
    );
    assert!(previous == 0.0, "it comes to rest: {samples:?}");
    Ok(())
}

#[test]
fn a_glide_is_cut_at_the_outer_edge_of_the_band() -> TestResult {
    // D-2: the glide keeps the centre within the band. A chaser that entered its band flying
    // away from its target (pushed there by its own motion along a tangent) stops on the edge.
    // Constructed directly: the chaser stands on the band's edge with its own motion pointing
    // out of it.
    let mut arena = Arena::new(Chaser::MOVING)?;
    let edge = at(20.0 - 2.95, 24.0);
    let chaser = arena
        .world
        .entities
        .get_mut(&arena.chaser)
        .ok_or("chaser")?;
    chaser.position = edge;
    chaser.pos_at_tick_start = edge;
    chaser.own_velocity = at(-0.08, 0.0);
    chaser.velocity = at(-0.08, 0.0);
    arena.step();
    let separation = arena.separation()?;
    assert!(
        separation <= BAND + EPSILON,
        "the glide left the band: {separation}"
    );
    assert!(
        separation > 2.95 + EPSILON,
        "it glided up to the edge: {separation}"
    );
    Ok(())
}

#[test]
fn no_deceleration_halts_on_the_first_tick_in_the_band() -> TestResult {
    // P-3: with `NoDeceleration`, its own speed is zero from the first tick it starts in its band.
    let chaser = Chaser {
        no_deceleration: true,
        ..Chaser::MOVING
    };
    let mut arena = Arena::new(chaser)?;
    let samples = record(&mut arena, 150)?;
    let entry = entry_tick(&samples)?;
    assert!(
        samples[entry + 1..].iter().all(|s| s.own_speed == 0.0),
        "halted from entry {entry}: {samples:?}"
    );
    assert_rotation_free(|| Arena::new(chaser), 150)
}

/// The tick the instant-deceleration chaser enters its band, and starts its first swing, on the
/// base (`main` `b773eaaf`, before this plan): it walks 12 − 3 = 9 world units at 0.1 a tick.
const INSTANT_ENTRY_TICK: usize = 89;

#[test]
fn instant_deceleration_attacks_as_before() -> TestResult {
    // P-4: a unit whose deceleration is instant chases, enters its band and starts its first
    // swing on the base's ticks, whatever its weapon's movement rule and flags.
    for (movement, no_deceleration) in [
        (AllowedMovement::Stopped, false),
        (AllowedMovement::Slowing, false),
        (AllowedMovement::Moving, false),
        (AllowedMovement::Slowing, true),
    ] {
        let chaser = Chaser {
            deceleration: TOP,
            movement,
            no_deceleration,
            damage_point: 4,
        };
        let mut arena = Arena::new(chaser)?;
        let samples = record(&mut arena, 150)?;
        let entry = entry_tick(&samples)?;
        let swing = samples.iter().position(|s| s.swinging).ok_or("it swings")?;
        assert_eq!(
            (entry, swing),
            (INSTANT_ENTRY_TICK, INSTANT_ENTRY_TICK),
            "{movement:?} NoDeceleration {no_deceleration}: {samples:?}"
        );
        assert!(
            samples[entry + 1..].iter().all(|s| s.own_speed == 0.0),
            "{movement:?}: halted in the band: {samples:?}"
        );
        assert_rotation_free(|| Arena::new(chaser), 150)?;
    }
    Ok(())
}

#[test]
fn a_nudge_is_not_own_motion() -> TestResult {
    // P-8 (movement half): a friend walking through a gliding attacker may nudge it, but the
    // nudge is no part of its own motion, and the attacker never leaves its band.
    let build = || -> Result<Arena, Box<dyn std::error::Error>> {
        let mut arena = Arena::new(Chaser::MOVING)?;
        let friend = arena.bystander(0, at(17.4, 14.8), false)?;
        arena
            .world
            .entities
            .get_mut(&friend)
            .ok_or("friend")?
            .issue_order(
                UnitOrder::Move {
                    target: at(17.4, 34.0),
                },
                false,
            )?;
        Ok(arena)
    };
    let mut arena = build()?;
    let mut entered = false;
    for _ in 0..200 {
        let before = arena.position(arena.chaser)?;
        arena.step();
        let chaser = arena.world.entities.get(&arena.chaser).ok_or("chaser")?;
        let achieved = chaser.position - before;
        let own = chaser.own_velocity;
        let separation = arena.separation()?;
        entered |= separation <= BAND + EPSILON;
        if entered {
            assert!(
                separation <= BAND + EPSILON,
                "tick {}: an engaged attacker left its band: {separation}",
                arena.tick
            );
            // Own motion is the step the movement phase took; whatever contact added is not in it.
            let pushed = achieved - own;
            assert!(
                f64::from(own.length().to_f32()) <= f64::from(TOP) + EPSILON,
                "tick {}: own {own:?}, pushed {pushed:?}",
                arena.tick
            );
        }
    }
    assert!(entered, "the attacker reached its band");
    assert_rotation_free(build, 200)
}

#[test]
fn glides_respect_the_contact_rules() -> TestResult {
    // P-9: a Hold Position friend in the glide's way is never moved by the gliding attacker, and
    // the enemy it glides towards is never pushed by it.
    let build = || -> Result<Arena, Box<dyn std::error::Error>> {
        let mut arena = Arena::new(Chaser::MOVING)?;
        arena.bystander(0, at(18.1, 24.6), true)?;
        Ok(arena)
    };
    let mut arena = build()?;
    let holder = arena
        .world
        .entities
        .values()
        .find(|e| e.owner == PlayerId(0) && e.id != arena.chaser)
        .map(|e| e.id)
        .ok_or("holder")?;
    let (holder_at, target_at) = (arena.position(holder)?, arena.position(arena.target)?);
    for _ in 0..200 {
        arena.step();
        assert_eq!(
            arena.position(holder)?,
            holder_at,
            "tick {}: the holder moved",
            arena.tick
        );
        assert_eq!(
            arena.position(arena.target)?,
            target_at,
            "tick {}: the enemy was pushed",
            arena.tick
        );
    }
    assert_rotation_free(build, 200)
}

/// The first tick on which the chaser is in a swing.
fn swing_tick(samples: &[Sample]) -> Result<usize, Box<dyn std::error::Error>> {
    Ok(samples
        .iter()
        .position(|s| s.swinging)
        .ok_or("the chaser never swung")?)
}

#[test]
fn a_slowing_weapon_starts_while_its_unit_glides() -> TestResult {
    // P-5: a `Slowing` weapon starts on the tick its unit enters the band, and the glide goes on
    // through the wind-up at the deceleration; with `NoDeceleration` the unit halts instead.
    let slowing = Chaser {
        movement: AllowedMovement::Slowing,
        damage_point: 6,
        ..Chaser::MOVING
    };
    let mut arena = Arena::new(slowing)?;
    let samples = record(&mut arena, 150)?;
    let entry = entry_tick(&samples)?;
    let swing = swing_tick(&samples)?;
    assert_eq!(swing, entry, "it starts on entry: {samples:?}");
    for (offset, pair) in samples[entry..entry + 4].windows(2).enumerate() {
        let want = (pair[0].own_speed - f64::from(DECELERATION)).max(0.0);
        assert!(
            pair[1].swinging && (pair[1].own_speed - want).abs() < EPSILON,
            "wind-up tick {}: own speed {}, expected {want}: {samples:?}",
            offset + 1,
            pair[1].own_speed
        );
    }
    assert!(samples[entry + 1].own_speed > 0.0, "it glides: {samples:?}");
    assert_rotation_free(|| Arena::new(slowing), 150)?;

    let halting = Chaser {
        no_deceleration: true,
        ..slowing
    };
    let mut arena = Arena::new(halting)?;
    let samples = record(&mut arena, 150)?;
    let entry = entry_tick(&samples)?;
    assert_eq!(swing_tick(&samples)?, entry, "{samples:?}");
    assert!(
        samples[entry + 1..].iter().all(|s| s.own_speed == 0.0),
        "NoDeceleration halts it: {samples:?}"
    );
    assert_rotation_free(|| Arena::new(halting), 150)
}

#[test]
fn a_stopped_weapon_waits_for_rest() -> TestResult {
    // P-6: a `Stopped` weapon on a unit with a finite deceleration starts no swing on a tick
    // whose unit is not at rest (own speed above its deceleration: its next glide step is not
    // zero), and starts on the first tick it is.
    let stopped = Chaser {
        movement: AllowedMovement::Stopped,
        ..Chaser::MOVING
    };
    let mut arena = Arena::new(stopped)?;
    let samples = record(&mut arena, 150)?;
    let entry = entry_tick(&samples)?;
    let rest = samples[entry..]
        .iter()
        .position(|s| s.at_rest)
        .ok_or("it comes to rest")?
        + entry;
    assert!(rest > entry, "it glides first: {samples:?}");
    assert_eq!(swing_tick(&samples)?, rest, "{samples:?}");
    // The wind-up holds it.
    assert!(
        samples[rest + 1..rest + 4]
            .iter()
            .all(|s| s.own_speed == 0.0),
        "{samples:?}"
    );
    assert_rotation_free(|| Arena::new(stopped), 150)
}

#[test]
fn a_moving_weapon_is_unchanged() -> TestResult {
    // P-7: a `Moving` weapon starts on its entry tick and its wind-up holds nothing: its unit
    // glides by the band's law from entry on, swing or not.
    let mut arena = Arena::new(Chaser::MOVING)?;
    let samples = record(&mut arena, 150)?;
    let entry = entry_tick(&samples)?;
    assert_eq!(swing_tick(&samples)?, entry, "{samples:?}");
    let mut previous = samples[entry].own_speed;
    for sample in &samples[entry + 1..] {
        let want = (previous - f64::from(DECELERATION)).max(0.0);
        assert!((sample.own_speed - want).abs() < EPSILON, "{samples:?}");
        previous = sample.own_speed;
    }
    Ok(())
}

#[test]
fn a_nudge_never_delays_a_stopped_swing() -> TestResult {
    // P-8 (the gate's half): the gate reads own motion, so a friend's nudge of a gliding
    // attacker with a `Stopped` weapon does not delay its swing past its own rest.
    let stopped = Chaser {
        movement: AllowedMovement::Stopped,
        ..Chaser::MOVING
    };
    let build = || -> Result<Arena, Box<dyn std::error::Error>> {
        let mut arena = Arena::new(stopped)?;
        let friend = arena.bystander(0, at(17.9, 14.8), false)?;
        arena
            .world
            .entities
            .get_mut(&friend)
            .ok_or("friend")?
            .issue_order(
                UnitOrder::Move {
                    target: at(17.9, 34.0),
                },
                false,
            )?;
        Ok(arena)
    };
    let mut arena = build()?;
    let samples = record(&mut arena, 300)?;
    let entry = entry_tick(&samples)?;
    let rest = samples[entry..]
        .iter()
        .position(|s| s.at_rest)
        .ok_or_else(|| format!("it comes to rest: {samples:?}"))?
        + entry;
    assert_eq!(swing_tick(&samples)?, rest, "{samples:?}");
    assert_rotation_free(build, 300)
}
