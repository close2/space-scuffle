//! A weapon missile flies its weapon's movers: a range band chosen at the release, whose speed
//! phases it integrates exactly per tick (plan `2026-11-27-weapon-delivery` D-2).
//!
//! # Responsibility
//! Pins the mechanism of WP1 through `SimWorld`: a missile without movers flies as before, byte
//! for byte (W-1); one phase integrates constant acceleration exactly up to its cap (W-2); a
//! phase ends once the path flown reaches its end, the next one restarting at its own speed or
//! carrying the speed in (W-3); the band is the first whose bound admits the edge distance at the
//! release, and it is kept when the target closes in (W-4); a mover missile fuels out as a
//! constant one does (W-7) and, when its target is lost, flies its profile on to the last point
//! (W-8); its renderer event lasts the flight the same integration gives over the drawn path
//! (W-9). Plan `2026-11-28-missile-movers-b52` D-2 adds target-relative ends: a phase ends once
//! the path left to the impact is within its end, checked after each step against the target
//! where it now stands (M-2, M-3) and once at the release (M-4), and the renderer event
//! integrates the same rule (M-7). Plan `2026-11-27-missile-throws-and-escorts` adds throws and
//! turn rates (D-1 to D-4): a missile without either flies byte for byte as before (T-1, against
//! a table recorded on the tree before it); a throw flies its line at its horizontal share
//! (T-2, T-3); a turn-limited guidance turns by its rate (T-4); a turned scene turns the flight
//! (T-5); a banded throw draws one word per missile (T-6); a turn-limited throw never circles
//! its target (T-9); the four unbanded throw rows land on the `f64` oracle's tick (T-12) and the
//! Viking analogue's drop flies the release's bearing against a walking target (T-13). Package
//! 2b ships the Liberator analogue's banded throw: at its band's corners and with its own draws
//! it lands on the oracle's tick for the drawn direction (T-12), and it never circles its target
//! anywhere in its range (T-9 on the shipped row).
//!
//! # How it fits
//! The weapon is a scratch copy of a shipped ground missile weapon found by property (a ground
//! weapon with a projectile speed and no splash), widened so that nobody walks, with one strike
//! per release and scratch movers. Expected ticks come from an independent oracle in `f64`
//! (every value is a dyadic fraction, so `f64` is exact) or from the closed form of constant
//! acceleration, never from the code under test.
//!
//! # Invariants
//! - No unit is named: archetypes and weapons are found by their properties (charter §3.3),
//!   except in T-1's reference table, keyed by slug as the shipped-values tables are.
//! - Every world is flat and every flight runs along the x axis, so fixed-point lengths and
//!   directions are exact.

use sim_core::{ActiveProjectile, SimWorld, UnitArchetype, WeaponSpec};
use sim_map::{CliffLevel, GameMap, MapCell};
use sim_types::{
    AbilityTargetKind, AngleBand, AttackVisibility, CombatEventVisual, EntityId, MissileMover,
    MissilePhase, MoverType, PhaseEnd, PlayerId, PlayerView, ShapeKind, SimAngle, SimScalar,
    SimVec2, ThrowSpec, Tick, TickBundle, UnitOrder, UnitTypeId, TICKS_PER_SECOND,
};

type TestResult = Result<(), Box<dyn std::error::Error>>;

/// The shooter's position, in world units.
const SHOOTER: (i32, i32) = (6, 16);

fn bundle(tick: u32) -> TickBundle {
    TickBundle {
        tick: Tick(tick),
        commands: Vec::new(),
        state_checksum: None,
    }
}

fn scalar(value: f64) -> SimScalar {
    SimScalar::from_num(value)
}

/// The exact value of `s` (every value here is a dyadic fraction well inside `f64`'s mantissa).
fn value(s: SimScalar) -> f64 {
    #[expect(
        clippy::cast_precision_loss,
        reason = "raw values here stay below 2^53"
    )]
    let raw = s.raw() as f64;
    raw / 4_294_967_296.0
}

/// A phase with the given values, world units per tick and per tick squared; its end, if any,
/// a path flown.
fn phase(speed: Option<f64>, acceleration: f64, max: f64, ends: Option<f64>) -> MissilePhase {
    MissilePhase {
        speed: speed.map(scalar),
        acceleration: scalar(acceleration),
        max_speed: scalar(max),
        ends: ends.map(|after| PhaseEnd::Flown(scalar(after))),
        throw: None,
        turn_rate: None,
    }
}

/// A phase ending once at most `within` world units are left to the impact.
fn phase_within(speed: Option<f64>, acceleration: f64, max: f64, within: f64) -> MissilePhase {
    MissilePhase {
        ends: Some(PhaseEnd::Remaining(scalar(within))),
        ..phase(speed, acceleration, max, None)
    }
}

/// One mover admitting any distance with `phases`.
fn only(phases: Vec<MissilePhase>) -> Vec<MissileMover> {
    vec![MissileMover {
        up_to_range: None,
        phases,
    }]
}

/// A shipped mobile ground archetype whose ground weapon is a constant missile (no movers)
/// without an area: a template, any such archetype serves (its weapon is replaced or stripped),
/// and no mover data can change which one it is (plan `2026-11-28-missile-movers-b52` M-14).
fn missile_archetype(world: &SimWorld) -> Result<UnitArchetype, String> {
    world
        .catalog
        .archetypes()
        .filter(|arch| {
            arch.default_locomotion.mover_type == MoverType::Ground
                && arch.default_locomotion.max_speed > SimScalar::ZERO
        })
        .find(|arch| {
            arch.weapon_against(MoverType::Ground, None)
                .is_some_and(|w| {
                    w.projectile_speed.is_some()
                        && w.missile_movers.is_empty()
                        && w.splash.is_none()
                })
        })
        .cloned()
        .ok_or_else(|| "the shipped catalog has a constant ground missile weapon".to_owned())
}

/// The one shipped archetype for which `is` holds, or an error naming `what` and how many
/// matched: a finder selects one unit by a property unique to it (plan
/// `2026-11-28-missile-movers-b52` M-14), so an archetype that gains the property later makes
/// the finder fail instead of silently testing another unit.
fn one_archetype(
    world: &SimWorld,
    what: &str,
    is: impl Fn(&UnitArchetype) -> bool,
) -> Result<UnitArchetype, String> {
    // Authored rows only: a derived faction's twin is the same row under another identity
    // (`coven_catalog_tests.rs`), not a second unit with the property.
    let factions = world.catalog.factions();
    let found: Vec<&UnitArchetype> = world
        .catalog
        .archetypes()
        .filter(|arch| !factions.is_derived(arch.faction) && is(arch))
        .collect();
    match found.as_slice() {
        [one] => Ok((*one).clone()),
        other => Err(format!(
            "{what}: one shipped archetype, found {:?}",
            other.iter().map(|arch| &arch.slug).collect::<Vec<_>>()
        )),
    }
}

/// The movers of `weapon`, empty for none.
fn movers_of(weapon: Option<&WeaponSpec>) -> &[MissileMover] {
    weapon.map_or(&[], |w| w.missile_movers.as_slice())
}

/// The next free archetype identity.
fn free_type(world: &SimWorld) -> UnitTypeId {
    UnitTypeId(
        world
            .catalog
            .archetypes()
            .map(|arch| arch.unit_type_id.0)
            .max()
            .unwrap_or(0)
            + 1,
    )
}

/// The bench: a flat world, a shooter carrying the scratch weapon and an unarmed target on the
/// shooter's x axis, and the collision radii of both.
struct Bench {
    world: SimWorld,
    shooter: EntityId,
    target: EntityId,
    shooter_radius: SimScalar,
    target_radius: SimScalar,
    /// The scratch weapon's `projectile_speed`.
    speed: SimScalar,
}

/// The shipped missile weapon reaching across the bench with one strike per release; its
/// movers are `movers`, and its speed their top speed (or the shipped constant speed).
fn scratch_weapon(base: &UnitArchetype, movers: Vec<MissileMover>) -> Result<WeaponSpec, String> {
    let mut weapon = base
        .weapon_against(MoverType::Ground, None)
        .cloned()
        .ok_or("invariant: the archetype was chosen for its ground weapon")?;
    weapon.max_range = SimScalar::from_i32(20);
    weapon.min_range = SimScalar::ZERO;
    weapon.attacks_count = 1;
    weapon.first_strike_delay_ticks = 0;
    weapon.strike_interval_ticks = 0;
    if let Some(top) = movers
        .iter()
        .flat_map(|mover| mover.phases.iter().map(|phase| phase.max_speed))
        .max()
    {
        weapon.projectile_speed = Some(top);
    }
    weapon.missile_movers = movers;
    Ok(weapon)
}

/// Builds the bench: the target stands `edge` world units from the shooter, edge to edge (the
/// centre distance less both collision radii), and the weapon is changed by `edit` last.
fn bench(
    seed: u64,
    edge: SimScalar,
    movers: Vec<MissileMover>,
    edit: impl FnOnce(&mut WeaponSpec),
) -> Result<Bench, Box<dyn std::error::Error>> {
    let map = GameMap::new(32, 32, MapCell::default_ground(CliffLevel(0)))?;
    let mut world = sim_fixtures::world(map, seed);
    let base = missile_archetype(&world)?;
    let mut weapon = scratch_weapon(&base, movers)?;
    edit(&mut weapon);
    let speed = weapon
        .projectile_speed
        .ok_or("the scratch weapon is a missile")?;
    let shooter_type = free_type(&world);
    let mut shooter_arch = base.clone();
    shooter_arch.unit_type_id = shooter_type;
    "scratch_mover_shooter".clone_into(&mut shooter_arch.slug);
    // It sees the whole bench, so that every target the weapon reaches is in sight.
    shooter_arch.sight_radius = SimScalar::from_i32(24);
    shooter_arch.weapon = Some(weapon.clone());
    shooter_arch.ground_weapon = Some(weapon);
    shooter_arch.air_weapon = None;
    world.catalog.register(shooter_arch);
    let dummy = UnitTypeId(shooter_type.0 + 1);
    let mut dummy_arch = base.clone();
    dummy_arch.unit_type_id = dummy;
    "scratch_mover_target".clone_into(&mut dummy_arch.slug);
    dummy_arch.weapon = None;
    dummy_arch.ground_weapon = None;
    dummy_arch.air_weapon = None;
    world.catalog.register(dummy_arch);
    let radius = base.collision_radius;
    let origin = SimVec2::from_i32(SHOOTER.0, SHOOTER.1);
    let shooter = world.spawn_unit(shooter_type, PlayerId(0), origin)?;
    let at = SimVec2::new(origin.x + radius + radius + edge, origin.y);
    let target = world.spawn_unit(dummy, PlayerId(1), at)?;
    Ok(Bench {
        world,
        shooter,
        target,
        shooter_radius: radius,
        target_radius: radius,
        speed,
    })
}

/// What one flight did, in ticks of the world.
struct Flight {
    /// The tick whose step released the missile.
    released: u32,
    /// The tick whose step landed it (its target's vitals changed), if it did.
    landed: Option<u32>,
    /// The tick whose step removed the missile.
    gone: u32,
    /// The renderer event's flight time, seconds.
    duration_secs: Option<f32>,
    /// The missile as it stood after each step of its flight, release tick first.
    states: Vec<ActiveProjectile>,
}

impl Flight {
    /// Advances of the missile up to its landing, the release tick's included: the flight in
    /// ticks (§2.3's count).
    fn ticks(&self) -> Option<u32> {
        self.landed.map(|landed| landed - self.released + 1)
    }
}

impl Bench {
    fn vitals(&self, id: EntityId) -> Option<(SimScalar, SimScalar)> {
        self.world.entities.get(&id).map(|e| (e.hp, e.shields))
    }

    /// Orders the attack and steps until the first missile is released, then until it is gone;
    /// `mid_flight` runs after the release tick's step.
    fn fly(
        &mut self,
        mid_flight: impl FnOnce(&mut Self) -> Result<(), String>,
    ) -> Result<Flight, String> {
        self.world
            .entities
            .get_mut(&self.shooter)
            .ok_or("the shooter exists")?
            .issue_order(UnitOrder::attack(self.target), false)
            .map_err(|error| format!("{error:?}"))?;
        let full = self.vitals(self.target);
        let mut released = None;
        let mut duration_secs = None;
        for tick in 1..=80 {
            let snapshot = self.world.step(&bundle(tick));
            if let Some(secs) = snapshot.combat_events.iter().find_map(|event| match event {
                CombatEventVisual::ProjectileVisual { duration_secs, .. } => Some(*duration_secs),
                _ => None,
            }) {
                released = Some(tick);
                duration_secs = secs;
                break;
            }
        }
        let released = released.ok_or("the missile was released within 80 ticks")?;
        let mut flight = Flight {
            released,
            landed: (self.vitals(self.target) != full).then_some(released),
            gone: released,
            duration_secs,
            states: self
                .world
                .projectiles
                .first()
                .cloned()
                .into_iter()
                .collect(),
        };
        if self.world.projectiles.is_empty() {
            return Ok(flight);
        }
        mid_flight(self)?;
        for tick in released + 1..released + 300 {
            self.world.step(&bundle(tick));
            if flight.landed.is_none() && self.vitals(self.target) != full {
                flight.landed = Some(tick);
            }
            match self.world.projectiles.first() {
                Some(missile) if missile.id == flight.states[0].id => {
                    flight.states.push(missile.clone());
                }
                _ => {
                    flight.gone = tick;
                    return Ok(flight);
                }
            }
        }
        Err("the missile was gone within 300 ticks".to_owned())
    }
}

/// Whether `phase`'s end is due after `travelled` of `path`, a target standing still (plan
/// `2026-11-28-missile-movers-b52` D-2).
fn due(phase: &MissilePhase, travelled: f64, path: f64) -> bool {
    match phase.ends {
        Some(PhaseEnd::Flown(after)) => travelled >= value(after),
        Some(PhaseEnd::Remaining(within)) => path - travelled <= value(within),
        None => false,
    }
}

/// The oracle of D-2's integration in `f64` (exact for the dyadic values used here): the tick
/// on which a missile flying `phases` covers `path` towards a target standing still, the speed
/// and phase rules as the plans state them (the ends checked once at the release and after
/// each step), and the speed it reaches on each tick.
fn oracle(phases: &[MissilePhase], path: f64) -> (u32, Vec<f64>) {
    let mut index = 0;
    let mut speed = phases[0].speed.map_or(0.0, value);
    let mut travelled = 0.0;
    let mut speeds = Vec::new();
    while index + 1 < phases.len() && due(&phases[index], travelled, path) {
        index += 1;
        if let Some(start) = phases[index].speed {
            speed = value(start);
        }
    }
    for tick in 1..=10_000 {
        let p = &phases[index];
        let next = (speed + value(p.acceleration)).min(value(p.max_speed));
        let step = f64::midpoint(speed, next);
        if path - travelled <= step {
            return (tick, speeds);
        }
        travelled += step;
        speed = next;
        while index + 1 < phases.len() && due(&phases[index], travelled, path) {
            index += 1;
            if let Some(start) = phases[index].speed {
                speed = value(start);
            }
        }
        speeds.push(speed);
    }
    (u32::MAX, speeds)
}

/// The path a missile from the shooter's centre covers to land on a target `edge` away: the
/// centre distance less the target's radius.
fn path(bench: &Bench, edge: SimScalar) -> f64 {
    value(bench.shooter_radius + edge)
}

/// W-1: a missile without movers flies as `main`'s code flies it, its position on each tick
/// and its landing tick those of the old step (kept here), and its mover fields untouched.
#[test]
fn a_missile_without_movers_flies_as_before() -> TestResult {
    let mut bench = bench(0x3D1, scalar(5.25), Vec::new(), |_| {})?;
    let flight = bench.fly(|_| Ok(()))?;
    let first = flight.states.first().ok_or("the missile flew a tick")?;
    let speed = first.speed;
    let target = first.target_pos;
    let radius = bench.target_radius;
    let mut position = first.source_pos;
    let mut landed = None;
    for (advance, tick) in (flight.released..).enumerate() {
        let delta = target - position;
        if delta.length() <= speed + radius {
            landed = Some(tick);
            break;
        }
        position += delta.normalize_or_zero() * speed;
        let state = flight.states.get(advance).ok_or("the missile flew on")?;
        assert_eq!(state.current_pos, position, "tick {tick}");
        assert_eq!(
            (state.mover, state.phase, state.travelled),
            (None, 0, SimScalar::ZERO)
        );
        assert_eq!(state.speed, speed, "a constant missile keeps its speed");
    }
    assert_eq!(flight.landed, landed);
    Ok(())
}

/// W-2: one phase integrates constant acceleration exactly: uncapped, the missile lands on the
/// first tick `k` whose path `v₀k + ak²/2` reaches its target; capped, on the oracle's tick;
/// and its speed never exceeds the cap.
#[test]
fn one_phase_integrates_its_acceleration_exactly() -> TestResult {
    let (v0, a) = (0.25, 0.125);
    for (seed, edge) in (0x3D2_u64..).zip([3.0, 4.5, 6.75, 9.0]) {
        let phases = vec![phase(Some(v0), a, 64.0, None)];
        let mut bench = bench(seed, scalar(edge), only(phases), |_| {})?;
        let p = path(&bench, scalar(edge));
        let expected = (1_u32..=10_000)
            .find(|&k| {
                let k = f64::from(k);
                v0 * k + a * k * k / 2.0 >= p
            })
            .ok_or("a tick reaches the path")?;
        let flight = bench.fly(|_| Ok(()))?;
        assert_eq!(flight.ticks(), Some(expected), "edge {edge}");
    }
    for (seed, edge) in (0x3E0_u64..).zip([3.0, 7.5, 12.25]) {
        let phases = vec![phase(Some(0.125), 0.25, 0.75, None)];
        let mut bench = bench(seed, scalar(edge), only(phases.clone()), |_| {})?;
        let (expected, _) = oracle(&phases, path(&bench, scalar(edge)));
        let flight = bench.fly(|_| Ok(()))?;
        assert_eq!(flight.ticks(), Some(expected), "capped, edge {edge}");
        for state in &flight.states {
            assert!(
                state.speed <= scalar(0.75),
                "{:?} above the cap",
                state.speed
            );
        }
    }
    Ok(())
}

/// W-3: a two-phase mover switches on the first tick whose path flown reaches the first
/// phase's end; a second phase with a speed restarts at it, one without carries the speed in.
#[test]
fn a_phase_ends_once_its_path_is_flown() -> TestResult {
    for (seed, restart) in (0x3F0_u64..).zip([None, Some(1.0)]) {
        let phases = vec![
            phase(Some(0.25), 0.0, 0.25, Some(1.0)),
            phase(restart, 0.25, 2.0, None),
        ];
        let mut bench = bench(seed, scalar(9.0), only(phases.clone()), |_| {})?;
        let (expected, speeds) = oracle(&phases, path(&bench, scalar(9.0)));
        let flight = bench.fly(|_| Ok(()))?;
        assert_eq!(flight.ticks(), Some(expected), "restart {restart:?}");
        // Four ticks at 0.25 reach the end at 1.0: the fourth tick's step switches.
        for (index, state) in flight.states.iter().enumerate() {
            let switched = index >= 3;
            assert_eq!(
                state.phase,
                u8::from(switched),
                "tick {index} of the flight"
            );
            assert_eq!(state.mover, Some(0));
            assert_eq!(value(state.speed), speeds[index], "tick {index}");
        }
        let at_switch = flight.states.get(3).ok_or("the missile flew four ticks")?;
        assert_eq!(at_switch.speed, scalar(restart.unwrap_or(0.25)));
        assert_eq!(at_switch.travelled, SimScalar::ONE);
    }
    Ok(())
}

/// W-4: the band is the first whose bound admits the edge distance at the release (inclusive);
/// a target that walks closer in flight does not change it.
#[test]
fn the_band_is_chosen_once_at_the_release() -> TestResult {
    let bound = SimScalar::from_i32(2);
    let movers = vec![
        MissileMover {
            up_to_range: Some(bound),
            phases: vec![phase(Some(0.5), 0.0, 0.5, None)],
        },
        MissileMover {
            up_to_range: None,
            phases: vec![phase(Some(1.0), 0.0, 1.0, None)],
        },
    ];
    let epsilon = SimScalar::from_raw(1 << 16);
    for (seed, (edge, chosen)) in
        (0x400_u64..).zip([(bound - epsilon, 0), (bound, 0), (bound + epsilon, 1)])
    {
        let mut bench = bench(seed, edge, movers.clone(), |_| {})?;
        let flight = bench.fly(|_| Ok(()))?;
        let first = flight.states.first().ok_or("the missile flew a tick")?;
        assert_eq!(first.mover, Some(chosen), "edge {edge:?}");
    }
    let mut bench = bench(0x410, SimScalar::from_i32(6), movers, |_| {})?;
    let shooter_at = bench.world.entities[&bench.shooter].position;
    let flight = bench.fly(|bench| {
        bench
            .world
            .entities
            .get_mut(&bench.target)
            .ok_or("the target exists")?
            .issue_order(UnitOrder::Move { target: shooter_at }, false)
            .map_err(|error| format!("{error:?}"))?
            .then_some(())
            .ok_or_else(|| "the target took its move".to_owned())
    })?;
    assert!(flight.states.len() > 2, "the missile flew several ticks");
    assert!(
        flight.states.iter().all(|state| state.mover == Some(1)),
        "the band chosen at the release is kept"
    );
    Ok(())
}

/// The two-phase mover of M-2 to M-4 and M-7: a constant 0.25 until at most 4 world units are
/// left to the impact, then accelerating from the speed carried in.
fn kill_phase_mover() -> Vec<MissilePhase> {
    vec![
        phase_within(Some(0.25), 0.0, 0.25, 4.0),
        phase(None, 0.25, 2.0, None),
    ]
}

/// M-2 (plan `2026-11-28-missile-movers-b52` D-2): at a target standing still, the missile
/// switches on the first tick after whose step the path left is at most the end's 4 world
/// units, and lands on the oracle's tick, for a table of paths around the end.
#[test]
fn a_phase_ends_once_the_path_left_is_within_its_end() -> TestResult {
    let phases = kill_phase_mover();
    let probe = bench(0x5A0, scalar(6.0), only(phases.clone()), |_| {})?;
    let radius = value(probe.shooter_radius);
    // Paths 4.125 to 9: the switch at the release tick's step, a few ticks in, and far in.
    for (seed, path) in (0x5A1_u64..).zip([4.125, 4.25, 4.5, 4.75, 5.0, 5.5, 6.25, 9.0]) {
        let edge = path - radius;
        let mut bench = bench(seed, scalar(edge), only(phases.clone()), |_| {})?;
        let (expected, speeds) = oracle(&phases, path);
        let flight = bench.fly(|_| Ok(()))?;
        assert_eq!(flight.ticks(), Some(expected), "path {path}");
        for (index, state) in flight.states.iter().enumerate() {
            let left = path - value(state.travelled);
            assert_eq!(
                state.phase,
                u8::from(left <= 4.0),
                "path {path}, tick {index} of the flight, {left} left"
            );
            assert_eq!(
                value(state.speed),
                speeds[index],
                "path {path}, tick {index}"
            );
        }
        assert_eq!(
            flight.states.first().map(|first| first.travelled),
            Some(scalar(0.25)),
            "path {path}: released outside the end, its first step is the first phase's"
        );
    }
    Ok(())
}

/// The tick of the flight (0 the release tick's step) on which `flight`'s missile entered its
/// second phase.
fn switch_tick(flight: &Flight) -> Option<usize> {
    flight.states.iter().position(|state| state.phase == 1)
}

/// M-3: the end follows the target. Released 9 world units of path away, the same missile at a
/// target walking towards the launcher switches earlier, and at one walking away later, than
/// at a target standing still; the band chosen at the release is kept throughout (W-4's rule).
#[test]
fn a_target_relative_end_follows_a_moving_target() -> TestResult {
    let movers = vec![
        MissileMover {
            up_to_range: Some(SimScalar::ONE),
            phases: vec![phase(Some(1.0), 0.0, 1.0, None)],
        },
        MissileMover {
            up_to_range: None,
            phases: kill_phase_mover(),
        },
    ];
    let mut switches = Vec::new();
    // Towards a point in front of the launcher, or away to the bench's far side.
    for (seed, walk) in (0x5B0_u64..).zip([None, Some(SHOOTER.0 + 3), Some(30)]) {
        let mut bench = bench(seed, scalar(8.5), movers.clone(), |_| {})?;
        let flight = bench.fly(|bench| {
            let Some(x) = walk else {
                return Ok(());
            };
            let to = SimVec2::from_i32(x, SHOOTER.1);
            bench
                .world
                .entities
                .get_mut(&bench.target)
                .ok_or("the target exists")?
                .issue_order(UnitOrder::Move { target: to }, false)
                .map_err(|error| format!("{error:?}"))?
                .then_some(())
                .ok_or_else(|| "the target took its move".to_owned())
        })?;
        assert!(
            flight.states.iter().all(|state| state.mover == Some(1)),
            "walk {walk:?}: the band chosen at the release is kept"
        );
        switches.push(switch_tick(&flight).ok_or("the missile reached its kill phase")?);
    }
    let (still, towards, away) = (switches[0], switches[1], switches[2]);
    assert!(towards < still, "towards the launcher: {towards} < {still}");
    assert!(away > still, "away from the launcher: {away} > {still}");
    Ok(())
}

/// M-4: a missile released with at most the end's distance left starts in the next phase, its
/// first step that phase's integration from the speed carried in; a positive `Flown` end is
/// never entered at the release, however short.
#[test]
fn the_release_enters_a_phase_whose_end_is_already_due() -> TestResult {
    let mut inside = bench(0x5C0, scalar(1.0), only(kill_phase_mover()), |_| {})?;
    let flight = inside.fly(|_| Ok(()))?;
    let first = flight.states.first().ok_or("the missile flew a tick")?;
    // From 0.25 carried in, accelerating 0.25: the release tick's step is 0.375.
    assert_eq!(
        (first.phase, first.travelled, first.speed),
        (1, scalar(0.375), scalar(0.5)),
        "it starts in its kill phase"
    );
    let shortest = vec![
        phase(Some(0.25), 0.0, 0.25, Some(1.0 / 64.0)),
        phase(Some(1.0), 0.0, 1.0, None),
    ];
    let mut flown = bench(0x5C1, scalar(1.0), only(shortest), |_| {})?;
    let flight = flown.fly(|_| Ok(()))?;
    let first = flight.states.first().ok_or("the missile flew a tick")?;
    assert_eq!(
        first.travelled,
        scalar(0.25),
        "the first step is the first phase's"
    );
    assert_eq!(
        (first.phase, first.speed),
        (1, SimScalar::ONE),
        "then its path-flown end is due"
    );
    Ok(())
}

/// M-7: the renderer event of a missile with a target-relative end lasts the flight the same
/// integration gives over the drawn path, a launch inside the end distance included.
#[test]
fn a_target_relative_missiles_event_lasts_its_integrated_flight() -> TestResult {
    let phases = kill_phase_mover();
    for (seed, edge) in (0x5D0_u64..).zip([0.5, 2.0, 3.5, 4.0, 4.5, 5.0, 9.0]) {
        let mut bench = bench(seed, scalar(edge), only(phases.clone()), |_| {})?;
        let (ticks, _) = oracle(&phases, edge.max(0.05));
        let flight = bench.fly(|_| Ok(()))?;
        #[expect(clippy::cast_precision_loss, reason = "a small tick count")]
        let expected = ticks.max(1) as f32 / f32::from(TICKS_PER_SECOND);
        assert_eq!(flight.duration_secs, Some(expected), "edge {edge}");
    }
    Ok(())
}

/// W-7: a mover missile whose flight outlasts the weapon's lifetime fuels out on the tick a
/// constant one does, and strikes nothing.
#[test]
fn a_mover_missile_fuels_out_as_a_constant_one_does() -> TestResult {
    let mut gone = Vec::new();
    for (seed, movers) in
        (0x420_u64..).zip([Vec::new(), only(vec![phase(Some(0.125), 0.0, 0.125, None)])])
    {
        let mut bench = bench(seed, scalar(8.0), movers, |weapon| {
            weapon.projectile_speed = Some(scalar(0.125));
            weapon.max_projectile_lifetime_ticks = 10;
        })?;
        let flight = bench.fly(|_| Ok(()))?;
        assert_eq!(flight.landed, None, "a fueled-out missile strikes nothing");
        gone.push(flight.gone - flight.released);
    }
    assert_eq!(gone, vec![9, 9], "both fuel out on their tenth advance");
    Ok(())
}

/// W-8: the target dies during the first phase; the missile flies its profile on to the last
/// point, switching phase on its path as before, lands there and damages no unit.
#[test]
fn a_mover_missile_whose_target_dies_flies_its_profile_to_the_last_point() -> TestResult {
    let phases = vec![
        phase(Some(0.25), 0.0, 0.25, Some(1.0)),
        phase(None, 0.25, 2.0, None),
    ];
    let mut bench = bench(0x430, scalar(9.0), only(phases.clone()), |_| {})?;
    let shooter_full = bench.vitals(bench.shooter);
    let last = bench.world.entities[&bench.target].position;
    let flight = bench.fly(|bench| {
        bench
            .world
            .entities
            .get_mut(&bench.target)
            .ok_or("the target exists")?
            .hp = SimScalar::ZERO;
        Ok(())
    })?;
    // Landing on a point: no target radius, so the path is the centre distance.
    let source = flight
        .states
        .first()
        .ok_or("the missile flew a tick")?
        .source_pos;
    let centre = value((last - source).length());
    let (expected, speeds) = oracle(&phases, centre);
    assert_eq!(
        flight.gone - flight.released + 1,
        expected,
        "it lands on the last point"
    );
    for (index, state) in flight.states.iter().enumerate().skip(1) {
        assert_eq!(state.target_id, None, "tick {index}: the target is lost");
        assert_eq!(state.target_pos, last);
        assert_eq!(value(state.speed), speeds[index], "tick {index}");
    }
    assert!(
        flight.states.iter().any(|state| state.phase == 1),
        "it reached its second phase"
    );
    assert_eq!(
        bench.vitals(bench.shooter),
        shooter_full,
        "no unit takes damage"
    );
    Ok(())
}

/// W-9: the renderer event of a mover missile lasts the flight the same integration gives over
/// the drawn path (the centre distance less both radii, at least 0.05), in seconds of 25 ticks.
#[test]
fn a_mover_missiles_event_lasts_its_integrated_flight() -> TestResult {
    let phases = vec![
        phase(Some(0.25), 0.0, 0.25, Some(1.0)),
        phase(None, 0.25, 2.0, None),
    ];
    for (seed, edge) in (0x440_u64..).zip([0.5, 2.0, 5.0, 9.0]) {
        let mut bench = bench(seed, scalar(edge), only(phases.clone()), |_| {})?;
        let (ticks, _) = oracle(&phases, edge.max(0.05));
        let flight = bench.fly(|_| Ok(()))?;
        #[expect(clippy::cast_precision_loss, reason = "a small tick count")]
        let expected = ticks.max(1) as f32 / f32::from(TICKS_PER_SECOND);
        assert_eq!(flight.duration_secs, Some(expected), "edge {edge}");
    }
    Ok(())
}

/// W-9, constant half: a missile without movers keeps `main`'s event, `ceil(path / speed)`
/// ticks over the drawn path, computed here as `main` computes it.
#[test]
fn a_constant_missiles_event_lasts_as_before() -> TestResult {
    for (seed, edge) in (0x450_u64..).zip([0.0, 0.5, 2.0, 5.0, 9.0]) {
        let mut bench = bench(seed, scalar(edge), Vec::new(), |_| {})?;
        let flight = bench.fly(|_| Ok(()))?;
        let speed = bench.speed;
        let drawn = scalar(edge).max(scalar(0.05));
        let ticks = (drawn / speed).saturating_ceil().saturating_to_u32().max(1);
        #[expect(clippy::cast_precision_loss, reason = "a small tick count")]
        let expected = ticks as f32 / f32::from(TICKS_PER_SECOND);
        assert_eq!(flight.duration_secs, Some(expected), "edge {edge}");
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// The shipped weapons (W-11 to W-16, plan `2026-11-27-weapon-delivery` WP2)
// ---------------------------------------------------------------------------------------------

/// Registers a copy of `arch` under the next free identity, changed by `edit`.
fn register(
    world: &mut SimWorld,
    arch: &UnitArchetype,
    edit: impl FnOnce(&mut UnitArchetype),
) -> UnitTypeId {
    let id = free_type(world);
    let mut copy = arch.clone();
    copy.unit_type_id = id;
    format!("scratch_mover_{}", id.0).clone_into(&mut copy.slug);
    edit(&mut copy);
    world.catalog.register(copy);
    id
}

/// Strips `arch` of its weapons and gives it `sight` and a deep pool of life, so it neither
/// fights back nor dies of the strikes a test counts.
fn unarmed(sight: SimScalar) -> impl FnOnce(&mut UnitArchetype) {
    move |copy: &mut UnitArchetype| {
        copy.weapon = None;
        copy.ground_weapon = None;
        copy.air_weapon = None;
        copy.sight_radius = sight;
        copy.detection_radius = None;
    }
}

/// The shipped mobile air unit whose air weapon's movers start with a bounded band (5.0.14's
/// `MissileDefault` up to 1): the Phoenix analogue.
fn air_mover_unit(world: &SimWorld) -> Result<UnitArchetype, String> {
    one_archetype(world, "the Phoenix analogue", |arch| {
        arch.default_locomotion.mover_type == MoverType::Air
            && arch.default_locomotion.max_speed > SimScalar::ZERO
            && movers_of(arch.air_weapon.as_ref())
                .first()
                .is_some_and(|mover| mover.up_to_range.is_some())
    })
}

/// The shipped structure whose ground weapon flies movers: the Spine Crawler analogue.
fn ground_mover_structure(world: &SimWorld) -> Result<UnitArchetype, String> {
    one_archetype(world, "the Spine Crawler analogue", |arch| {
        matches!(arch.shape, ShapeKind::BuildingDome { .. })
            && !movers_of(arch.ground_weapon.as_ref()).is_empty()
    })
}

/// A duel on open ground between the shipped `attacker` (a structure when it has a dome) of
/// player 0 and an unarmed copy of `victim` of player 1 seeing `sight`, `edge` world units
/// apart edge to edge along the x axis; `edit` changes the attacker's copy first.
fn shipped_duel(
    seed: u64,
    attacker: &UnitArchetype,
    victim: &UnitArchetype,
    sight: SimScalar,
    edge: SimScalar,
    edit: impl FnOnce(&mut UnitArchetype),
) -> Result<Bench, Box<dyn std::error::Error>> {
    let map = GameMap::new(32, 32, MapCell::default_ground(CliffLevel(0)))?;
    let mut world = sim_fixtures::world(map, seed);
    // Power is `power_tests.rs`' subject: a shooting structure works without a power field
    // here, so the recorded flights (and their digests) stand (plan
    // `2026-12-02-morphs-larva-warpin-power` D-12).
    let shooter_type = register(&mut world, attacker, |copy| {
        edit(copy);
        copy.capabilities.power_user = None;
    });
    let target_type = register(&mut world, victim, unarmed(sight));
    let shooter = if matches!(attacker.shape, ShapeKind::BuildingDome { .. }) {
        world.spawn_structure(shooter_type, PlayerId(0), 6, 15)?
    } else {
        world.spawn_unit(shooter_type, PlayerId(0), SimVec2::from_i32(7, 16))?
    };
    let origin = world.entities[&shooter].position;
    let at = SimVec2::new(
        origin.x + attacker.collision_radius + victim.collision_radius + edge,
        origin.y,
    );
    let target = world.spawn_unit(target_type, PlayerId(1), at)?;
    let entity = world.entities.get_mut(&target).ok_or("spawned")?;
    entity.max_hp = SimScalar::from_i32(100_000);
    entity.hp = entity.max_hp;
    // It holds, so it neither flees nor is pushed out of reach.
    entity
        .issue_order(UnitOrder::HoldPosition, false)
        .map_err(|error| format!("{error:?}"))?;
    let speed = attacker
        .weapon_against(victim.default_locomotion.mover_type, None)
        .and_then(|w| w.projectile_speed)
        .ok_or("the attacker's weapon against the victim is a missile")?;
    Ok(Bench {
        world,
        shooter,
        target,
        shooter_radius: attacker.collision_radius,
        target_radius: victim.collision_radius,
        speed,
    })
}

/// The images `viewer` is listed, by attacker.
fn images(world: &SimWorld, viewer: u8) -> Vec<EntityId> {
    let mut view = PlayerView::default();
    world.write_player_view(PlayerId(viewer), &mut view);
    view.attack_snapshots
        .iter()
        .map(|entry| entry.entity)
        .collect()
}

/// W-11: the Phoenix analogue's release strikes nothing; both strikes land together on the
/// tick of §2.3's table (2 ticks at edge 0.5, 8 at 3, 10 at 5, the release tick counted), and
/// its `Visible` damage reveals it on that tick, not at the release.
#[test]
fn the_air_mover_weapon_lands_both_strikes_after_its_flight() -> TestResult {
    let world = sim_fixtures::world(
        GameMap::new(8, 8, MapCell::default_ground(CliffLevel(0)))?,
        1,
    );
    let phoenix = air_mover_unit(&world)?;
    for (seed, (edge, expected)) in (0x500_u64..).zip([(0.5, 2), (3.0, 8), (5.0, 10)]) {
        let mut bench = shipped_duel(seed, &phoenix, &phoenix, scalar(10.0), scalar(edge), |_| {})?;
        let flight = bench.fly(|_| Ok(()))?;
        let first = flight.states.first().ok_or("the missile flew a tick")?;
        assert_eq!(first.strikes, 2, "one missile carries both strikes");
        assert!(first.mover.is_some(), "it flies a mover");
        assert_eq!(flight.ticks(), Some(expected), "edge {edge}");
        assert!(
            bench.world.entities[&bench.shooter].is_attack_revealed_to(PlayerId(1)),
            "edge {edge}: the impact reveals the attacker"
        );
    }
    // The reveal starts on the landing tick: stepped tick by tick, not before.
    let mut bench = shipped_duel(0x510, &phoenix, &phoenix, scalar(10.0), scalar(5.0), |_| {})?;
    let full = bench.vitals(bench.target);
    let mut released = None;
    let mut ticks = Vec::new();
    for tick in 1..=120 {
        if tick == 1 {
            bench
                .world
                .entities
                .get_mut(&bench.shooter)
                .ok_or("the shooter exists")?
                .issue_order(UnitOrder::attack(bench.target), false)
                .map_err(|error| format!("{error:?}"))?;
        }
        bench.world.step(&bundle(tick));
        if released.is_none() && !bench.world.projectiles.is_empty() {
            released = Some(tick);
        }
        let shown = bench.world.entities[&bench.shooter].is_attack_revealed_to(PlayerId(1));
        ticks.push((tick, shown, bench.vitals(bench.target) != full));
        if bench.vitals(bench.target) != full {
            break;
        }
    }
    let released = released.ok_or("released")?;
    for &(tick, shown, struck) in &ticks {
        assert_eq!(
            shown, struck,
            "tick {tick} (released {released}): revealed only once struck"
        );
    }
    assert_eq!(ticks.last().map(|t| t.0), Some(released + 9));
    Ok(())
}

/// W-12: the Spine Crawler analogue's tentacle lands on the tick of §2.3's table; the short band
/// (edge 3 or less) is the slower one.
#[test]
fn the_structure_mover_weapon_lands_after_its_band_s_flight() -> TestResult {
    let world = sim_fixtures::world(
        GameMap::new(8, 8, MapCell::default_ground(CliffLevel(0)))?,
        1,
    );
    let spine = ground_mover_structure(&world)?;
    let victim = missile_archetype(&world)?;
    for (seed, (edge, expected)) in
        (0x520_u64..).zip([(0.5, 6), (2.0, 7), (3.0, 7), (3.5, 4), (5.0, 4), (7.0, 5)])
    {
        let mut bench = shipped_duel(seed, &spine, &victim, scalar(10.0), scalar(edge), |_| {})?;
        let flight = bench.fly(|_| Ok(()))?;
        let first = flight.states.first().ok_or("the missile flew a tick")?;
        assert_eq!(
            first.mover,
            Some(u8::from(edge > 3.0)),
            "edge {edge}: its band"
        );
        assert_eq!(flight.ticks(), Some(expected), "edge {edge}");
    }
    Ok(())
}

/// What a target-loss case does to the bench right after the release.
type Loss = fn(&mut Bench) -> Result<(), String>;

fn dies(bench: &mut Bench) -> Result<(), String> {
    bench
        .world
        .entities
        .get_mut(&bench.target)
        .ok_or("target")?
        .hp = SimScalar::ZERO;
    Ok(())
}

fn turns_invulnerable(bench: &mut Bench) -> Result<(), String> {
    bench
        .world
        .entities
        .get_mut(&bench.target)
        .ok_or("target")?
        .is_invulnerable = true;
    Ok(())
}

fn cloaks(bench: &mut Bench) -> Result<(), String> {
    bench
        .world
        .entities
        .get_mut(&bench.target)
        .ok_or("target")?
        .is_cloaked = true;
    Ok(())
}

fn blinks(bench: &mut Bench) -> Result<(), String> {
    let entity = bench
        .world
        .entities
        .get_mut(&bench.target)
        .ok_or("target")?;
    let away = SimVec2::new(
        entity.position.x,
        entity.position.y + SimScalar::from_i32(6),
    );
    entity.teleport_to(away);
    Ok(())
}

fn loads(bench: &mut Bench) -> Result<(), String> {
    let kind = bench.world.entities[&bench.target].unit_type_id;
    let carrier = bench
        .world
        .spawn_unit(kind, PlayerId(1), SimVec2::from_i32(28, 28))
        .map_err(|error| format!("{error:?}"))?;
    bench
        .world
        .try_load_unit_into_transport(bench.target, carrier)
        .map(|_| ())
        .map_err(|error| format!("{error:?}"))
}

/// Plays `loss` on `bench` after the release: the missile flies on to the target's point at the
/// release and lands there, and the target's vitals do not change after the loss.
fn lands_on_the_last_point(mut bench: Bench, loss: Loss, case: &str) -> TestResult {
    let last = bench.world.entities[&bench.target].position;
    let mut after_loss = None;
    let flight = bench.fly(|bench| {
        loss(bench)?;
        after_loss = Some(bench.vitals(bench.target));
        Ok(())
    })?;
    let lost = flight.states.last().ok_or("the missile flew on")?;
    assert_eq!(lost.target_id, None, "{case}: the target is lost");
    assert_eq!(lost.target_pos, last, "{case}: it flies to the last point");
    if let (Some(before), Some(now)) = (after_loss.flatten(), bench.vitals(bench.target)) {
        assert_eq!(now, before, "{case}: the lost missile strikes no unit");
    }
    Ok(())
}

/// W-13: for both weapons, a target that dies, turns invulnerable, cloaks undetected or blinks
/// in flight, or (the ground target) is loaded, is lost: the missile lands on the last point and
/// damages nothing (§2.2 rule 3: `ValidateWeapon`, `ValidateTeleport`, `PointFallback`).
#[test]
fn a_mover_weapons_lost_target_is_missed_on_the_last_point() -> TestResult {
    let world = sim_fixtures::world(
        GameMap::new(8, 8, MapCell::default_ground(CliffLevel(0)))?,
        1,
    );
    let phoenix = air_mover_unit(&world)?;
    let spine = ground_mover_structure(&world)?;
    let victim = missile_archetype(&world)?;
    let air: [(&str, Loss); 4] = [
        ("dies", dies),
        ("invulnerable", turns_invulnerable),
        ("cloaks", cloaks),
        ("blinks", blinks),
    ];
    for (seed, (case, loss)) in (0x530_u64..).zip(air) {
        let bench = shipped_duel(seed, &phoenix, &phoenix, scalar(10.0), scalar(5.0), |_| {})?;
        lands_on_the_last_point(bench, loss, &format!("air, {case}"))?;
    }
    let ground: [(&str, Loss); 5] = [
        ("dies", dies),
        ("loaded", loads),
        ("invulnerable", turns_invulnerable),
        ("cloaks", cloaks),
        ("blinks", blinks),
    ];
    for (seed, (case, loss)) in (0x540_u64..).zip(ground) {
        let bench = shipped_duel(seed, &spine, &victim, scalar(10.0), scalar(2.0), |_| {})?;
        lands_on_the_last_point(bench, loss, &format!("ground, {case}"))?;
    }
    Ok(())
}

/// W-14: both weapons release again one period after a release, whatever the flight between
/// (the random delay cleared so the period is exact).
#[test]
fn a_mover_weapons_cooldown_runs_from_the_release() -> TestResult {
    let world = sim_fixtures::world(
        GameMap::new(8, 8, MapCell::default_ground(CliffLevel(0)))?,
        1,
    );
    let phoenix = air_mover_unit(&world)?;
    let spine = ground_mover_structure(&world)?;
    let victim = missile_archetype(&world)?;
    let no_delay = |copy: &mut UnitArchetype| {
        for weapon in [
            &mut copy.weapon,
            &mut copy.ground_weapon,
            &mut copy.air_weapon,
        ]
        .into_iter()
        .flatten()
        {
            weapon.random_delay_min = SimScalar::ZERO;
            weapon.random_delay_max = SimScalar::ZERO;
        }
    };
    for (seed, (attacker, target, edge)) in
        (0x550_u64..).zip([(&phoenix, &phoenix, 5.0), (&spine, &victim, 2.0)])
    {
        let mut bench = shipped_duel(seed, attacker, target, scalar(10.0), scalar(edge), no_delay)?;
        let period = attacker
            .weapon_against(target.default_locomotion.mover_type, None)
            .map(|w| u32::from(w.period_ticks))
            .ok_or("armed")?;
        bench
            .world
            .entities
            .get_mut(&bench.shooter)
            .ok_or("the shooter exists")?
            .issue_order(UnitOrder::attack(bench.target), false)
            .map_err(|error| format!("{error:?}"))?;
        let mut releases = Vec::new();
        for tick in 1..=200 {
            let snapshot = bench.world.step(&bundle(tick));
            if snapshot
                .combat_events
                .iter()
                .any(|event| matches!(event, CombatEventVisual::ProjectileVisual { .. }))
            {
                releases.push(tick);
            }
            if releases.len() == 3 {
                break;
            }
        }
        assert_eq!(releases.len(), 3, "{}: three releases", attacker.slug);
        assert_eq!(releases[1] - releases[0], period, "{}", attacker.slug);
        assert_eq!(releases[2] - releases[1], period, "{}", attacker.slug);
    }
    Ok(())
}

/// W-15: a missile weapon with a `Hidden` launch, released at a unit whose owner does not see
/// it, leaves that owner no image (D-7); its `Visible` impact reveals it as before. The shipped
/// catalog's one such weapon, the Mothership Carrier analogue's salvo, became a launch weapon
/// (plan `2026-11-28-carrier-interceptors` WP3, B-22), so the rule is checked on a copy of the
/// shipped ground missile weapon with its launch made `Hidden`.
#[test]
fn the_launchless_salvo_shows_nothing_at_its_release() -> TestResult {
    let world = sim_fixtures::world(
        GameMap::new(8, 8, MapCell::default_ground(CliffLevel(0)))?,
        1,
    );
    let victim = missile_archetype(&world)?;
    let mut carrier = victim.clone();
    for weapon in [
        carrier.weapon.as_mut(),
        carrier.ground_weapon.as_mut(),
        carrier.air_weapon.as_mut(),
    ]
    .into_iter()
    .flatten()
    {
        weapon.launch_visibility = AttackVisibility::Hidden;
    }
    let mut bench = shipped_duel(
        0x560,
        &carrier,
        &victim,
        SimScalar::ONE,
        scalar(6.0),
        |_| {},
    )?;
    let mut listed = Vec::new();
    let mut revealed_at_release = None;
    let flight = bench.fly(|bench| {
        listed = images(&bench.world, 1);
        revealed_at_release =
            Some(bench.world.entities[&bench.shooter].is_attack_revealed_to(PlayerId(1)));
        Ok(())
    })?;
    assert!(
        !listed.contains(&bench.shooter),
        "no image at the release: {listed:?}"
    );
    assert_eq!(revealed_at_release, Some(false));
    assert!(flight.landed.is_some(), "the salvo lands");
    if let AttackVisibility::Visible { .. } = carrier
        .weapon_against(MoverType::Ground, None)
        .map_or(AttackVisibility::Snapshot, |w| w.attack_visibility)
    {
        assert!(
            bench.world.entities[&bench.shooter].is_attack_revealed_to(PlayerId(1)),
            "its impact reveals it"
        );
    }
    Ok(())
}

/// W-16: a release of either mover weapon at a unit whose owner does not see the attacker lists
/// the attacker's image for that owner on the release tick (owner answer Q0128 1(a)).
#[test]
fn a_mover_weapons_release_shows_its_attacker() -> TestResult {
    let world = sim_fixtures::world(
        GameMap::new(8, 8, MapCell::default_ground(CliffLevel(0)))?,
        1,
    );
    let phoenix = air_mover_unit(&world)?;
    let spine = ground_mover_structure(&world)?;
    let victim = missile_archetype(&world)?;
    for (seed, (attacker, target, edge)) in
        (0x570_u64..).zip([(&phoenix, &phoenix, 5.0), (&spine, &victim, 5.0)])
    {
        let mut bench = shipped_duel(seed, attacker, target, SimScalar::ONE, scalar(edge), |_| {})?;
        let mut listed = Vec::new();
        bench.fly(|bench| {
            listed = images(&bench.world, 1);
            Ok(())
        })?;
        assert!(
            listed.contains(&bench.shooter),
            "{}: image at the release",
            attacker.slug
        );
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// The High Templar analogue's bolt (M-9, plan `2026-11-28-missile-movers-b52` WP2)
// ---------------------------------------------------------------------------------------------

/// The shipped mobile ground caster whose only weapon is a constant missile and which casts an
/// energy-costing spell at a position: the High Templar analogue (Psionic Storm). The Ravager
/// analogue's bile costs no energy and the Queen analogue has an air weapon block.
fn bolt_caster(world: &SimWorld) -> Result<UnitArchetype, String> {
    one_archetype(world, "the High Templar analogue", |arch| {
        arch.default_locomotion.mover_type == MoverType::Ground
            && arch.default_locomotion.max_speed > SimScalar::ZERO
            && arch.air_weapon.is_none()
            && arch
                .weapon
                .as_ref()
                .is_some_and(|w| w.projectile_speed.is_some() && w.missile_movers.is_empty())
            && arch.abilities.iter().any(|ability| {
                ability.target_kind == AbilityTargetKind::TargetPosition
                    && ability.energy_cost > SimScalar::ZERO
            })
    })
}

/// M-9: the High Templar analogue's bolt, released at a held target 0.63 and 5.9 world units away
/// edge to edge, lands after `ceil(path / 1.05)` ticks, `MissileDefault`'s 18.75 (S12), one tick
/// before a bolt of 1.0 per tick would (§2.4: paths 1.005 and 6.275 with its radius 0.375).
#[test]
fn the_bolt_flies_missile_defaults_speed() -> TestResult {
    let world = sim_fixtures::world(
        GameMap::new(8, 8, MapCell::default_ground(CliffLevel(0)))?,
        1,
    );
    let caster = bolt_caster(&world)?;
    let victim = missile_archetype(&world)?;
    for (seed, edge) in (0x600_u64..).zip([0.63, 5.9]) {
        let mut bench = shipped_duel(seed, &caster, &victim, scalar(10.0), scalar(edge), |_| {})?;
        let path = bench.shooter_radius + scalar(edge);
        let ticks = |speed: SimScalar| (path / speed).saturating_ceil().saturating_to_u32();
        assert!(
            (value(bench.speed) - 1.05).abs() < 1e-6,
            "MissileDefault's 18.75 x 0.056, not {:?}",
            bench.speed
        );
        let flight = bench.fly(|_| Ok(()))?;
        // At 0.63 the bolt lands on its release tick, so no state of its flight remains.
        assert!(
            flight.states.iter().all(|state| state.mover.is_none()),
            "a constant missile"
        );
        assert_eq!(flight.ticks(), Some(ticks(bench.speed)), "edge {edge}");
        assert_eq!(
            flight.ticks(),
            Some(ticks(SimScalar::ONE) - 1),
            "edge {edge}: one tick before a bolt of 1.0"
        );
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// The shipped movers of plan `2026-11-28-missile-movers-b52` (M-12, M-15, M-16; WP3 to WP5)
// ---------------------------------------------------------------------------------------------

/// The shipped mobile air unit whose air weapon flies movers and reaches 9 world units: the
/// Viking analogue.
fn viking(world: &SimWorld) -> Result<UnitArchetype, String> {
    one_archetype(world, "the Viking analogue", |arch| {
        arch.default_locomotion.mover_type == MoverType::Air
            && arch.default_locomotion.max_speed > SimScalar::ZERO
            && arch.air_weapon.as_ref().is_some_and(|w| {
                !w.missile_movers.is_empty() && w.max_range == SimScalar::from_i32(9)
            })
    })
}

/// The shipped air unit whose air weapon flies movers and splashes: the Liberator analogue.
fn liberator(world: &SimWorld) -> Result<UnitArchetype, String> {
    one_archetype(world, "the Liberator analogue", |arch| {
        arch.default_locomotion.mover_type == MoverType::Air
            && arch
                .air_weapon
                .as_ref()
                .is_some_and(|w| !w.missile_movers.is_empty() && w.splash.is_some())
    })
}

/// The shipped unit, not a structure, whose primary `weapon` flies movers and spaces its two
/// strikes: the Banshee analogue.
fn banshee(world: &SimWorld) -> Result<UnitArchetype, String> {
    one_archetype(world, "the Banshee analogue", |arch| {
        !matches!(arch.shape, ShapeKind::BuildingDome { .. })
            && !movers_of(arch.weapon.as_ref()).is_empty()
            && arch
                .weapon
                .as_ref()
                .is_some_and(|w| w.strike_interval_ticks > 0)
    })
}

/// The shipped structure whose air weapon flies movers: the Missile Turret analogue.
fn missile_turret(world: &SimWorld) -> Result<UnitArchetype, String> {
    one_archetype(world, "the Missile Turret analogue", |arch| {
        matches!(arch.shape, ShapeKind::BuildingDome { .. })
            && !movers_of(arch.air_weapon.as_ref()).is_empty()
    })
}

/// What a volley did: the ticks on which its missiles were released and on which its target's
/// vitals dropped.
struct Volley {
    releases: Vec<u32>,
    strikes: Vec<u32>,
}

/// Orders `bench`'s shooter to attack and steps until `strikes` drops of the target's life plus
/// shields (a regenerating target's rise is not a strike), or 200 ticks; every renderer missile
/// event counts as a release.
fn volley(bench: &mut Bench, strikes: usize) -> Result<Volley, String> {
    bench
        .world
        .entities
        .get_mut(&bench.shooter)
        .ok_or("the shooter exists")?
        .issue_order(UnitOrder::attack(bench.target), false)
        .map_err(|error| format!("{error:?}"))?;
    let total = |bench: &Bench| bench.vitals(bench.target).map(|(hp, shields)| hp + shields);
    let mut last = total(bench);
    let mut seen = Volley {
        releases: Vec::new(),
        strikes: Vec::new(),
    };
    for tick in 1..=200 {
        let snapshot = bench.world.step(&bundle(tick));
        let released = snapshot
            .combat_events
            .iter()
            .filter(|event| matches!(event, CombatEventVisual::ProjectileVisual { .. }))
            .count();
        seen.releases.extend(std::iter::repeat_n(tick, released));
        let now = total(bench);
        if now < last {
            seen.strikes.push(tick);
        }
        last = now;
        if seen.strikes.len() == strikes {
            return Ok(seen);
        }
    }
    Err(format!(
        "{strikes} strikes within 200 ticks: {:?}",
        seen.strikes
    ))
}

/// Gives a copied attacker `sight` world units of sight, so a target at its full range is seen.
fn seeing(sight: i32) -> impl FnOnce(&mut UnitArchetype) {
    move |copy: &mut UnitArchetype| copy.sight_radius = SimScalar::from_i32(sight)
}

/// [`seeing`], and, given `band` `(yaw, pitch)` in degrees, every banded throw of the copy's
/// weapons narrowed to that one yaw and pitch magnitude (a band whose bounds are equal draws its
/// one magnitude; the side is still drawn), so a test of a banded row may fly a chosen corner.
fn forcing(band: Option<(f64, f64)>, sight: i32) -> impl FnOnce(&mut UnitArchetype) {
    move |copy: &mut UnitArchetype| {
        seeing(sight)(copy);
        let Some((yaw, pitch)) = band else {
            return;
        };
        let point = |angle: f64| AngleBand {
            inner: degrees(angle),
            outer: degrees(angle),
        };
        for weapon in [
            &mut copy.weapon,
            &mut copy.ground_weapon,
            &mut copy.air_weapon,
        ]
        .into_iter()
        .flatten()
        {
            for phase in weapon
                .missile_movers
                .iter_mut()
                .flat_map(|mover| mover.phases.iter_mut())
            {
                if let Some(throw) = phase.throw.as_mut().filter(|throw| throw.is_banded()) {
                    throw.yaw_band = Some(point(yaw));
                    throw.pitch_band = Some(point(pitch));
                }
            }
        }
    }
}

/// M-12: the Viking analogue's two torpedoes, released 4 ticks apart (`PeriodicPeriodArray 0,
/// 0.21`), each land on §2.4's tick after their own release (`VikingFighterMissile`, S3), the
/// release tick counted, and nothing lands on a release tick.
#[test]
fn the_viking_torpedoes_land_after_their_flight() -> TestResult {
    let world = sim_fixtures::world(
        GameMap::new(8, 8, MapCell::default_ground(CliffLevel(0)))?,
        1,
    );
    let viking = viking(&world)?;
    let table = [
        (0.5, 9),
        (2.0, 12),
        (4.0, 14),
        (6.0, 15),
        (8.0, 16),
        (9.0, 17),
    ];
    for (seed, (edge, expected)) in (0x700_u64..).zip(table) {
        let mut bench = shipped_duel(
            seed,
            &viking,
            &viking,
            scalar(12.0),
            scalar(edge),
            seeing(12),
        )?;
        let seen = volley(&mut bench, 2)?;
        let (first, second) = (seen.releases[0], seen.releases[1]);
        assert_eq!(second - first, 4, "edge {edge}: the volley's interval");
        assert_eq!(
            seen.strikes,
            vec![first + expected - 1, second + expected - 1],
            "edge {edge}: each torpedo after its own {expected}-tick flight"
        );
        assert!(
            seen.strikes
                .iter()
                .all(|tick| !seen.releases.contains(tick)),
            "edge {edge}: no strike on a release tick"
        );
    }
    Ok(())
}

/// M-12: `attacker`'s two missiles at an unarmed, held `victim`, at each `(edge, ticks)` of
/// `table` (§2.4), each land `ticks` after their own release, the release tick counted, the
/// second released the weapon's strike interval after the first, and no missile lands on its own
/// release tick.
fn volleys_land_on_the_table(
    seed: u64,
    attacker: &UnitArchetype,
    victim: &UnitArchetype,
    band: Option<(f64, f64)>,
    table: &[(f64, u32)],
) -> TestResult {
    let interval = attacker
        .weapon_against(victim.default_locomotion.mover_type, None)
        .map(|w| u32::from(w.strike_interval_ticks))
        .ok_or("armed against the victim")?;
    for (seed, &(edge, expected)) in (seed..).zip(table) {
        let mut bench = shipped_duel(
            seed,
            attacker,
            victim,
            scalar(12.0),
            scalar(edge),
            forcing(band, 12),
        )?;
        let seen = volley(&mut bench, 2)?;
        let (first, second) = (seen.releases[0], seen.releases[1]);
        assert_eq!(
            second - first,
            interval,
            "{}, edge {edge}: interval",
            attacker.slug
        );
        assert_eq!(
            seen.strikes,
            vec![first + expected - 1, second + expected - 1],
            "{}, edge {edge}: each missile after its own {expected}-tick flight",
            attacker.slug
        );
        assert!(
            seen.strikes[0] > first && seen.strikes[1] > second,
            "{}, edge {edge}: no missile strikes on its own release tick",
            attacker.slug
        );
    }
    Ok(())
}

/// M-12: the Liberator analogue's rockets fly `LiberatorMissile` (S5, S6: thrown at 0.448 for
/// 3, then 0.896; since plan `2026-11-27-missile-throws-and-escorts` package 2b thrown in their
/// band and turned back, S3, here with the band forced to its centre, 70° and 25°: the drawn
/// flights are T-12's) and the Banshee analogue's `BacklashRocketsLMWeapon` (S8: from 0.56
/// accelerating 0.06272 to 2.8), landing on §2.4's ticks.
#[test]
fn the_liberator_and_banshee_rockets_land_after_their_flight() -> TestResult {
    let world = sim_fixtures::world(
        GameMap::new(8, 8, MapCell::default_ground(CliffLevel(0)))?,
        1,
    );
    let liberator = liberator(&world)?;
    let air_victim = viking(&world)?;
    volleys_land_on_the_table(
        0x730,
        &liberator,
        &air_victim,
        Some((70.0, 25.0)),
        &[
            (0.5, 20),
            (1.0, 19),
            (2.0, 17),
            (3.0, 16),
            (4.0, 16),
            (5.0, 16),
        ],
    )?;
    let banshee = banshee(&world)?;
    let ground_victim = missile_archetype(&world)?;
    volleys_land_on_the_table(
        0x740,
        &banshee,
        &ground_victim,
        None,
        &[
            (0.5, 3),
            (1.0, 3),
            (2.0, 5),
            (3.0, 6),
            (4.0, 7),
            (5.0, 8),
            (6.0, 9),
        ],
    )
}

/// M-12: the Missile Turret analogue's missiles fly `LongboltMissileWeapon` (S9, S10: 0.56 until
/// 4 is left to the target, then accelerating 0.6272 to 1.12), landing on §2.4's ticks over its
/// radius 1.125.
#[test]
fn the_missile_turret_missiles_land_after_their_flight() -> TestResult {
    let world = sim_fixtures::world(
        GameMap::new(8, 8, MapCell::default_ground(CliffLevel(0)))?,
        1,
    );
    let turret = missile_turret(&world)?;
    assert_eq!(
        turret.collision_radius,
        scalar(1.125),
        "§2.4's attacker radius"
    );
    let air_victim = viking(&world)?;
    volleys_land_on_the_table(
        0x750,
        &turret,
        &air_victim,
        None,
        &[
            (0.5, 2),
            (1.0, 3),
            (2.0, 4),
            (3.0, 5),
            (4.0, 7),
            (5.0, 8),
            (6.0, 10),
            (7.0, 12),
        ],
    )
}

/// The path left from `state`'s position to its aim point, less the target's `radius`: the
/// quantity a target-relative end reads after each step (D-2).
fn left(state: &ActiveProjectile, radius: SimScalar) -> SimScalar {
    (state.target_pos - state.current_pos).length() - radius
}

/// M-13: the Missile Turret analogue's missile switches to its kill phase on the first tick
/// after whose step at most 4 world units are left, at an air target holding 6 away and at one
/// flying at the Turret from beyond its range (released at most 7 away); the approaching target
/// is struck earlier than a target standing at its release distance would be (the oracle over
/// the shipped phases).
#[test]
fn the_missile_turret_kill_phase_starts_4_from_the_target() -> TestResult {
    let world = sim_fixtures::world(
        GameMap::new(8, 8, MapCell::default_ground(CliffLevel(0)))?,
        1,
    );
    let turret = missile_turret(&world)?;
    let phases = movers_of(turret.air_weapon.as_ref())
        .first()
        .ok_or("the Turret's mover")?
        .phases
        .clone();
    let air_victim = viking(&world)?;
    let within = scalar(4.0);
    for (seed, (edge, approach)) in (0x760_u64..).zip([(6.0, false), (10.0, true)]) {
        let mut bench = shipped_duel(
            seed,
            &turret,
            &air_victim,
            scalar(12.0),
            scalar(edge),
            seeing(12),
        )?;
        let radius = bench.target_radius;
        let turret_at = bench.world.entities[&bench.shooter].position;
        if approach {
            bench
                .world
                .entities
                .get_mut(&bench.target)
                .ok_or("the target exists")?
                .issue_order(UnitOrder::Move { target: turret_at }, false)
                .map_err(|error| format!("{error:?}"))?;
        }
        let mut released_at = None;
        let flight = bench.fly(|bench| {
            let target = bench.world.entities[&bench.target].position;
            released_at = Some((target - turret_at).length() - bench.shooter_radius - radius);
            Ok(())
        })?;
        assert!(
            flight.states.iter().any(|state| state.phase == 1),
            "edge {edge}: the kill phase is reached"
        );
        for (index, state) in flight.states.iter().enumerate() {
            assert_eq!(
                state.phase,
                u8::from(left(state, radius) <= within),
                "edge {edge}, tick {index} of the flight: {:?} left",
                left(state, radius)
            );
        }
        if approach {
            let release = released_at.ok_or("released")?;
            assert!(release <= scalar(7.0), "released within range: {release:?}");
            let (still, _) = oracle(&phases, value(bench.shooter_radius + release));
            let ticks = flight.ticks().ok_or("the approaching target is struck")?;
            assert!(
                ticks < still,
                "approaching from {release:?}: struck after {ticks} ticks, a still target after {still}"
            );
        }
    }
    Ok(())
}

/// M-15: a Viking or Missile Turret analogue's missile whose target dies or cloaks undetected in
/// flight is missed on the last point, its phases running out on the lost target (W-13's rule).
#[test]
fn a_viking_torpedos_lost_target_is_missed_on_the_last_point() -> TestResult {
    let world = sim_fixtures::world(
        GameMap::new(8, 8, MapCell::default_ground(CliffLevel(0)))?,
        1,
    );
    let viking = viking(&world)?;
    let losses: [(&str, Loss); 2] = [("dies", dies), ("cloaks", cloaks)];
    for (seed, (case, loss)) in (0x710_u64..).zip(losses) {
        let bench = shipped_duel(seed, &viking, &viking, scalar(10.0), scalar(6.0), |_| {})?;
        lands_on_the_last_point(bench, loss, &format!("Viking, {case}"))?;
    }
    // The Missile Turret analogue's missile, released 6 away, its target lost while it is still
    // outside its kill phase: the phases run out on the lost target's last point.
    // The Turret analogue detects (as 5.0.14's does), so its copy here does not: a cloaked
    // target is then undetected.
    let turret = missile_turret(&world)?;
    let blind = |copy: &mut UnitArchetype| copy.detection_radius = None;
    for (seed, (case, loss)) in (0x718_u64..).zip(losses) {
        let bench = shipped_duel(seed, &turret, &viking, scalar(10.0), scalar(6.0), blind)?;
        lands_on_the_last_point(bench, loss, &format!("Missile Turret, {case}"))?;
    }
    Ok(())
}

/// M-16: the Viking analogue's next volley follows its period from the release, not from the
/// impact, though each torpedo flies 15 ticks of a 36-tick period (W-14's rule).
#[test]
fn the_viking_cooldown_runs_from_the_release() -> TestResult {
    let world = sim_fixtures::world(
        GameMap::new(8, 8, MapCell::default_ground(CliffLevel(0)))?,
        1,
    );
    let viking = viking(&world)?;
    let weapon = viking.air_weapon.clone().ok_or("armed")?;
    let mut bench = shipped_duel(0x720, &viking, &viking, scalar(10.0), scalar(6.0), |copy| {
        if let Some(weapon) = copy.air_weapon.as_mut() {
            weapon.random_delay_min = SimScalar::ZERO;
            weapon.random_delay_max = SimScalar::ZERO;
        }
    })?;
    let seen = volley(&mut bench, 6)?;
    let interval = u32::from(weapon.strike_interval_ticks);
    let period = u32::from(weapon.period_ticks);
    let r = &seen.releases;
    assert!(r.len() >= 5, "three volleys released: {r:?}");
    assert_eq!(
        (r[1] - r[0], r[2] - r[0], r[3] - r[2], r[4] - r[2]),
        (interval, period, interval, period),
        "volleys one period apart from their releases: {r:?}"
    );
    Ok(())
}

/// M-14 (plan `2026-11-28-missile-movers-b52`): every analogue finder of this file matches
/// exactly one shipped archetype, so a weapon that gains movers never redirects another test.
#[test]
fn every_finder_matches_exactly_one_shipped_archetype() -> TestResult {
    let world = sim_fixtures::world(
        GameMap::new(8, 8, MapCell::default_ground(CliffLevel(0)))?,
        1,
    );
    let found = [
        air_mover_unit(&world)?.slug,
        ground_mover_structure(&world)?.slug,
        bolt_caster(&world)?.slug,
        viking(&world)?.slug,
        liberator(&world)?.slug,
        banshee(&world)?.slug,
        missile_turret(&world)?.slug,
        brood_lord(&world)?.slug,
    ];
    let mut slugs: Vec<&str> = found.iter().map(String::as_str).collect();
    slugs.sort_unstable();
    slugs.dedup();
    assert_eq!(slugs.len(), found.len(), "each finder names its own unit");
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// The Brood Lord analogue's escort missile (plan `2026-11-28-broodlings` B-11, WP2)
// ---------------------------------------------------------------------------------------------

/// The shipped mobile air unit whose ground weapon flies movers and reaches 10 world units: the
/// Brood Lord analogue.
fn brood_lord(world: &SimWorld) -> Result<UnitArchetype, String> {
    one_archetype(world, "the Brood Lord analogue", |arch| {
        arch.default_locomotion.mover_type == MoverType::Air
            && arch.default_locomotion.max_speed > SimScalar::ZERO
            && arch.ground_weapon.as_ref().is_some_and(|w| {
                !w.missile_movers.is_empty() && w.max_range == SimScalar::from_i32(10)
            })
    })
}

/// B-11 (plan `2026-11-28-broodlings` D-2, §2.4): the Brood Lord analogue's missile flies
/// `BroodLordWeaponRight` (S19: thrown from 0.28 accelerating 0.009408 to 0.448 for 3.0 of path,
/// then accelerating 0.06272 to 2.24; since plan `2026-11-27-missile-throws-and-escorts` package 2a
/// thrown along its `ThrowVector`, S5) and lands on the table's tick after its release over its
/// radius 1.0, the release tick counted, at every edge distance of the table.
#[test]
fn the_brood_lord_escorts_land_after_their_flight() -> TestResult {
    let world = sim_fixtures::world(
        GameMap::new(8, 8, MapCell::default_ground(CliffLevel(0)))?,
        1,
    );
    let lord = brood_lord(&world)?;
    assert_eq!(lord.collision_radius, scalar(1.0), "§2.4's attacker radius");
    let victim = missile_archetype(&world)?;
    // Plan `2026-11-27-missile-throws-and-escorts` D-5 (WP2a): thrown along `0.8,-1,0.75`, the
    // escorts pass beside a close target and turn back, so short flights lengthen most.
    let table = [
        (0.5, 13),
        (1.0, 13),
        (2.0, 14),
        (3.0, 15),
        (4.0, 16),
        (5.0, 17),
        (6.0, 19),
        (7.0, 20),
        (8.0, 21),
        (9.0, 22),
        (10.0, 22),
    ];
    for (seed, (edge, expected)) in (0x760_u64..).zip(table) {
        let mut bench = shipped_duel(seed, &lord, &victim, scalar(12.0), scalar(edge), seeing(12))?;
        let seen = volley(&mut bench, 1)?;
        let first = seen.releases[0];
        assert_eq!(
            seen.strikes,
            vec![first + expected - 1],
            "edge {edge}: the escorts after their {expected}-tick flight"
        );
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// Throws and turn rates (plan `2026-11-27-missile-throws-and-escorts` D-1 to D-4, §6.1)
// ---------------------------------------------------------------------------------------------

/// A binary angle of `degrees` (65,536 units per turn), rounded to the nearest unit.
fn degrees(degrees: f64) -> SimAngle {
    let units = (degrees * 65_536.0 / 360.0).round();
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "test angles are in [0, 360)"
    )]
    SimAngle::from_raw(units as u16)
}

/// A throw phase from `speed` (constant) to `Flown(flown)` at `yaw` with horizontal share
/// `horizontal` and the given bands, degrees.
fn throw_phase(
    speed: f64,
    flown: f64,
    yaw: SimAngle,
    horizontal: SimScalar,
    yaw_band: Option<(f64, f64)>,
    pitch_band: Option<(f64, f64)>,
) -> MissilePhase {
    let band = |(inner, outer): (f64, f64)| AngleBand {
        inner: degrees(inner),
        outer: degrees(outer),
    };
    MissilePhase {
        throw: Some(ThrowSpec {
            yaw,
            horizontal,
            yaw_band: yaw_band.map(band),
            pitch_band: pitch_band.map(band),
            rise: SimScalar::ZERO,
            gravity: SimScalar::ZERO,
        }),
        ..phase(Some(speed), 0.0, speed, Some(flown))
    }
}

/// The LUT unit vector of `angle`.
fn unit(angle: SimAngle) -> SimVec2 {
    SimVec2::new(angle.cos(), angle.sin())
}

/// T-2 (D-4): an unbanded throw at 90° with horizontal share 1 against a still target moves the
/// missile perpendicular to the release bearing by exactly its step each throw tick, `travelled`
/// growing by the step; the phase ends at its `Flown`, and the first guided tick re-aims at the
/// target (today's homing step).
#[test]
fn a_throw_flies_its_line_then_the_guidance_re_aims() -> TestResult {
    let phases = vec![
        throw_phase(0.25, 1.0, SimAngle::DEG_90, SimScalar::ONE, None, None),
        phase(None, 0.0, 0.25, None),
    ];
    let mut bench = bench(0x7A1, scalar(4.0), only(phases), |_| {})?;
    let flight = bench.fly(|_| Ok(()))?;
    let source = flight.states[0].source_pos;
    let step = scalar(0.25);
    for (k, state) in flight.states.iter().take(4).enumerate() {
        let ticks = i32::try_from(k + 1)?;
        assert_eq!(
            state.current_pos,
            SimVec2::new(source.x, source.y + step * ticks),
            "throw tick {k}"
        );
        assert_eq!(state.travelled, step * ticks);
        assert_eq!(state.heading, SimAngle::DEG_90);
        assert_eq!(state.frame, SimAngle::ZERO, "the bearing along +x");
    }
    assert_eq!(
        flight.states[3].phase, 1,
        "the throw ended at its Flown 1.0"
    );
    let (before, after) = (&flight.states[3], &flight.states[4]);
    let expected =
        before.current_pos + (before.target_pos - before.current_pos).normalize_or_zero() * step;
    assert_eq!(after.current_pos, expected, "the first guided tick homes");
    assert!(flight.landed.is_some(), "it lands");
    Ok(())
}

/// T-3 (D-4): at an elevation of 60° (horizontal share the LUT cosine of 60°) a throw tick moves
/// `step × cos 60°` in the plane while `travelled` grows by the whole step.
#[test]
fn a_throws_elevation_shortens_its_step_in_the_plane() -> TestResult {
    let share = degrees(60.0).cos();
    let phases = vec![
        throw_phase(0.25, 1.0, SimAngle::DEG_90, share, None, None),
        phase(None, 0.0, 0.25, None),
    ];
    let mut bench = bench(0x7A2, scalar(4.0), only(phases), |_| {})?;
    let flight = bench.fly(|_| Ok(()))?;
    let source = flight.states[0].source_pos;
    let step = scalar(0.25);
    for (k, state) in flight.states.iter().take(4).enumerate() {
        let ticks = i32::try_from(k + 1)?;
        assert_eq!(
            state.current_pos,
            SimVec2::new(source.x, source.y + step * share * ticks)
        );
        assert_eq!(state.travelled, step * ticks, "the whole step is flown");
    }
    Ok(())
}

/// T-4 (D-4): after a sideways throw, a guidance phase with turn rate `r` changes the heading by
/// exactly `r` per tick until it points at the target, then follows the bearing; the instant
/// phase after its `Remaining` end re-aims at once.
#[test]
fn a_turn_limited_guidance_turns_by_its_rate() -> TestResult {
    let rate = degrees(10.0);
    let turning = MissilePhase {
        turn_rate: Some(rate),
        ..phase_within(None, 0.0, 0.25, 1.0)
    };
    let phases = vec![
        throw_phase(0.25, 1.0, SimAngle::DEG_90, SimScalar::ONE, None, None),
        turning,
        phase(None, 0.0, 0.25, None),
    ];
    let mut bench = bench(0x7A3, scalar(6.0), only(phases), |_| {})?;
    let flight = bench.fly(|_| Ok(()))?;
    let mut turned = 0;
    for pair in flight.states.windows(2) {
        let (before, after) = (&pair[0], &pair[1]);
        let bearing = SimAngle::atan2(
            before.target_pos.y - before.current_pos.y,
            before.target_pos.x - before.current_pos.x,
        );
        match after.phase.min(before.phase) {
            1 if before.phase == 1 => {
                let off = before.heading.diff(bearing).unsigned_abs();
                let change = before.heading.diff(after.heading).unsigned_abs();
                if off > rate.raw() {
                    assert_eq!(change, rate.raw(), "a limited turn");
                    turned += 1;
                } else {
                    assert_eq!(after.heading, bearing, "aligned within the rate");
                }
                let step = after.travelled - before.travelled;
                assert_eq!(
                    after.current_pos,
                    before.current_pos + unit(after.heading) * step
                );
            }
            2 if before.phase == 2 => {
                let step = after.travelled - before.travelled;
                let homing = (before.target_pos - before.current_pos).normalize_or_zero() * step;
                assert_eq!(
                    after.current_pos,
                    before.current_pos + homing,
                    "instant after the end"
                );
            }
            _ => {}
        }
    }
    assert!(
        turned >= 3,
        "the heading turned at its rate for several ticks: {turned}"
    );
    assert!(flight.landed.is_some());
    Ok(())
}

/// A bench like [`bench`] with the shooter at the map's centre and the target `edge` away
/// along the shooter's +x axis turned by `quarter` quarter turns counter-clockwise.
fn turned_bench(
    seed: u64,
    edge: SimScalar,
    quarter: i32,
    movers: Vec<MissileMover>,
) -> Result<Bench, Box<dyn std::error::Error>> {
    let mut bench = bench(seed, edge, movers, |_| {})?;
    let centre = SimVec2::from_i32(16, 16);
    let offset = SimVec2::new(
        bench.shooter_radius + bench.target_radius + edge,
        SimScalar::ZERO,
    );
    let turned = (0..quarter).fold(offset, |v, _| SimVec2::new(-v.y, v.x));
    for (id, at) in [(bench.shooter, centre), (bench.target, centre + turned)] {
        bench.world.entities.get_mut(&id).ok_or("spawned")?.position = at;
    }
    Ok(bench)
}

/// T-5 (D-2): turning the whole scene by 90°, 180° and 270° turns every recorded position of a
/// sideways throw, a turn-limited guidance and the homing after it, within LUT rounding: one raw
/// unit per coordinate per tick flown; the landing tick is the same.
#[test]
fn a_turned_scene_turns_the_flight() -> TestResult {
    let phases = vec![
        throw_phase(0.25, 1.0, degrees(60.0), degrees(30.0).cos(), None, None),
        MissilePhase {
            turn_rate: Some(degrees(12.0)),
            ..phase_within(None, 0.0, 0.25, 1.0)
        },
        phase(None, 0.0, 0.25, None),
    ];
    let reference = turned_bench(0x7A4, scalar(5.0), 0, only(phases.clone()))?.fly(|_| Ok(()))?;
    let centre = SimVec2::from_i32(16, 16);
    for quarter in 1..4 {
        let flight =
            turned_bench(0x7A4, scalar(5.0), quarter, only(phases.clone()))?.fly(|_| Ok(()))?;
        assert_eq!(flight.ticks(), reference.ticks(), "quarter {quarter}");
        assert_eq!(flight.states.len(), reference.states.len());
        for (k, (state, base)) in flight.states.iter().zip(&reference.states).enumerate() {
            let offset = base.current_pos - centre;
            let turned = (0..quarter).fold(offset, |v, _| SimVec2::new(-v.y, v.x));
            let expected = centre + turned;
            let slack = i64::try_from(k + 1)?;
            for (got, want) in [
                (state.current_pos.x, expected.x),
                (state.current_pos.y, expected.y),
            ] {
                assert!(
                    (got.raw() - want.raw()).abs() <= slack,
                    "quarter {quarter}, tick {k}: {got:?} against {want:?}"
                );
            }
        }
    }
    Ok(())
}

/// The world generator's word position after the first missile's release.
fn word_after_release(bench: &mut Bench) -> Result<(u128, Option<ActiveProjectile>), String> {
    bench
        .world
        .entities
        .get_mut(&bench.shooter)
        .ok_or("the shooter exists")?
        .issue_order(UnitOrder::attack(bench.target), false)
        .map_err(|error| format!("{error:?}"))?;
    for tick in 1..=80 {
        bench.world.step(&bundle(tick));
        if let Some(missile) = bench.world.projectiles.first() {
            return Ok((bench.world.rng.get_word_pos(), Some(missile.clone())));
        }
    }
    Err("the missile was released within 80 ticks".to_owned())
}

/// T-6 (D-3): a mover with a banded throw draws exactly one word from the world's generator per
/// missile, and nothing else changes the stream; over 256 seeds the drawn yaw's magnitude lies
/// within the band and both sides occur, and the drawn share is the cosine of a pitch within
/// its band; a mover with an unbanded throw draws nothing.
#[test]
fn a_banded_throw_draws_one_word_per_missile() -> TestResult {
    let banded = |yaw: Option<(f64, f64)>, pitch: Option<(f64, f64)>| {
        only(vec![
            throw_phase(0.448, 3.0, SimAngle::ZERO, SimScalar::ONE, yaw, pitch),
            phase(None, 0.0, 0.896, None),
        ])
    };
    let (mut left, mut right) = (0, 0);
    for seed in 0..256_u64 {
        let mut drawing = bench(
            0x7B00 + seed,
            scalar(3.0),
            banded(Some((65.0, 75.0)), Some((5.0, 45.0))),
            |_| {},
        )?;
        let mut plain = bench(0x7B00 + seed, scalar(3.0), banded(None, None), |_| {})?;
        let (drawn_word, missile) = word_after_release(&mut drawing)?;
        let (plain_word, plain_missile) = word_after_release(&mut plain)?;
        assert_eq!(drawn_word, plain_word + 1, "seed {seed}: one word drawn");
        assert_eq!(
            plain_missile.and_then(|m| m.throw_draw),
            None,
            "an unbanded throw draws nothing"
        );
        let draw = missile
            .and_then(|m| m.throw_draw)
            .ok_or("the banded throw drew")?;
        let signed = SimAngle::ZERO.diff(draw.yaw);
        assert!(
            (degrees(65.0).raw()..=degrees(75.0).raw()).contains(&signed.unsigned_abs()),
            "seed {seed}: {signed}"
        );
        if signed > 0 {
            left += 1;
        } else {
            right += 1;
        }
        assert!(draw.horizontal >= degrees(45.0).cos() && draw.horizontal <= degrees(5.0).cos());
    }
    assert!(
        left > 0 && right > 0,
        "both sides over 256 draws: {left} / {right}"
    );
    let mut constant = bench(0x7B00, scalar(3.0), Vec::new(), |_| {})?;
    let mut thrown = bench(0x7B00, scalar(3.0), banded(None, None), |_| {})?;
    assert_eq!(
        word_after_release(&mut constant)?.0,
        word_after_release(&mut thrown)?.0,
        "a mover without a band leaves the generator untouched"
    );
    Ok(())
}

/// T-9 (D-4, on a scratch row with the Liberator analogue's values; package 2b re-runs it on the
/// shipped row): thrown at 0.448 for 3.0 at a yaw of 65° to 75° and a pitch of 5° to 45°, then
/// guided at 0.896 turning 20.12° per tick until 2.0 is left, then instantly: at every edge
/// distance from 0 to 5 in steps of 0.05, with the band forced to each corner and its centre
/// (a band whose bounds are equal draws its one magnitude), the missile lands against a still
/// target before its lifetime; it never circles its target.
#[test]
fn a_turn_limited_throw_never_circles_its_target() -> TestResult {
    let mut worst = 0;
    for (yaw, pitch) in [
        (65.0, 5.0),
        (65.0, 45.0),
        (75.0, 5.0),
        (75.0, 45.0),
        (70.0, 25.0),
    ] {
        let movers = only(vec![
            throw_phase(
                0.448,
                3.0,
                SimAngle::ZERO,
                SimScalar::ONE,
                Some((yaw, yaw)),
                Some((pitch, pitch)),
            ),
            MissilePhase {
                turn_rate: Some(degrees(20.12)),
                ..phase_within(Some(0.896), 0.0, 0.896, 2.0)
            },
            phase(None, 0.0, 0.896, None),
        ]);
        for step in 0..=100_u32 {
            let edge = f64::from(step) * 0.05;
            let mut bench = bench(
                0x7C00 + u64::from(step),
                scalar(edge),
                movers.clone(),
                |_| {},
            )?;
            let lifetime = bench
                .world
                .catalog
                .archetypes()
                .find(|arch| arch.slug == "scratch_mover_shooter")
                .and_then(|arch| arch.ground_weapon.as_ref())
                .map(|w| w.max_projectile_lifetime_ticks)
                .ok_or("the scratch shooter's weapon")?;
            let flight = bench.fly(|_| Ok(()))?;
            let ticks = flight
                .ticks()
                .ok_or_else(|| format!("({yaw}, {pitch}) edge {edge}: it lands"))?;
            assert!(
                ticks < u32::from(lifetime),
                "({yaw}, {pitch}) edge {edge}: {ticks}"
            );
            worst = worst.max(ticks);
        }
    }
    assert!(worst <= 30, "the longest flight is {worst} ticks");
    Ok(())
}

// T-1 BEGIN (this block compiles on the tree before the plan, which recorded its table)

/// FNV-1a over `bytes`, folded into `hash`.
fn fnv(hash: u64, bytes: &[u8]) -> u64 {
    bytes.iter().fold(hash, |h, &b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// The digest of one flight: every recorded position, phase and path flown, then the landing
/// and removal ticks counted from the release.
fn flight_digest(flight: &Flight) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325;
    for state in &flight.states {
        hash = fnv(hash, &state.current_pos.x.raw().to_le_bytes());
        hash = fnv(hash, &state.current_pos.y.raw().to_le_bytes());
        hash = fnv(hash, &[state.phase]);
        hash = fnv(hash, &state.travelled.raw().to_le_bytes());
    }
    let landed = flight
        .landed
        .map_or(u32::MAX, |tick| tick - flight.released);
    hash = fnv(hash, &landed.to_le_bytes());
    fnv(hash, &(flight.gone - flight.released).to_le_bytes())
}

/// Every shipped missile weapon slot T-1 flies (a weapon launching a hangar's members flies no
/// missile): the archetype, the plane its slot strikes, and the weapon.
fn reference_weapons(world: &SimWorld) -> Vec<(UnitArchetype, MoverType, WeaponSpec)> {
    let mut out = Vec::new();
    for arch in world.catalog.archetypes() {
        for plane in [MoverType::Ground, MoverType::Air] {
            if let Some(weapon) = arch.weapon_against(plane, None) {
                if weapon.projectile_speed.is_some() && weapon.magazine_launch.is_none() {
                    out.push((arch.clone(), plane, weapon.clone()));
                }
            }
        }
    }
    out
}

/// A shipped mobile unit of `plane`, as T-1's target: any such unit serves (it is unarmed).
fn reference_victim(world: &SimWorld, plane: MoverType) -> Result<UnitArchetype, String> {
    world
        .catalog
        .archetypes()
        .filter(|arch| {
            arch.default_locomotion.mover_type == plane
                && arch.default_locomotion.max_speed > SimScalar::ZERO
        })
        .min_by_key(|arch| arch.unit_type_id)
        .cloned()
        .ok_or_else(|| format!("a shipped mobile {plane:?} unit"))
}

/// T-1's flights of one weapon slot: still targets at a tenth, a half and nineteen twentieths
/// of the weapon's band, then a target at the half walking across the line of fire; each
/// flight's digest.
fn reference_digests(
    seed: u64,
    attacker: &UnitArchetype,
    plane: MoverType,
    weapon: &WeaponSpec,
) -> Result<Vec<u64>, Box<dyn std::error::Error>> {
    let probe = sim_fixtures::world(
        GameMap::new(8, 8, MapCell::default_ground(CliffLevel(0)))?,
        1,
    );
    let victim = reference_victim(&probe, plane)?;
    let band = weapon.max_range - weapon.min_range;
    let mut digests = Vec::new();
    for (case, share, walks) in [
        (0_u64, 0.1, false),
        (1, 0.5, false),
        (2, 0.95, false),
        (3, 0.5, true),
    ] {
        let edge = weapon.min_range + band * scalar(share);
        let mut bench = shipped_duel(
            seed + case,
            attacker,
            &victim,
            scalar(24.0),
            edge,
            seeing(24),
        )?;
        if walks {
            let at = bench.world.entities[&bench.target].position;
            bench
                .world
                .entities
                .get_mut(&bench.target)
                .ok_or("spawned")?
                .issue_order(
                    UnitOrder::Move {
                        target: SimVec2::new(at.x, at.y + SimScalar::from_i32(12)),
                    },
                    false,
                )
                .map_err(|error| format!("{error:?}"))?;
        }
        let flight = bench.fly(|_| Ok(()))?;
        digests.push(flight_digest(&flight));
    }
    Ok(digests)
}

// T-1 END

/// T-1's reference: each shipped missile weapon slot's flight digests as recorded on the tree
/// before plan `2026-11-27-missile-throws-and-escorts` (`46876ba8`, checksum schema 62), keyed by
/// archetype slug and plane, as the shipped-values tables are. A missile weapon shipped after
/// that tree joins with the digests of the tree that ships it (the Thor analogue's Explosive
/// Payload, plan `2026-12-09-permanent-cloak-and-thor-modes` WP3, `46936795`).
const T1_REFERENCE: &[(&str, MoverType, [u64; 4])] = &[
    // Recorded at the Battlecruiser analogue's addition (plan
    // `2026-12-15-hellbat-archon-battlecruiser` D-6): its batteries fly MissileDefault's 1.05.
    (
        "star_dreadnought",
        MoverType::Ground,
        [
            0x6b9a_1f31_45e6_a8c3,
            0xfc64_5af3_f63b_8109,
            0x5d31_e745_e17c_bf70,
            0x2904_6a6a_0e4e_89e0,
        ],
    ),
    (
        "star_dreadnought",
        MoverType::Air,
        [
            0x6b9a_1f31_45e6_a8c3,
            0xfc64_5af3_f63b_8109,
            0x5d31_e745_e17c_bf70,
            0x9c70_eb9f_115f_c74f,
        ],
    ),
    (
        "rhino_beetle",
        MoverType::Ground,
        [
            0xa8c7_f832_281a_39c5,
            0x023b_66f2_17bf_0be4,
            0xfc64_5af3_f63b_8109,
            0x0686_e282_7291_9775,
        ],
    ),
    (
        "flying_saucer",
        MoverType::Air,
        [
            0x8c1f_0748_9e84_990e,
            0x4cb1_42ab_9d6f_0c98,
            0xd3bc_d4ee_f786_9ebc,
            0x8025_154b_5f4a_b198,
        ],
    ),
    (
        "tesla_sentinel_dome",
        MoverType::Ground,
        [
            0xb434_ff1b_4963_da3b,
            0x1fac_86ec_4df5_a7c6,
            0x23c4_7042_6807_6255,
            0xf025_72d2_9463_8405,
        ],
    ),
    (
        "tesla_sentinel_dome",
        MoverType::Air,
        [
            0xb434_ff1b_4963_da3b,
            0x1fac_86ec_4df5_a7c6,
            0x23c4_7042_6807_6255,
            0x98f3_e194_c855_3efd,
        ],
    ),
    (
        "shock_golem",
        MoverType::Ground,
        [
            0xd6f1_13fe_a9ea_eab3,
            0xe3de_0aac_379f_19e9,
            0x2521_c565_5627_7c29,
            0x8b3c_1b63_5675_fe0a,
        ],
    ),
    (
        "vector_interceptor",
        MoverType::Air,
        [
            0x4b98_adb8_7bbe_a37b,
            0xf311_73d4_d961_2d41,
            0x828a_a0bb_7760_86b3,
            0x46af_81ff_abf7_e50f,
        ],
    ),
    (
        "sky_bastion",
        MoverType::Air,
        [
            0x3029_85ea_2322_18c7,
            0x15f1_3d22_6135_3b7f,
            0x502f_4245_b072_f2a1,
            0xe65d_96f0_6156_8b3c,
        ],
    ),
    (
        "cloak_gunship",
        MoverType::Ground,
        [
            0xe54f_e582_2d62_c131,
            0x5eac_71ae_fe42_450a,
            0x81cc_a3fa_aa45_c8ba,
            0xd608_b1cf_dcc4_304e,
        ],
    ),
    (
        "warp_strider",
        MoverType::Ground,
        [
            0x6b9a_1f31_45e6_a8c3,
            0x2977_8a3d_ac39_789a,
            0x5d31_e745_e17c_bf70,
            0xa483_ba63_1ffe_1df2,
        ],
    ),
    (
        "warp_strider",
        MoverType::Air,
        [
            0x6b9a_1f31_45e6_a8c3,
            0x2977_8a3d_ac39_789a,
            0x5d31_e745_e17c_bf70,
            0xea5e_9a1f_a81c_2133,
        ],
    ),
    (
        "astral_vagrant",
        MoverType::Ground,
        [
            0xa8c7_f832_281a_39c5,
            0x023b_66f2_17bf_0be4,
            0xfc64_5af3_f63b_8109,
            0x0686_e282_7291_9775,
        ],
    ),
    (
        "cerebral_elder",
        MoverType::Ground,
        [
            0xa8c7_f832_281a_39c5,
            0x2977_8a3d_ac39_789a,
            0xa740_0198_1b55_e69d,
            0xda80_2bd7_10b6_da4f,
        ],
    ),
    (
        "mortar_stag",
        MoverType::Ground,
        [
            0x6b9a_1f31_45e6_a8c3,
            0x2977_8a3d_ac39_789a,
            0x5d31_e745_e17c_bf70,
            0x9c53_8715_4096_c9af,
        ],
    ),
    (
        "thorn_viper",
        MoverType::Ground,
        [
            0xa8c7_f832_281a_39c5,
            0x1804_a353_02cd_feb9,
            0x7115_cad3_9cdf_5fe7,
            0x82ef_f0f8_d9dd_6137,
        ],
    ),
    (
        "thorn_viper",
        MoverType::Air,
        [
            0xa8c7_f832_281a_39c5,
            0x1804_a353_02cd_feb9,
            0x7115_cad3_9cdf_5fe7,
            0x2966_6dd2_d904_e765,
        ],
    ),
    (
        "sonic_bat",
        MoverType::Ground,
        [
            0xa8c7_f832_281a_39c5,
            0x6b9a_1f31_45e6_a8c3,
            0x2977_8a3d_ac39_789a,
            0x95ff_5e2d_df2b_6d20,
        ],
    ),
    (
        "sonic_bat",
        MoverType::Air,
        [
            0xa8c7_f832_281a_39c5,
            0x6b9a_1f31_45e6_a8c3,
            0x2977_8a3d_ac39_789a,
            0xf367_8824_6851_a527,
        ],
    ),
    (
        "sky_leviathan",
        MoverType::Air,
        [
            0x6b9a_1f31_45e6_a8c3,
            0x2977_8a3d_ac39_789a,
            0x5d31_e745_e17c_bf70,
            0x0ec6_dc4f_d71c_c99d,
        ],
    ),
    (
        "spore_matriarch",
        MoverType::Ground,
        [
            0x2cb1_8ed4_75b8_884d,
            0xc04f_4212_5012_ad38,
            0x0000_d063_bbff_4f14,
            0x6a7a_9351_3396_3226,
        ],
    ),
    (
        "hive_matron",
        MoverType::Ground,
        [
            0xa8c7_f832_281a_39c5,
            0x1804_a353_02cd_feb9,
            0x7115_cad3_9cdf_5fe7,
            0xc4e3_fe86_9da4_7e1d,
        ],
    ),
    (
        "hive_matron",
        MoverType::Air,
        [
            0xa8c7_f832_281a_39c5,
            0x1804_a353_02cd_feb9,
            0xb056_67f2_7a4b_1e6d,
            0x2a3f_bcfe_232a_7723,
        ],
    ),
    (
        "flak_array_dome",
        MoverType::Air,
        [
            0xb1ea_b934_20cd_7611,
            0x81be_cb86_31e1_b24a,
            0xa22c_8a73_29e3_0da9,
            0xd0a5_44ae_e9ea_28cc,
        ],
    ),
    (
        "thorn_lasher_dome",
        MoverType::Ground,
        [
            0x0a94_06b5_bd10_4da7,
            0x3b10_3e80_eb04_d2fe,
            0x727d_b5b5_d5d0_09f1,
            0x69bc_2a12_a328_2c9b,
        ],
    ),
    (
        "spore_spire_dome",
        MoverType::Air,
        [
            0x6b9a_1f31_45e6_a8c3,
            0xfc64_5af3_f63b_8109,
            0x52a9_b4c2_756f_4824,
            0x62fd_a8a1_27bf_bdaa,
        ],
    ),
    (
        "colossus_mech",
        MoverType::Air,
        [
            0xd6f1_13fe_a9ea_eab3,
            0x2521_c565_5627_7c29,
            0xf080_b839_3949_19a9,
            0xa776_167e_5639_f999,
        ],
    ),
];

/// T-1 (plan `2026-11-27-missile-throws-and-escorts` D-4, invariant 5 of `missile_flight`): every
/// shipped missile weapon whose movers have neither a throw nor a turn rate, and every constant
/// missile, flies exactly as before the plan: its positions, phases, paths flown and landing and
/// removal ticks, at three release distances against a still target and one against a target
/// walking across, digest to the reference table recorded on the tree before it.
#[test]
fn a_missile_without_throws_or_turns_flies_as_before_the_plan() -> TestResult {
    let world = sim_fixtures::world(
        GameMap::new(8, 8, MapCell::default_ground(CliffLevel(0)))?,
        1,
    );
    let mut checked = 0;
    for (arch, plane, weapon) in reference_weapons(&world) {
        // The table records authored rows; a derived twin flies its source's missile
        // (`coven_catalog_tests.rs`).
        if world.catalog.factions().is_derived(arch.faction) {
            continue;
        }
        let steers = weapon
            .missile_movers
            .iter()
            .flat_map(|mover| &mover.phases)
            .any(|phase| phase.throw.is_some() || phase.turn_rate.is_some());
        if steers {
            continue;
        }
        let recorded = T1_REFERENCE
            .iter()
            .find(|(slug, p, _)| *slug == arch.slug && *p == plane)
            .ok_or_else(|| format!("{} {plane:?} is in the reference table", arch.slug))?;
        assert_eq!(
            reference_digests(0x7D00, &arch, plane, &weapon)?,
            recorded.2.to_vec(),
            "{} {plane:?}",
            arch.slug
        );
        checked += 1;
    }
    // Six slots steer since packages 2a and 2b: the Phoenix, Viking, Spine Crawler and Liberator
    // analogues' and both of the Brood Lord analogue's (their recorded rows stay as the record).
    assert!(
        checked >= T1_REFERENCE.len() - 6,
        "every row without a throw was flown: {checked}"
    );
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// The four unbanded throws (plan `2026-11-27-missile-throws-and-escorts` D-5, WP2a, T-12, T-13)
// ---------------------------------------------------------------------------------------------

/// One phase for [`throw_oracle`]: start speed, acceleration and top speed (world units per tick
/// and per tick squared), end (`true` for a path flown, `false` for a path left, and its value),
/// throw (`ThrowVector` as `(x, y, z)`), and turn rate (degrees per tick).
type ThrowOraclePhase = (
    Option<f64>,
    f64,
    f64,
    Option<(bool, f64)>,
    Option<(f64, f64, f64)>,
    Option<f64>,
);

/// The planning script of plan `2026-11-27-missile-throws-and-escorts` §2.4 (`flight.py`)
/// ported to `f64`: the tick on which a missile flying `phases` lands on a target standing still
/// `centre` world units away along +x whose surface lies `radius` short of it. A throw flies
/// its vector's yaw from the bearing (zero) at the cosine of its elevation; a guidance phase
/// re-aims every tick, or turns at most its rate; ends are checked at the release and after each
/// step, a throw's heading set on entering it. `None` if it does not land within 400 ticks.
fn throw_oracle(phases: &[ThrowOraclePhase], centre: f64, radius: f64) -> Option<u32> {
    let (tx, ty) = (centre, 0.0_f64);
    let (mut px, mut py) = (0.0_f64, 0.0_f64);
    let mut index = 0;
    let mut speed = phases[0].0.unwrap_or(0.0);
    let mut travelled = 0.0;
    let line = |phase: &ThrowOraclePhase| {
        phase.4.map(|(x, y, z)| {
            let yaw = x.atan2(-y);
            let share = z.atan2(x.hypot(y)).cos();
            (yaw, share)
        })
    };
    let mut heading = line(&phases[0]).map_or(0.0, |(yaw, _)| yaw);
    let enter = |index: &mut usize,
                 speed: &mut f64,
                 heading: &mut f64,
                 travelled: f64,
                 px: f64,
                 py: f64| {
        while *index + 1 < phases.len() {
            let Some((flown, end)) = phases[*index].3 else {
                return;
            };
            let left = (tx - px).hypot(ty - py) - radius;
            if !(if flown { travelled >= end } else { left <= end }) {
                return;
            }
            *index += 1;
            if let Some(start) = phases[*index].0 {
                *speed = start;
            }
            if let Some((yaw, _)) = line(&phases[*index]) {
                *heading = yaw;
            }
        }
    };
    enter(&mut index, &mut speed, &mut heading, travelled, px, py);
    for tick in 1..=400 {
        let phase = &phases[index];
        let next = (speed + phase.1).min(phase.2);
        let step = f64::midpoint(speed, next);
        if (tx - px).hypot(ty - py) <= step + radius {
            return Some(tick);
        }
        if let Some((_, share)) = line(phase) {
            px += heading.cos() * step * share;
            py += heading.sin() * step * share;
        } else {
            let bearing = (ty - py).atan2(tx - px);
            match phase.5 {
                None => heading = bearing,
                Some(rate) => {
                    let off = (bearing - heading + std::f64::consts::PI)
                        .rem_euclid(std::f64::consts::TAU)
                        - std::f64::consts::PI;
                    heading += off.clamp(-rate.to_radians(), rate.to_radians());
                }
            }
            px += heading.cos() * step;
            py += heading.sin() * step;
        }
        travelled += step;
        speed = next;
        enter(&mut index, &mut speed, &mut heading, travelled, px, py);
    }
    None
}

/// The oracle phases of the Phoenix analogue's thrown band (D-5, S1).
const PHOENIX_THROWN: [ThrowOraclePhase; 3] = [
    (
        Some(0.336),
        0.0,
        0.336,
        Some((true, 0.625)),
        Some((1.75, -1.25, -0.7)),
        None,
    ),
    (
        None,
        0.0,
        0.336,
        Some((true, 1.25)),
        Some((-0.75, -1.25, 0.2)),
        None,
    ),
    (None, 0.18816, 2.24, None, None, None),
];

/// The oracle phases of the Viking analogue's torpedo (D-5, S2).
const VIKING_THROWN: [ThrowOraclePhase; 2] = [
    (
        Some(0.112),
        0.0,
        0.112,
        Some((true, 0.6875)),
        Some((0.0, -1.0, 0.0)),
        None,
    ),
    (Some(0.112), 0.175_616, 1.568, None, None, None),
];

/// The oracle phases of the Spine Crawler analogue's short band (D-5, S4).
const SPINE_THROWN: [ThrowOraclePhase; 2] = [
    (
        Some(0.056),
        0.031_36,
        1.12,
        Some((true, 0.3)),
        Some((0.0, -1.0, 0.6)),
        None,
    ),
    (None, 0.439_04, 11.2, None, None, Some(10.08)),
];

/// The oracle phases of the Brood Lord analogue's escort (D-5, S5).
const BROOD_THROWN: [ThrowOraclePhase; 2] = [
    (
        Some(0.28),
        0.009_408,
        0.448,
        Some((true, 3.0)),
        Some((0.8, -1.0, 0.75)),
        None,
    ),
    (None, 0.062_72, 2.24, None, None, None),
];

/// T-12 (D-5): each of the four unbanded throw rows, stepped against a still unarmed target at
/// the edge distances of §2.4 inside its thrown band, lands on the tick the `f64` oracle of
/// §2.4's script gives over the same radii (exactly, at every edge measured), and on the pinned
/// tick of its row's table elsewhere in this file.
#[test]
fn each_unbanded_throw_row_lands_on_the_oracles_tick() -> TestResult {
    let world = sim_fixtures::world(
        GameMap::new(8, 8, MapCell::default_ground(CliffLevel(0)))?,
        1,
    );
    let phoenix = air_mover_unit(&world)?;
    let viking = viking(&world)?;
    let spine = ground_mover_structure(&world)?;
    let lord = brood_lord(&world)?;
    let ground = missile_archetype(&world)?;
    let rows: [(&UnitArchetype, &UnitArchetype, &[ThrowOraclePhase], &[f64]); 4] = [
        (&phoenix, &phoenix, &PHOENIX_THROWN, &[2.0, 3.0, 4.0, 5.0]),
        (
            &viking,
            &viking,
            &VIKING_THROWN,
            &[0.5, 2.0, 4.0, 6.0, 8.0, 9.0],
        ),
        (&spine, &ground, &SPINE_THROWN, &[0.5, 1.0, 2.0, 3.0]),
        (
            &lord,
            &ground,
            &BROOD_THROWN,
            &[0.5, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0],
        ),
    ];
    let real = |x: SimScalar| value(x);
    for (seed, (attacker, victim, phases, edges)) in (0x900_u64..).zip(rows) {
        let mover = attacker
            .weapon_against(victim.default_locomotion.mover_type, None)
            .and_then(|w| {
                w.missile_movers
                    .iter()
                    .find(|mover| mover.phases.iter().any(|p| p.throw.is_some()))
            })
            .ok_or("the row's weapon has a thrown band")?;
        assert!(
            mover
                .phases
                .iter()
                .all(|p| p.throw.is_none_or(|t| !t.is_banded())),
            "{}: an unbanded throw",
            attacker.slug
        );
        for (case, &edge) in (0_u64..).zip(edges) {
            let mut bench = shipped_duel(
                seed * 64 + case,
                attacker,
                victim,
                scalar(12.0),
                scalar(edge),
                seeing(12),
            )?;
            let flight = bench.fly(|_| Ok(()))?;
            let centre = real(attacker.collision_radius) + real(victim.collision_radius) + edge;
            assert_eq!(
                flight.ticks(),
                throw_oracle(phases, centre, real(victim.collision_radius)),
                "{} at edge {edge}",
                attacker.slug
            );
        }
    }
    Ok(())
}

/// T-13 (D-2, D-4): against a target walking perpendicular to the line of fire at its top speed,
/// the Viking analogue's torpedo drops along the release's bearing for its 0.6875 of path (each
/// throw tick on that line, whatever the target does), then homes on the target and lands.
#[test]
fn the_viking_torpedo_drops_along_the_release_bearing_then_homes() -> TestResult {
    let world = sim_fixtures::world(
        GameMap::new(8, 8, MapCell::default_ground(CliffLevel(0)))?,
        1,
    );
    let viking = viking(&world)?;
    let mut bench = shipped_duel(
        0x930,
        &viking,
        &viking,
        scalar(12.0),
        scalar(4.0),
        seeing(12),
    )?;
    let at = bench.world.entities[&bench.target].position;
    bench
        .world
        .entities
        .get_mut(&bench.target)
        .ok_or("spawned")?
        .issue_order(
            UnitOrder::Move {
                target: SimVec2::new(at.x, at.y + SimScalar::from_i32(14)),
            },
            false,
        )
        .map_err(|error| format!("{error:?}"))?;
    let flight = bench.fly(|_| Ok(()))?;
    let first = flight.states.first().ok_or("the torpedo flew a tick")?;
    let line = unit(first.frame);
    let mut dropped = 0;
    let mut homed = 0;
    for pair in flight.states.windows(2) {
        let (before, after) = (&pair[0], &pair[1]);
        let step = after.travelled - before.travelled;
        if before.phase == 0 {
            assert_eq!(
                after.current_pos,
                before.current_pos + line * step,
                "on the release's line"
            );
            dropped += 1;
        } else {
            // The aim point is refreshed to where the target walked before the step.
            let homing = (after.target_pos - before.current_pos).normalize_or_zero() * step;
            assert_eq!(after.current_pos, before.current_pos + homing, "homing");
            homed += 1;
        }
    }
    let last = flight.states.last().ok_or("flew")?;
    assert!(
        last.target_pos.y > first.target_pos.y,
        "the target walked across"
    );
    assert!(
        dropped >= 4 && homed >= 3,
        "dropped {dropped}, homed {homed}"
    );
    assert!(flight.landed.is_some(), "it lands on the walking target");
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// The Liberator analogue (plan `2026-11-27-missile-throws-and-escorts` D-5, WP2b, T-9, T-12)
// ---------------------------------------------------------------------------------------------

/// The oracle phases of the Liberator analogue's missile (D-5, S3) thrown at a yaw of `yaw`
/// degrees from the bearing with a horizontal share `horizontal`: its `ThrowVector` `0,-1,0`
/// turned by the drawn yaw and lifted to the drawn pitch, so the oracle's `atan2(x, −y)` is the
/// yaw and the cosine of its elevation the share; then guidance at 0.896 turning 20.12° per tick
/// until 2.0 is left, then instant guidance carrying the speed.
fn liberator_thrown(yaw: f64, horizontal: f64) -> [ThrowOraclePhase; 3] {
    let yaw = yaw.to_radians();
    let vector = (
        yaw.sin() * horizontal,
        -yaw.cos() * horizontal,
        (1.0 - horizontal * horizontal).sqrt(),
    );
    [
        (
            Some(0.448),
            0.0,
            0.448,
            Some((true, 3.0)),
            Some(vector),
            None,
        ),
        (
            Some(0.896),
            0.0,
            0.896,
            Some((false, 2.0)),
            None,
            Some(20.12),
        ),
        (None, 0.0, 0.896, None, None, None),
    ]
}

/// The band corners and centre of §2.4 and T-9, `(yaw, pitch)` in degrees.
const LIBERATOR_CORNERS: [(f64, f64); 5] = [
    (65.0, 5.0),
    (65.0, 45.0),
    (75.0, 5.0),
    (75.0, 45.0),
    (70.0, 25.0),
];

/// The shipped Liberator analogue's mover that draws its throw: exactly one, banded in yaw and
/// pitch (S3).
fn liberator_banded_mover(liberator: &UnitArchetype) -> Result<MissileMover, String> {
    let movers: Vec<&MissileMover> = movers_of(liberator.air_weapon.as_ref())
        .iter()
        .filter(|mover| {
            mover.phases.iter().any(|phase| {
                phase
                    .throw
                    .is_some_and(|t| t.yaw_band.is_some() && t.pitch_band.is_some())
            })
        })
        .collect();
    match movers.as_slice() {
        [one] => Ok((*one).clone()),
        other => Err(format!(
            "the Liberator analogue has one mover banded in yaw and pitch, found {}",
            other.len()
        )),
    }
}

/// The drawn yaw's magnitude, degrees, and the drawn horizontal share of a flight's missile.
fn drawn(flight: &Flight) -> Result<(f64, f64), String> {
    let draw = flight
        .states
        .first()
        .and_then(|state| state.throw_draw)
        .ok_or("the Liberator analogue's missile drew its throw")?;
    let magnitude = f64::from(SimAngle::ZERO.diff(draw.yaw).unsigned_abs()) * 360.0 / 65_536.0;
    Ok((magnitude, value(draw.horizontal)))
}

/// T-12 (D-5, S3, §2.4): the shipped Liberator analogue's missile, its band forced to each corner
/// and the centre, lands against a still air target at §2.4's edge distances on the tick the `f64`
/// oracle of §2.4's script gives for that yaw and pitch, over the same radii; and with the band
/// left to the world's draw, over 24 seeds, each missile lands on the oracle's tick for the yaw
/// and share it drew, within the band (the fixed-point preview of §7.1, recorded in the
/// evidence).
#[test]
fn the_liberator_row_lands_on_the_oracles_tick_for_its_draw() -> TestResult {
    let world = sim_fixtures::world(
        GameMap::new(8, 8, MapCell::default_ground(CliffLevel(0)))?,
        1,
    );
    let liberator = liberator(&world)?;
    let victim = viking(&world)?;
    liberator_banded_mover(&liberator)?;
    let real = |x: SimScalar| value(x);
    let centre =
        |edge: f64| real(liberator.collision_radius) + real(victim.collision_radius) + edge;
    let radius = real(victim.collision_radius);
    let edges = [0.5, 1.0, 2.0, 3.0, 4.0, 5.0];
    for (corner, (yaw, pitch)) in (0_u64..).zip(LIBERATOR_CORNERS) {
        for (case, &edge) in (0_u64..).zip(&edges) {
            let mut bench = shipped_duel(
                0xA00 + corner * 16 + case,
                &liberator,
                &victim,
                scalar(12.0),
                scalar(edge),
                forcing(Some((yaw, pitch)), 12),
            )?;
            let flight = bench.fly(|_| Ok(()))?;
            let share = value(degrees(pitch).cos());
            assert_eq!(
                flight.ticks(),
                throw_oracle(&liberator_thrown(yaw, share), centre(edge), radius),
                "({yaw}, {pitch}) at edge {edge}"
            );
        }
    }
    for seed in 0..24_u64 {
        let edge = edges[usize::try_from(seed)? % edges.len()];
        // One missile per release: the volley's second missile draws its own direction and
        // may land first, so the first missile's landing is the first strike only alone.
        let mut bench = shipped_duel(
            0xB00 + seed,
            &liberator,
            &victim,
            scalar(12.0),
            scalar(edge),
            |copy: &mut UnitArchetype| {
                seeing(12)(copy);
                for weapon in [&mut copy.weapon, &mut copy.air_weapon]
                    .into_iter()
                    .flatten()
                {
                    weapon.attacks_count = 1;
                }
            },
        )?;
        let flight = bench.fly(|_| Ok(()))?;
        let (yaw, share) = drawn(&flight)?;
        assert!(
            (64.99..=74.995).contains(&yaw)
                && share >= value(degrees(45.1).cos())
                && share <= value(degrees(4.9).cos()),
            "seed {seed}: drew {yaw}° at share {share}"
        );
        assert_eq!(
            flight.ticks(),
            throw_oracle(&liberator_thrown(yaw, share), centre(edge), radius),
            "seed {seed}: drew {yaw}° at share {share}, edge {edge}"
        );
    }
    Ok(())
}

/// T-9 (D-4) on the shipped row: the Liberator analogue's missile, its band forced to each corner
/// and the centre, released at every edge distance from 0 to its weapon's range in steps of
/// 0.05 at a still air target, lands before its lifetime; it never circles its target.
#[test]
fn the_liberator_row_never_circles_its_target() -> TestResult {
    let world = sim_fixtures::world(
        GameMap::new(8, 8, MapCell::default_ground(CliffLevel(0)))?,
        1,
    );
    let liberator = liberator(&world)?;
    let victim = viking(&world)?;
    liberator_banded_mover(&liberator)?;
    let weapon = liberator
        .weapon_against(victim.default_locomotion.mover_type, None)
        .ok_or("the Liberator analogue strikes air")?;
    let (range, lifetime) = (
        value(weapon.max_range),
        weapon.max_projectile_lifetime_ticks,
    );
    let mut worst = 0;
    let mut flights = 0;
    for (corner, (yaw, pitch)) in (0_u64..).zip(LIBERATOR_CORNERS) {
        for step in 0_u32.. {
            let edge = f64::from(step) * 0.05;
            if edge > range + 1e-9 {
                break;
            }
            let mut bench = shipped_duel(
                0xC000 + corner * 256 + u64::from(step),
                &liberator,
                &victim,
                scalar(12.0),
                scalar(edge),
                forcing(Some((yaw, pitch)), 12),
            )?;
            let flight = bench.fly(|_| Ok(()))?;
            let ticks = flight
                .ticks()
                .ok_or_else(|| format!("({yaw}, {pitch}) edge {edge}: it lands"))?;
            assert!(
                ticks < u32::from(lifetime),
                "({yaw}, {pitch}) edge {edge}: {ticks} of {lifetime}"
            );
            worst = worst.max(ticks);
            flights += 1;
        }
    }
    assert_eq!(
        flights,
        5 * 101,
        "every corner at every edge to the range 5"
    );
    assert!(worst <= 30, "the longest flight is {worst} ticks");
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// The throw drawn (plan `2026-11-27-missile-throws-and-escorts` D-6, WP3, T-14's event side)
// ---------------------------------------------------------------------------------------------

/// Orders `bench`'s shooter to attack and returns the first missile event it publishes.
fn first_missile_event(bench: &mut Bench) -> Result<CombatEventVisual, String> {
    bench
        .world
        .entities
        .get_mut(&bench.shooter)
        .ok_or("the shooter exists")?
        .issue_order(UnitOrder::attack(bench.target), false)
        .map_err(|error| format!("{error:?}"))?;
    for tick in 1..=80 {
        let snapshot = bench.world.step(&bundle(tick));
        if let Some(event) = snapshot
            .combat_events
            .iter()
            .find(|event| matches!(event, CombatEventVisual::ProjectileVisual { .. }))
        {
            return Ok(event.clone());
        }
    }
    Err("a missile was released within 80 ticks".to_owned())
}

/// T-14's event side (D-6): the Brood Lord analogue's escort event carries a `bend` where its
/// predicted throw ends: from the event's start, its `ThrowVector` `0.8,-1,0.75`'s yaw (38.66°
/// counter-clockwise of the line of fire) at the horizontal share of the path its throw flies
/// (accelerating from 0.28 by 0.009408 to 0.448 until 3.0 is flown), and above the start by
/// that path's rise less its fall under `Gravity 5` (0.01568 per tick squared), all from an
/// `f64` oracle within 0.002 (the event is `f32`); the missiles of movers without a throw and
/// constant missiles publish none.
#[test]
fn a_thrown_missiles_event_bends_where_its_throw_ends() -> TestResult {
    let world = sim_fixtures::world(
        GameMap::new(8, 8, MapCell::default_ground(CliffLevel(0)))?,
        1,
    );
    let lord = brood_lord(&world)?;
    let ground = missile_archetype(&world)?;
    let mut bench = shipped_duel(0xD00, &lord, &ground, scalar(12.0), scalar(8.0), seeing(12))?;
    let CombatEventVisual::ProjectileVisual { pos, vel, bend, .. } =
        first_missile_event(&mut bench)?
    else {
        return Err("a missile event".into());
    };
    let bend = bend.ok_or("the escort's throw ends before it lands")?;
    let (mut speed, mut flown, mut ticks) = (0.28_f64, 0.0_f64, 0_u32);
    while flown < 3.0 {
        let next = (speed + 0.009_408).min(0.448);
        flown += f64::midpoint(speed, next);
        speed = next;
        ticks += 1;
    }
    let elevation = 0.75_f64.atan2(0.8_f64.hypot(1.0));
    let yaw = 0.8_f64.atan2(1.0);
    let plane = flown * elevation.cos();
    let fall = 0.015_68 * f64::from(ticks * (ticks + 1) / 2);
    let height = (flown * elevation.sin() - fall).max(0.0);
    let along = f64::from(vel[0]).hypot(f64::from(vel[1]));
    let (dx, dy) = (f64::from(vel[0]) / along, f64::from(vel[1]) / along);
    let expected = [
        f64::from(pos[0]) + plane * (yaw.cos() * dx - yaw.sin() * dy),
        f64::from(pos[1]) + plane * (yaw.cos() * dy + yaw.sin() * dx),
        f64::from(pos[2]) + height,
    ];
    for (axis, (got, want)) in bend.iter().zip(expected).enumerate() {
        assert!(
            (f64::from(*got) - want).abs() < 0.002,
            "axis {axis}: {bend:?} against {expected:?}"
        );
    }
    assert!(height > 0.5, "the escort is thrown up: {height}");
    let banshee = banshee(&world)?;
    let mut rockets = shipped_duel(
        0xD01,
        &banshee,
        &ground,
        scalar(12.0),
        scalar(3.0),
        seeing(12),
    )?;
    let constant = missile_archetype(&world)?;
    let mut bolts = shipped_duel(
        0xD02,
        &constant,
        &ground,
        scalar(12.0),
        scalar(3.0),
        seeing(12),
    )?;
    for bench in [&mut rockets, &mut bolts] {
        let CombatEventVisual::ProjectileVisual { bend, .. } = first_missile_event(bench)? else {
            return Err("a missile event".into());
        };
        assert_eq!(bend, None, "no throw, no bend");
    }
    Ok(())
}
