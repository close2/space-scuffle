//! Interceptor strafing through `SimWorld` (plan `2026-12-03-movement-work-on-solver` WP-I1,
//! I-A1 to I-A6; B-229) and the Carrier leash it flies under (Q0151 (a), plan Amendment 2
//! item 4).
//!
//! The scene is `hangar_tests.rs`' shipped fight: the shipped hangar unit (found by property,
//! never by slug, charter §3.3) attacks a still, disarmed air target from its launch range, and
//! its members strafe the target with the shipped beam, whose strafe and timing are read from the
//! catalog. Each test derives its bounds from the data it reads: the member's speed and radius,
//! the target's radius, the beam's loiter radii, range and period.

use std::collections::BTreeMap;
use std::error::Error;

use sim_core::catalog::UnitArchetype;
use sim_core::{SimWorld, WeaponPhase, RELEASE_RANGE_SLOP};
use sim_map::{CliffLevel, GameMap, MapCell};
use sim_types::{
    AttributeFlags, CombatEventVisual, EntityId, MoverType, PlayerId, RenderSnapshot, SimAngle,
    SimScalar, SimVec2, Tick, TickBundle, UnitOrder, UnitTypeId, WeaponSpec,
};

type TestResult = Result<(), Box<dyn Error>>;

const ME: PlayerId = PlayerId(0);
const FOE: PlayerId = PlayerId(1);

/// Ticks each scene runs: the first start member's launch plus a thousand ticks.
const TICKS: u32 = 1_150;

fn is_plain_unit(arch: &UnitArchetype) -> bool {
    !arch.attributes.contains(AttributeFlags::STRUCTURE)
        && arch.default_locomotion.max_speed > SimScalar::ZERO
        && arch.capabilities.transport.is_none()
        && arch.harvester.is_none()
        && arch.capabilities.modes.is_empty()
        && arch.modes.is_empty()
}

fn f(value: SimScalar) -> f64 {
    value.0.to_num::<f64>()
}

/// What the tests read of the data: the member's beam and radius and speed, the target's
/// radius, and the hangar's leash, world units.
#[derive(Debug, Clone)]
struct Facts {
    beam: WeaponSpec,
    loiter: f64,
    inner: f64,
    member_radius: f64,
    target_radius: f64,
    speed: f64,
    leash: f64,
    turn_rate: SimAngle,
}

impl Facts {
    /// The centre distance of a weapon's reach: its range plus both radii.
    fn reach(&self) -> f64 {
        f(self.beam.max_range) + self.member_radius + self.target_radius
    }

    /// The edge separation of a centre distance.
    fn edge(&self, centre: f64) -> f64 {
        centre - self.member_radius - self.target_radius
    }

    /// One step of the member, world units.
    fn step(&self) -> f64 {
        self.speed
    }

    /// `T_pass = ⌈2 · (loiter_radius + r_m + r_t) ÷ speed⌉ + 4` (I-A2): out to the exit and
    /// back, plus the turn back, ⌈180° ÷ turn rate⌉ = 4 ticks at the shipped rate.
    fn pass_ticks(&self) -> u32 {
        let flown = 2.0 * (self.loiter + self.member_radius + self.target_radius);
        // ⌈flown ÷ speed⌉, counted.
        let mut ticks = 0_u32;
        while f64::from(ticks) * self.speed < flown {
            ticks += 1;
        }
        ticks + self.turn_ticks()
    }

    /// `⌈180° ÷ turn rate⌉` (I-A1).
    fn turn_ticks(&self) -> u32 {
        let rate = u32::from(self.turn_rate.raw()).max(1);
        32_768_u32.div_ceil(rate)
    }
}

/// One member's record over the scene.
#[derive(Debug, Default, Clone)]
struct Track {
    /// The tick it was first seen launched.
    launched: u32,
    /// Its edge separation from the target after each tick, from its launch.
    edges: Vec<f64>,
    /// Its longest run of consecutive ticks at zero velocity while the target was valid.
    longest_still: u32,
    /// Ticks of its strikes (one per beam tick, however many beams).
    strikes: Vec<u32>,
    /// Whether every strike and swing start kept the band and arc, with what broke it.
    faults: Vec<String>,
    /// Whether it ever had an exit point set.
    passed: bool,
}

/// The shipped fight: the hangar unit at (10, 32) attacks a disarmed air target with life
/// enough to outlast the scene at (21, 32), out of its launch range. `edit` changes the
/// catalog before anything spawns.
struct Scene {
    world: SimWorld,
    carrier: EntityId,
    target: EntityId,
    facts: Facts,
}

fn scene(edit: impl Fn(&mut SimWorld, UnitTypeId)) -> Result<Scene, Box<dyn Error>> {
    let catalogs = sim_fixtures::shipped_catalogs();
    let map = GameMap::new(64, 64, MapCell::default_ground(CliffLevel(0)))?;
    let mut world = SimWorld::with_catalogs(map, 0x0B_A7, catalogs.units, catalogs.upgrades)?;
    let (host, spec) = world
        .catalog
        .archetypes()
        .find_map(|a| a.capabilities.hangar.map(|spec| (a.unit_type_id, spec)))
        .ok_or("the shipped catalog has a hangar unit")?;
    let mut air: Vec<&UnitArchetype> = world
        .catalog
        .archetypes()
        .filter(|a| is_plain_unit(a) && a.default_locomotion.mover_type == MoverType::Air)
        .filter(|a| a.weapon.is_some() || a.air_weapon.is_some())
        .filter(|a| a.unit_type_id != host && a.unit_type_id != spec.member)
        .collect();
    air.sort_by_key(|a| a.unit_type_id);
    let target_type = air.first().ok_or("a plain air unit")?.unit_type_id;
    let target_arch = world.catalog.get_mut(target_type)?;
    target_arch.weapon = None;
    target_arch.ground_weapon = None;
    target_arch.air_weapon = None;
    target_arch.max_hp = SimScalar::from_i32(50_000);
    let target_radius = f(target_arch.collision_radius);
    edit(&mut world, spec.member);
    let member = world.catalog.get(spec.member)?;
    let beam = member
        .weapon_against(MoverType::Air, None)
        .ok_or("the member's beam reaches air")?
        .clone();
    let (loiter, inner) = loiter_radii(&beam);
    let facts = Facts {
        loiter,
        inner,
        member_radius: f(member.collision_radius),
        target_radius,
        speed: f(member.default_locomotion.max_speed),
        leash: f(spec.leash),
        turn_rate: member.default_locomotion.turn_rate,
        beam,
    };
    let slot = ME.slot().ok_or("slot")?;
    world.player_resources[slot].minerals = 60;
    let carrier = world.spawn_unit(host, ME, SimVec2::from_i32(10, 32))?;
    let target = world.spawn_unit(target_type, FOE, SimVec2::from_i32(21, 32))?;
    // Held, so the disarmed target neither flees its attackers nor is pushed: a still target.
    world
        .entities
        .get_mut(&target)
        .ok_or("target")?
        .issue_order(UnitOrder::HoldPosition, false)?;
    world
        .entities
        .get_mut(&carrier)
        .ok_or("carrier")?
        .issue_order(UnitOrder::attack(target), false)?;
    Ok(Scene {
        world,
        carrier,
        target,
        facts,
    })
}

/// The beam's loiter radii, world units: its strafe's.
fn loiter_radii(beam: &WeaponSpec) -> (f64, f64) {
    beam.strafe.map_or((0.0, 0.0), |strafe| {
        (f(strafe.loiter_radius), f(strafe.loiter_inner_radius))
    })
}

impl Scene {
    fn step(&mut self, tick: u32) -> RenderSnapshot {
        let mut out = RenderSnapshot::default();
        self.world.step_into(
            &TickBundle {
                tick: Tick(tick),
                commands: Vec::new(),
                state_checksum: None,
            },
            &mut out,
        );
        out
    }

    fn members(&self) -> Vec<EntityId> {
        self.world
            .entities
            .values()
            .filter(|e| e.hangar_link().is_some_and(|l| l.hangar == self.carrier))
            .map(|e| e.id)
            .collect()
    }

    /// Runs the scene for [`TICKS`] ticks and records every member, checking the leash rule
    /// on every tick (Q0151 (a)): while the target is valid and the Carrier is within the leash
    /// of it, no launched member is returning, however far from the Carrier its pass has taken
    /// it. Returns the tracks and the greatest Carrier-to-member centre distance seen.
    fn run(&mut self) -> (BTreeMap<EntityId, Track>, f64) {
        let mut tracks: BTreeMap<EntityId, Track> = BTreeMap::new();
        let mut still: BTreeMap<EntityId, u32> = BTreeMap::new();
        let mut farthest = 0.0_f64;
        let start = self.world.entities[&self.target].position;
        for tick in 1..=TICKS {
            let before: BTreeMap<EntityId, WeaponPhase> = self
                .members()
                .into_iter()
                .map(|m| (m, self.world.entities[&m].weapon_phase.clone()))
                .collect();
            let out = self.step(tick);
            let target_at = self.world.entities[&self.target].position;
            assert_eq!(
                target_at, start,
                "premise: the target is still (tick {tick})"
            );
            let home = self.world.entities[&self.carrier].position;
            // The positions the hangar phase read: it runs before the movement phase.
            let leashed = f(self.world.entities[&self.carrier]
                .pos_at_tick_start
                .distance(self.world.entities[&self.target].pos_at_tick_start))
                <= self.facts.leash;
            let beams: Vec<EntityId> = out
                .combat_events
                .iter()
                .filter_map(|event| match event {
                    CombatEventVisual::BeamVisual {
                        ends: Some(ends), ..
                    } => Some(ends.attacker),
                    _ => None,
                })
                .collect();
            for m in self.members() {
                let member = &self.world.entities[&m];
                let track = tracks.entry(m).or_insert_with(|| Track {
                    launched: tick,
                    ..Track::default()
                });
                let centre = f(member.position.distance(target_at));
                farthest = farthest.max(f(member.position.distance(home)));
                if leashed {
                    assert!(
                        member.hangar_link().is_some_and(|link| !link.returning),
                        "tick {tick}: member {m:?} returns while the Carrier is within the leash \
                         of its target: {:?} {:?} {:?}",
                        member.pos_at_tick_start,
                        self.world.entities[&self.carrier].pos_at_tick_start,
                        self.world.entities[&self.target].pos_at_tick_start
                    );
                }
                track.edges.push(self.facts.edge(centre));
                track.passed |= member.movement.strafe_exit.is_some();
                let run = still.entry(m).or_default();
                *run = if member.velocity == SimVec2::ZERO {
                    *run + 1
                } else {
                    0
                };
                track.longest_still = track.longest_still.max(*run);
                let started = matches!(member.weapon_phase, WeaponPhase::Windup { .. })
                    && !matches!(before.get(&m), Some(WeaponPhase::Windup { .. }));
                if started {
                    let in_arc = sim_core::is_within_firing_arc(
                        member.heading,
                        member.position,
                        target_at,
                        self.facts.beam.firing_arc,
                    );
                    if centre > self.facts.reach() || !in_arc {
                        track.faults.push(format!(
                            "tick {tick}: swing started at centre {centre:.3} (reach {:.3}), \
                             in arc {in_arc}",
                            self.facts.reach()
                        ));
                    }
                }
                if beams.contains(&m) {
                    track.strikes.push(tick);
                    if centre > self.facts.reach() + f(RELEASE_RANGE_SLOP) {
                        track.faults.push(format!(
                            "tick {tick}: struck at centre {centre:.3} (reach {:.3} + slop)",
                            self.facts.reach()
                        ));
                    }
                }
            }
        }
        (tracks, farthest)
    }
}

/// The first start member's track (the earliest launched), over its first thousand ticks.
fn first_member(tracks: &BTreeMap<EntityId, Track>) -> Result<&Track, Box<dyn Error>> {
    let track = tracks
        .values()
        .min_by_key(|t| t.launched)
        .ok_or("a member launched")?;
    assert!(
        track.edges.len() >= 1_000,
        "premise: the first member flew 1,000 ticks, flew {}",
        track.edges.len()
    );
    Ok(track)
}

/// Counts the completed passes of an edge-separation series: a pass is a visit to at most
/// `inner` followed by a visit to at least `outer`.
fn passes(edges: &[f64], inner: f64, outer: f64) -> u32 {
    let mut count = 0;
    let mut inside = false;
    for &edge in edges {
        if edge <= inner {
            inside = true;
        } else if inside && edge >= outer {
            inside = false;
            count += 1;
        }
    }
    count
}

/// I-A1: a launched member attacking a still target never stands for more than
/// ⌈180° ÷ turn rate⌉ consecutive ticks while the target is valid: it flies its passes instead
/// of hovering in range (B-229).
#[test]
fn i_a1_a_strafing_member_never_hovers() -> TestResult {
    let mut scene = scene(|_, _| ())?;
    let (tracks, _) = scene.run();
    let limit = scene.facts.turn_ticks();
    assert!(!tracks.is_empty(), "premise: members launched");
    for (m, track) in &tracks {
        assert!(
            track.longest_still <= limit,
            "member {m:?} stood {} consecutive ticks (limit {limit})",
            track.longest_still
        );
    }
    Ok(())
}

/// I-A2: over 1,000 ticks against a still target, the first member's edge separation
/// alternates between at most `loiter_inner_radius` and at least `loiter_radius − one step`,
/// at least ⌊1,000 ÷ `T_pass`⌋ − 1 times. Under Q0151 (a) no pass is cut by the leash, though the
/// passes take members beyond it from the Carrier.
#[test]
fn i_a2_a_member_flies_passes_out_to_the_loiter_radius() -> TestResult {
    let mut scene = scene(|_, _| ())?;
    let (tracks, farthest) = scene.run();
    let facts = &scene.facts;
    let track = first_member(&tracks)?;
    let flown = passes(
        &track.edges[..1_000],
        facts.inner,
        facts.loiter - facts.step(),
    );
    let t_pass = facts.pass_ticks();
    let wanted = 1_000 / t_pass - 1;
    assert!(
        flown >= wanted,
        "{flown} passes in 1,000 ticks, wanted at least {wanted} (T_pass {t_pass})"
    );
    assert!(track.passed, "the member set an exit point");
    assert!(
        farthest > facts.leash,
        "premise of the leash rule: a pass ran beyond the leash from the Carrier ({farthest:.3})"
    );
    Ok(())
}

/// I-A3: every strike, and every swing's start, happens with the target in the weapon's band
/// and engaged arc (a strike within the release's slop, as for every weapon).
#[test]
fn i_a3_every_strike_is_in_band_and_arc() -> TestResult {
    let mut scene = scene(|_, _| ())?;
    let (tracks, _) = scene.run();
    let struck: usize = tracks.values().map(|t| t.strikes.len()).sum();
    assert!(struck > 0, "premise: members struck");
    for (m, track) in &tracks {
        assert!(track.faults.is_empty(), "member {m:?}: {:?}", track.faults);
    }
    Ok(())
}

/// I-A4: against a still target no two consecutive strikes of one member are more than
/// `period + T_pass` ticks apart: a ready weapon fires on the next pass.
#[test]
fn i_a4_a_ready_weapon_fires_on_the_next_pass() -> TestResult {
    let mut scene = scene(|_, _| ())?;
    let (tracks, _) = scene.run();
    let bound = u32::from(scene.facts.beam.period_ticks) + scene.facts.pass_ticks();
    let mut intervals = 0;
    for (m, track) in &tracks {
        for pair in track.strikes.windows(2) {
            intervals += 1;
            assert!(
                pair[1] - pair[0] <= bound,
                "member {m:?}: strikes at {} and {} (bound {bound})",
                pair[0],
                pair[1]
            );
        }
    }
    assert!(intervals > 10, "premise: members struck repeatedly");
    Ok(())
}

/// I-A5: a member whose beam has no strafe stands in range to fire, as before B-229's fix:
/// with the strafe removed from the data the same fight hovers (most launched ticks at zero
/// velocity) and no member sets an exit point.
#[test]
fn i_a5_a_weapon_without_a_strafe_still_hovers() -> TestResult {
    let mut scene = scene(|world, member| {
        if let Ok(arch) = world.catalog.get_mut(member) {
            for weapon in [&mut arch.weapon, &mut arch.air_weapon]
                .into_iter()
                .flatten()
            {
                weapon.strafe = None;
            }
        }
    })?;
    let (tracks, _) = scene.run();
    let track = first_member(&tracks)?;
    assert!(
        tracks.values().all(|t| !t.passed),
        "no exit without a strafe"
    );
    assert!(
        track.longest_still > 100,
        "the member hovers: longest stand {}",
        track.longest_still
    );
    Ok(())
}

/// I-A6: a member's exit point is cleared by an order change and by the leash: the Carrier's
/// retreat beyond the leash from its target turns every member back, and none keeps an exit;
/// a direct order clears it too.
#[test]
fn i_a6_the_exit_is_cleared_on_an_order_change_and_on_leash() -> TestResult {
    let mut scene = scene(|_, _| ())?;
    let mut tick = 0;
    let passing = loop {
        tick += 1;
        if tick > TICKS {
            return Err("no member set an exit point".into());
        }
        scene.step(tick);
        let found = scene
            .members()
            .into_iter()
            .find(|m| scene.world.entities[m].movement.strafe_exit.is_some());
        if let Some(member) = found {
            break member;
        }
    };
    // A direct order (admission is the player's business; the entity's own queue is tested).
    let mut copy = scene.world.entities[&passing].clone();
    copy.issue_order(
        UnitOrder::Move {
            target: SimVec2::from_i32(40, 40),
        },
        false,
    )?;
    assert_eq!(
        copy.movement.strafe_exit, None,
        "a new order clears the exit"
    );
    // The leash: the Carrier retreats far from the target.
    let away = SimVec2::from_i32(2, 60);
    let retreat = sim_types::PlayerCommand {
        player_id: ME,
        entities: vec![scene.carrier],
        order: UnitOrder::Move { target: away },
        queue: false,
    };
    let mut out = RenderSnapshot::default();
    tick += 1;
    scene.world.step_into(
        &TickBundle {
            tick: Tick(tick),
            commands: vec![retreat],
            state_checksum: None,
        },
        &mut out,
    );
    let mut turned_back = false;
    for _ in 0..300 {
        tick += 1;
        scene.step(tick);
        // The positions the hangar phase read: it runs before the movement phase.
        let home = scene.world.entities[&scene.carrier].pos_at_tick_start;
        let target_at = scene.world.entities[&scene.target].pos_at_tick_start;
        if f(home.distance(target_at)) <= scene.facts.leash {
            continue;
        }
        for m in scene.members() {
            let member = &scene.world.entities[&m];
            assert!(member.hangar_link().is_some_and(|link| link.returning));
            assert_eq!(
                member.movement.strafe_exit, None,
                "member {m:?} keeps its exit"
            );
            turned_back = true;
        }
    }
    assert!(turned_back, "the Carrier left the leash of its target");
    Ok(())
}
