//! Behavioural tests for how a caster stops to cast (plan `2026-12-07-ability-no-deceleration`,
//! B-283).
//!
//! # Responsibility
//! Pins the rules of plan §2.2, `StarCraft` II 5.0.14's `Flags NoDeceleration` and
//! `Flags AllowMovement` of a `CAbilEffect` ability. A caster with a finite deceleration walking
//! to a targeted cast brakes into its cast reach unless the ability stops it without deceleration
//! (P-1, P-2). On the tick the range check passes, a `NoDeceleration` ability halts it at once;
//! otherwise an `AllowMovement` ability casts while it glides on, and an ability with neither flag
//! keeps its order, pays nothing and casts once the caster is at rest (P-2, P-3, P-6). Both flags
//! together are `NoDeceleration` alone (P-4); a caster whose deceleration is instant is unchanged
//! by either flag (P-5). The shipped Viper analogue casts exactly as on the base `824a7b49` (P-10),
//! with Blinding Cloud's rows restated for its reach 12 (B-305).
//! Every world is replayed under the movement order rotations 0, 1 and 7 and must give one
//! checksum (P-12).
//!
//! # How it fits
//! The tests drive the public world API (`SimWorld::step`, player commands) on a flat map of the
//! shipped catalog with a scratch spell table, and read each caster's own motion
//! (`Entity::own_velocity`), position, energy and front order between ticks.
//!
//! # Invariants
//! Casters are scratch archetypes cloned from the first shipped air and ground movers, given the
//! values each test needs, never a shipped identity (charter C5), except P-10, which pins the
//! shipped Viper analogue by slug. Speeds are world units per tick, rates world units per tick per
//! tick, and ticks are the 0-based index of the step after which a state holds.

#![allow(clippy::expect_used, clippy::too_many_lines)]

#[path = "support/effect_world.rs"]
mod support;

use sim_core::catalog::UnitArchetype;
use sim_core::SimWorld;
use sim_types::{
    AbilityEffectSpec, AbilitySpec, AbilityTargetKind, EntityId, MoverType, PlayerCommand,
    PlayerId, ShapeKind, SimScalar, SimVec2, Tick, TickBundle, UnitOrder, UnitTypeId,
};

type TestResult = Result<(), Box<dyn std::error::Error>>;

const STATUSES: &str = r#"(name: "b283_marked", duration_ticks: 10.0)"#;

/// The scratch cast opens a long-lived area at its point, hurting nothing there.
const EFFECTS: &str = r#"
    (name: "b283_zone", node: Persistent((anchor: TargetPoint, period_ticks: 1000.0, count: 1,
        periodic: Some(Search((radius: 1.0, child: Damage((amount: 1.0)))))))),
"#;

/// Tolerance for comparing fixed-point speeds with their exact values, world units per tick.
const EPSILON: f64 = 1e-6;

/// The caster's top speed, world units per tick.
const TOP: f32 = 0.15;

/// The caster's acceleration, world units per tick per tick: top speed after 15 ticks.
const ACCELERATION: f32 = 0.01;

/// A finite deceleration, world units per tick per tick: a glide of 15 ticks from top speed.
const DECELERATION: f32 = 0.01;

/// The scratch ability's cast range, world units from the caster's edge to the point.
const CAST_RANGE: i32 = 4;

/// The energy the scratch ability costs, and the caster's pool.
const COST: i32 = 50;
const POOL: i32 = 200;

/// The players' own walls of the arena: the caster's row and its twin's, world units.
const ROWS: [i32; 2] = [24, 40];

/// How a scratch caster stops and what its ability says.
#[derive(Debug, Clone, Copy)]
struct Caster {
    /// An air mover with a finite deceleration (`true`), or a ground twin whose deceleration is
    /// instant (`false`).
    finite: bool,
    /// `NoDeceleration`.
    stops: bool,
    /// `AllowMovement`.
    moving: bool,
    /// The cast's backswing, ticks.
    backswing: u16,
}

impl Caster {
    const fn air(stops: bool, moving: bool) -> Self {
        Self {
            finite: true,
            stops,
            moving,
            backswing: 0,
        }
    }
}

/// How the cast order is given.
#[derive(Debug, Clone, Copy)]
enum Start {
    /// From rest, the point `dx` and `dy` world units from the caster, on the first tick.
    Far(f32, f32),
    /// While the caster runs at top speed along +x, at a point 3 ahead of it, inside its reach.
    MovingInRange,
}

/// The first shipped mobile archetype on `mover`, the template of a scratch caster.
fn template(
    world: &SimWorld,
    mover: MoverType,
) -> Result<UnitArchetype, Box<dyn std::error::Error>> {
    Ok(world
        .catalog
        .archetypes()
        .filter(|a| !matches!(a.shape, ShapeKind::BuildingDome { .. }))
        .find(|a| {
            a.default_locomotion.mover_type == mover
                && a.default_locomotion.max_speed > SimScalar::ZERO
        })
        .ok_or("a shipped mobile unit")?
        .clone())
}

/// A unit type id the catalog does not use.
fn free_id(world: &SimWorld) -> Result<UnitTypeId, Box<dyn std::error::Error>> {
    Ok((1..=u16::MAX)
        .map(UnitTypeId)
        .find(|id| world.catalog.get(*id).is_err())
        .ok_or("a free id")?)
}

/// The scratch ability of `caster`.
fn ability(caster: Caster) -> AbilitySpec {
    AbilitySpec {
        name: "Scratch stopping cast".into(),
        target_kind: AbilityTargetKind::TargetPosition,
        energy_cost: SimScalar::from_i32(COST),
        cooldown_ticks: 0,
        cast_range: SimScalar::from_i32(CAST_RANGE),
        effect: AbilityEffectSpec::Effect("b283_zone".into()),
        leave_name: None,
        cast_backswing_ticks: caster.backswing,
        single_caster: false,
        target_filter: None,
        origin: None,
        usage: sim_types::AbilityUsage::default(),
        stops_without_deceleration: caster.stops,
        casts_while_moving: caster.moving,
        facing_arc_deg: SimScalar::from_i32(360),
        transient: false,
        channel: None,
        prep_ticks: 0,
        range_slop: SimScalar::ZERO,
        uninterruptible: false,
        silences_weapons: false,
        finish_ticks: 0,
    }
}

/// One tick of the observed caster's record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Sample {
    position: SimVec2,
    own: SimVec2,
    energy: SimScalar,
    /// Whether its front order is still the cast.
    casting: bool,
}

impl Sample {
    fn speed(&self) -> f64 {
        f64::from(self.own.length().to_f32())
    }
}

/// The scratch world: two casters of one archetype on the rows of [`ROWS`], each with its own
/// point, and a holding bystander; the first caster is observed.
struct Arena {
    world: SimWorld,
    casters: [EntityId; 2],
    start: Start,
    /// Each caster's point, set when the cast is ordered.
    points: [Option<SimVec2>; 2],
    /// The cast's reach, centre to point, world units.
    reach: SimScalar,
    deceleration: SimScalar,
}

impl Arena {
    fn new(caster: Caster, start: Start) -> Result<Self, Box<dyn std::error::Error>> {
        let mut world = support::world(STATUSES, EFFECTS);
        let mover = if caster.finite {
            MoverType::Air
        } else {
            MoverType::Ground
        };
        let mut arch = template(&world, mover)?;
        let kind = free_id(&world)?;
        arch.unit_type_id = kind;
        arch.slug = "b283_scratch_caster".to_string();
        arch.collision_radius = SimScalar::from_num(0.5);
        arch.default_locomotion.terrain_radius = SimScalar::from_num(0.5);
        arch.default_locomotion.max_speed = SimScalar::from_num(TOP);
        arch.default_locomotion.acceleration = SimScalar::from_num(ACCELERATION);
        arch.default_locomotion.deceleration =
            SimScalar::from_num(if caster.finite { DECELERATION } else { TOP });
        arch.default_locomotion.turn_before_move = false;
        arch.weapon = None;
        arch.ground_weapon = None;
        arch.air_weapon = None;
        arch.max_energy = SimScalar::from_i32(POOL);
        arch.energy_regen_per_tick = SimScalar::ZERO;
        arch.abilities = vec![ability(caster)];
        arch.modes.clear();
        arch.capabilities.attack_dash = None;
        let reach = SimScalar::from_i32(CAST_RANGE) + arch.collision_radius;
        let deceleration = arch.default_locomotion.deceleration;
        world.catalog.register(arch);
        let mut casters = [EntityId(0); 2];
        for (slot, row) in casters.iter_mut().zip(ROWS) {
            let id = world.spawn_unit(kind, PlayerId(0), SimVec2::from_i32(8, row))?;
            world.entities.get_mut(&id).ok_or("caster")?.energy = SimScalar::from_i32(POOL);
            *slot = id;
        }
        let bystander = support::unit(&mut world, 0, 50, 8);
        world
            .entities
            .get_mut(&bystander)
            .ok_or("bystander")?
            .issue_order(UnitOrder::HoldPosition, false)?;
        let mut arena = Self {
            world,
            casters,
            start,
            points: [None; 2],
            reach,
            deceleration,
        };
        if let Start::MovingInRange = start {
            let commands = casters
                .iter()
                .zip(ROWS)
                .map(|(&id, row)| PlayerCommand {
                    player_id: PlayerId(0),
                    entities: vec![id],
                    order: UnitOrder::Move {
                        target: SimVec2::from_i32(60, row),
                    },
                    queue: false,
                })
                .collect();
            arena.step_with(commands);
            for _ in 0..40 {
                arena.step_with(Vec::new());
            }
            let own = arena.world.entities[&casters[0]].own_velocity;
            assert!(
                (f64::from(own.length().to_f32()) - f64::from(TOP)).abs() < EPSILON,
                "the caster runs at top speed before the cast: {own:?}"
            );
        }
        Ok(arena)
    }

    fn step_with(&mut self, commands: Vec<PlayerCommand>) {
        let tick = Tick(self.world.current_tick);
        self.world.step(&TickBundle {
            tick,
            commands,
            state_checksum: None,
        });
        let diagnostics: Vec<_> = self.world.drain_diagnostics().collect();
        assert!(diagnostics.is_empty(), "{diagnostics:?}");
    }

    /// Orders the casts on the next tick: the observed caster's, and from rest its twin's, a
    /// quarter further, so the two never cast on one tick. (Casts of one tick run in the
    /// movement phase's visit order, which the rotation probe changes; the effects they start
    /// are numbered in that order. That predates this plan and is not what P-12 probes.) On the
    /// move the twin keeps walking.
    fn order(&mut self) -> Vec<PlayerCommand> {
        let mut commands = Vec::new();
        for (index, &id) in self.casters.iter().enumerate() {
            let at = self.world.entities[&id].position;
            let (dx, dy) = match (self.start, index) {
                (Start::Far(dx, dy), 0) => (dx, dy),
                (Start::Far(dx, dy), _) => (dx * 1.25, dy * 1.25),
                (Start::MovingInRange, 0) => (3.0, 0.0),
                (Start::MovingInRange, _) => continue,
            };
            let point = SimVec2::new(
                at.x + SimScalar::from_num(dx),
                at.y + SimScalar::from_num(dy),
            );
            self.points[index] = Some(point);
            commands.push(PlayerCommand {
                player_id: PlayerId(0),
                entities: vec![id],
                order: UnitOrder::CastAbility {
                    ability_index: 0,
                    target_pos: Some(point),
                    target_entity: None,
                },
                queue: false,
            });
        }
        commands
    }

    fn sample(&self) -> Sample {
        let caster = &self.world.entities[&self.casters[0]];
        Sample {
            position: caster.position,
            own: caster.own_velocity,
            energy: caster.energy,
            casting: matches!(
                caster.order_queue.front(),
                Some(UnitOrder::CastAbility { .. })
            ),
        }
    }

    /// Whether `position` is within the cast's reach of the observed caster's point, compared
    /// exactly on the raw fixed-point values.
    fn in_range(&self, position: SimVec2) -> bool {
        let point = self.points[0].expect("invariant: the cast was ordered");
        let dx = i128::from(position.x.raw() - point.x.raw());
        let dy = i128::from(position.y.raw() - point.y.raw());
        let reach = i128::from(self.reach.raw());
        dx * dx + dy * dy <= reach * reach
    }

    /// Whether `own` is at rest by the glide law: at most the deceleration.
    fn at_rest(&self, own: SimVec2) -> bool {
        own.length() <= self.deceleration
    }
}

/// The record of a cast: the sample before the order (index 0) and one per tick after it.
struct Run {
    arena: Arena,
    samples: Vec<Sample>,
}

impl Run {
    /// Orders the cast and plays `ticks` ticks.
    fn play(caster: Caster, start: Start, ticks: u32) -> Result<Self, Box<dyn std::error::Error>> {
        let mut arena = Arena::new(caster, start)?;
        let mut samples = vec![arena.sample()];
        let commands = arena.order();
        arena.step_with(commands);
        samples.push(arena.sample());
        for _ in 1..ticks {
            arena.step_with(Vec::new());
            samples.push(arena.sample());
        }
        Ok(Self { arena, samples })
    }

    /// The index of the sample after the tick the cast ran on.
    fn cast(&self) -> Result<usize, Box<dyn std::error::Error>> {
        Ok(self
            .samples
            .iter()
            .skip(1)
            .position(|s| !s.casting)
            .ok_or("the caster never cast")?
            + 1)
    }

    /// Whether the cast's range check passes at the start of the tick of sample `index`.
    fn starts_in_range(&self, index: usize) -> bool {
        self.arena.in_range(self.samples[index - 1].position)
    }

    /// The first sample whose tick starts in range.
    fn first_in_range(&self) -> Result<usize, Box<dyn std::error::Error>> {
        Ok((1..self.samples.len())
            .find(|&i| self.starts_in_range(i))
            .ok_or("the caster never came in range")?)
    }

    /// Whether some approach tick before `end` ran below its accelerated step: the brake acted.
    fn braked_before(&self, end: usize) -> bool {
        (1..end).any(|i| {
            let previous = self.samples[i - 1].speed();
            let accelerated = f64::from(TOP).min(previous + f64::from(ACCELERATION));
            self.samples[i].speed() < accelerated - EPSILON
        })
    }
}

/// The checksum after `ticks` ticks of the world `caster` and `start` build, for the movement
/// order rotations 0, 1 and 7; they must agree (P-12).
fn assert_rotation_free(caster: Caster, start: Start, ticks: u32) -> TestResult {
    let mut checksums = Vec::new();
    for offset in [0, 1, 7] {
        let mut arena = Arena::new(caster, start)?;
        arena.world.set_movement_order_rotation(offset);
        let commands = arena.order();
        arena.step_with(commands);
        for _ in 1..ticks {
            arena.step_with(Vec::new());
        }
        checksums.push((offset, arena.world.compute_checksum()));
    }
    assert!(
        checksums.windows(2).all(|w| w[0].1 == w[1].1),
        "movement order rotations disagree: {checksums:?}"
    );
    Ok(())
}

const FAR: Start = Start::Far(16.0, 0.0);

#[test]
fn no_deceleration_runs_to_its_reach_and_halts() -> TestResult {
    // P-1: every approach tick runs at its accelerated speed; the cast runs on the first tick in
    // range, and the caster halts on it.
    let caster = Caster::air(true, false);
    let run = Run::play(caster, FAR, 200)?;
    let cast = run.cast()?;
    assert_eq!(
        cast,
        run.first_in_range()?,
        "cast on the first tick in range"
    );
    for i in 1..cast {
        let previous = run.samples[i - 1].speed();
        let accelerated = f64::from(TOP).min(previous + f64::from(ACCELERATION));
        assert!(
            (run.samples[i].speed() - accelerated).abs() < EPSILON,
            "tick {i} ran at {} for {accelerated} (cast {cast})",
            run.samples[i].speed()
        );
    }
    assert_eq!(
        run.samples[cast].own,
        SimVec2::ZERO,
        "halted on the cast tick"
    );
    assert_eq!(run.samples[cast].position, run.samples[cast - 1].position);
    assert!(
        run.samples[cast - 1].speed() > f64::from(DECELERATION),
        "the halt is from speed, not from a brake: {}",
        run.samples[cast - 1].speed()
    );
    assert_rotation_free(caster, FAR, 200)
}

#[test]
fn without_either_flag_a_caster_brakes_into_its_reach_and_casts_at_rest() -> TestResult {
    // P-2, and S-4 on a sweep of distances and bearings: the approach brakes, its speed never
    // rises again once braking starts, and the cast runs on the first tick at rest in range.
    let caster = Caster::air(false, false);
    for start in [
        FAR,
        Start::Far(7.3, 0.0),
        Start::Far(9.9, 4.1),
        Start::Far(-6.2, 11.37),
        Start::Far(12.01, -12.01),
        Start::Far(4.6, 0.3),
    ] {
        let run = Run::play(caster, start, 300)?;
        let cast = run.cast()?;
        assert!(run.braked_before(cast), "{start:?}: the approach brakes");
        let peak = (1..cast)
            .find(|&i| run.samples[i].speed() < run.samples[i - 1].speed() - EPSILON)
            .ok_or("the approach slows")?;
        for i in peak..cast {
            assert!(
                run.samples[i + 1].speed() <= run.samples[i].speed() + EPSILON,
                "{start:?}: speed rose at tick {} after braking began",
                i + 1
            );
        }
        let ready = |i: usize| run.starts_in_range(i) && run.arena.at_rest(run.samples[i - 1].own);
        assert!(ready(cast), "{start:?}: cast at rest in range");
        assert!(
            (1..cast).all(|i| !ready(i)),
            "{start:?}: no earlier tick was at rest in range"
        );
        assert_eq!(run.samples[cast].own, SimVec2::ZERO, "{start:?}: halted");
        assert!(run.arena.in_range(run.samples[cast].position), "{start:?}");
        assert_eq!(
            run.samples[cast].energy,
            SimScalar::from_i32(POOL - COST),
            "{start:?}: paid on the cast"
        );
        // S-4: in range without its cast for at most ⌈v ÷ d⌉ + 1 ticks.
        let waited = cast - run.first_in_range()?;
        assert!(waited <= 16, "{start:?}: waited {waited} ticks in range");
    }
    assert_rotation_free(caster, FAR, 200)
}

#[test]
fn allow_movement_casts_while_the_caster_still_glides() -> TestResult {
    // P-3: the approach brakes as P-2's, and the cast runs on the first tick in range; a caster
    // still moving then casts and glides on at its deceleration.
    let caster = Caster::air(false, true);
    let run = Run::play(caster, FAR, 200)?;
    let cast = run.cast()?;
    assert!(run.braked_before(cast), "the approach brakes");
    assert_eq!(
        cast,
        run.first_in_range()?,
        "cast on the first tick in range"
    );
    assert_rotation_free(caster, FAR, 200)?;
    for backswing in [0, 5] {
        let caster = Caster {
            backswing,
            ..Caster::air(false, true)
        };
        let run = Run::play(caster, Start::MovingInRange, 40)?;
        assert_eq!(run.cast()?, 1, "cast on the order's tick");
        let before = run.samples[0].own;
        let glided = run.samples[1].own;
        assert!(
            (run.samples[1].speed() - (f64::from(TOP) - f64::from(DECELERATION))).abs() < EPSILON,
            "glides at its deceleration on the cast tick: {glided:?}"
        );
        assert_eq!(
            glided.y, before.y,
            "along its own motion: {before:?} {glided:?}"
        );
        assert!(glided.x > SimScalar::ZERO, "{glided:?}");
        assert_eq!(
            run.samples[1].energy,
            SimScalar::from_i32(POOL - COST),
            "paid on the cast"
        );
        if backswing > 0 {
            assert_eq!(run.samples[2].own, SimVec2::ZERO, "the backswing holds it");
        } else {
            assert!(
                run.samples[2].speed() > 0.0,
                "no backswing: the glide goes on"
            );
        }
        assert_rotation_free(caster, Start::MovingInRange, 40)?;
    }
    Ok(())
}

#[test]
fn both_flags_behave_as_no_deceleration_alone() -> TestResult {
    // P-4: tick by tick, from rest and on the move.
    for start in [FAR, Start::MovingInRange] {
        let both = Run::play(Caster::air(true, true), start, 200)?;
        let alone = Run::play(Caster::air(true, false), start, 200)?;
        assert_eq!(both.samples, alone.samples, "{start:?}");
        assert!(both.cast().is_ok(), "{start:?}: it casts");
        assert_rotation_free(Caster::air(true, true), start, 200)?;
    }
    Ok(())
}

#[test]
fn an_instant_caster_is_unchanged_by_either_flag() -> TestResult {
    // P-5: a ground caster whose deceleration is instant runs at its accelerated speed to its
    // reach and halts there, as on the base, under all four flag combinations.
    for start in [FAR, Start::MovingInRange] {
        let mut runs = Vec::new();
        for (stops, moving) in [(false, false), (true, false), (false, true), (true, true)] {
            let caster = Caster {
                finite: false,
                stops,
                moving,
                backswing: 0,
            };
            runs.push(Run::play(caster, start, 200)?);
            assert_rotation_free(caster, start, 200)?;
        }
        for run in &runs[1..] {
            assert_eq!(run.samples, runs[0].samples, "{start:?}");
        }
        let run = &runs[0];
        let cast = run.cast()?;
        assert_eq!(
            cast,
            run.first_in_range()?,
            "{start:?}: cast on entering range"
        );
        assert_eq!(run.samples[cast].own, SimVec2::ZERO, "{start:?}: halted");
        assert!(!run.braked_before(cast), "{start:?}: no brake");
    }
    Ok(())
}

#[test]
fn waiting_for_rest_keeps_the_order_and_pays_nothing() -> TestResult {
    // P-6: in range on the move without either flag, the caster glides at its deceleration with
    // its order at the front and its energy untouched, and casts on the first tick at rest.
    let caster = Caster::air(false, false);
    let run = Run::play(caster, Start::MovingInRange, 60)?;
    let cast = run.cast()?;
    assert!(cast > 1, "the cast waits");
    for i in 1..cast {
        let sample = run.samples[i];
        assert!(
            sample.casting && sample.energy == SimScalar::from_i32(POOL),
            "tick {i}"
        );
        let glide = run.samples[i - 1].speed() - f64::from(DECELERATION);
        assert!(
            (sample.speed() - glide).abs() < EPSILON,
            "tick {i} glides at its deceleration: {} for {glide}",
            sample.speed()
        );
    }
    assert!(
        run.arena.at_rest(run.samples[cast - 1].own),
        "at rest when it casts"
    );
    assert_eq!(run.samples[cast].own, SimVec2::ZERO);
    assert_eq!(run.samples[cast].energy, SimScalar::from_i32(POOL - COST));
    // S-4: ⌈v ÷ d⌉ + 1 ticks at most.
    assert!(cast <= 16, "waited {cast} ticks");
    assert_rotation_free(caster, Start::MovingInRange, 60)?;

    // A new order during the glide replaces the cast, with nothing paid.
    let mut arena = Arena::new(caster, Start::MovingInRange)?;
    let commands = arena.order();
    arena.step_with(commands);
    arena.step_with(Vec::new());
    assert!(arena.sample().casting, "still waiting");
    let observed = arena.casters[0];
    let at = arena.world.entities[&observed].position;
    arena.step_with(vec![PlayerCommand {
        player_id: PlayerId(0),
        entities: vec![observed],
        order: UnitOrder::Move {
            target: SimVec2::new(at.x, at.y + SimScalar::from_i32(6)),
        },
        queue: false,
    }]);
    for _ in 0..40 {
        arena.step_with(Vec::new());
        let sample = arena.sample();
        assert!(!sample.casting);
        assert_eq!(sample.energy, SimScalar::from_i32(POOL), "nothing paid");
    }
    Ok(())
}

/// The shipped Viper analogue's cast at `distance` world units, recorded as plan WP0's base
/// trace was: the tick of the cast (0-based from world creation) and an FNV-1a digest of the raw
/// position and own motion of every tick from the order to the cast.
fn viper_trace(name: &str, distance: i32) -> Result<(u32, u64), Box<dyn std::error::Error>> {
    let map = sim_map::GameMap::new(
        64,
        64,
        sim_map::MapCell::default_ground(sim_map::CliffLevel(0)),
    )?;
    let mut world = sim_fixtures::world(map, 0xB283);
    let spawn = |world: &mut SimWorld,
                 slug: &str,
                 x: i32|
     -> Result<EntityId, Box<dyn std::error::Error>> {
        let kind = world.catalog.id_by_slug(slug).ok_or("a shipped unit")?;
        Ok(world.spawn_unit(kind, PlayerId(0), SimVec2::from_i32(x, 32))?)
    };
    let caster = spawn(&mut world, "tongue_chameleon", 8)?;
    world.entities.get_mut(&caster).ok_or("caster")?.energy = SimScalar::from_i32(200);
    let target = spawn(&mut world, "shock_golem", 8 + distance)?;
    world
        .entities
        .get_mut(&target)
        .ok_or("target")?
        .issue_order(UnitOrder::HoldPosition, false)?;
    let step = |world: &mut SimWorld, commands: Vec<PlayerCommand>| {
        let tick = Tick(world.current_tick);
        world.step(&TickBundle {
            tick,
            commands,
            state_checksum: None,
        });
        let diagnostics: Vec<_> = world.drain_diagnostics().collect();
        assert!(diagnostics.is_empty(), "{diagnostics:?}");
    };
    step(&mut world, Vec::new());
    step(&mut world, Vec::new());
    let arch = world.catalog.get(world.entities[&caster].unit_type_id)?;
    let index = u8::try_from(
        arch.abilities
            .iter()
            .position(|a| a.name == name)
            .ok_or("the ability")?,
    )?;
    let point = world.entities[&target].position;
    let order = if name == "Abduct" {
        UnitOrder::CastAbility {
            ability_index: index,
            target_pos: None,
            target_entity: Some(target),
        }
    } else {
        UnitOrder::CastAbility {
            ability_index: index,
            target_pos: Some(point),
            target_entity: None,
        }
    };
    let mut commands = vec![PlayerCommand {
        player_id: PlayerId(0),
        entities: vec![caster],
        order,
        queue: false,
    }];
    let mut digest: u64 = 0xcbf2_9ce4_8422_2325;
    for _ in 0..400 {
        step(&mut world, std::mem::take(&mut commands));
        let e = &world.entities[&caster];
        for value in [
            e.position.x.raw(),
            e.position.y.raw(),
            e.own_velocity.x.raw(),
            e.own_velocity.y.raw(),
        ] {
            for byte in value.to_le_bytes() {
                digest ^= u64::from(byte);
                digest = digest.wrapping_mul(0x0100_0000_01b3);
            }
        }
        if !matches!(e.order_queue.front(), Some(UnitOrder::CastAbility { .. })) {
            return Ok((world.current_tick - 1, digest));
        }
    }
    Err("no cast in 400 ticks".into())
}

#[test]
fn the_viper_analogue_casts_as_before() -> TestResult {
    // P-10: the values of plan WP0's base trace on `main` `824a7b49` (evidence
    // `2026-12-07-ability-no-deceleration` §1): the same cast tick and the same position and own
    // motion on every tick from the order to the cast. The Blinding Cloud rows are restated for
    // B-305 (plan `2026-11-10-spellcaster-mechanics` Amendment 10, A10.7): its reach grew from 11
    // to 12 (range 11 from the caster's edge), so the order at 12 casts at once with no approach
    // and the orders at 16 and 24 cast 6 ticks sooner, 12 from the target.
    let base = [
        ("Abduct", 12, 19, 0xa473_1848_0894_6dc3_u64),
        ("Abduct", 16, 44, 0x4550_7788_0f1b_11cf),
        ("Abduct", 24, 92, 0x0536_f5a7_6937_42eb),
        ("Blinding Cloud", 12, 2, 0x0821_b1ce_be09_f74d),
        ("Blinding Cloud", 16, 35, 0xca28_d33d_269a_0ae9),
        ("Blinding Cloud", 24, 83, 0x491d_ff53_9133_c887),
    ];
    for (name, distance, tick, digest) in base {
        assert_eq!(
            viper_trace(name, distance)?,
            (tick, digest),
            "{name} at {distance}"
        );
    }
    Ok(())
}
