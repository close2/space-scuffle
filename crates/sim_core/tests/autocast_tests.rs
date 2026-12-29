//! # Integration Test: the autocast switch (plan `2026-12-07-autocast-toggle`, B-94)
//!
//! `StarCraft` II 5.0.14's `Flags AutoCast` (the player switches an ability's automatic use on
//! and off with a right click) and `Flags AutoCastOn` (on when the unit is created), as catalog
//! data on the archetype (`ArchetypeCapabilities::autocasts`), one hashed switch word per unit
//! (`Entity::autocast`), the instant command `UnitOrder::SetAutocast` and the view list
//! `PlayerView::autocasts`.
//!
//! The worlds use scratch archetypes cloned from shipped rows and changed by capability: an
//! attack dasher with an `AttackDash` autocast, and a pair of structures with a queued
//! automatic morph and its declared reverse. No test names a shipped unit. Every scenario of
//! P-2 to P-6 is replayed under the movement order rotations 0, 1 and 7 and must give one
//! checksum (P-16).
//!
//! Amendment 1 (B-306, A-1 to A-6, A-12): a scratch excluder (a melee suicide weapon whose
//! `acquire_excludes` is `STRUCTURE`, with a structure strike of 80 that ignores armour, and the
//! `AcquireExcluded` autocast) against scratch structures cloned from a shipped one (a passive
//! wall and an armed tower) and the passive target. Switched off it never acquires a structure by
//! itself; a player's attack on one detonates in full; switched on it acquires as any weapon.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::too_many_lines,
    clippy::unnecessary_wraps
)]

use sim_core::economy::{GameCommandError, GameCommandReceipt};
use sim_core::world::autocast::AutocastRejection;
use sim_core::{SimWorld, UnitArchetype, WeaponSpec};
use sim_map::{CliffLevel, GameMap, MapCell};
use sim_types::{
    AttackDashSpec, AttributeBonuses, AttributeFlags, AutocastKey, AutocastMask, AutocastSource,
    AutocastSpec, AutocastView, EntityId, MorphSpec, PlayerCommand, PlayerId, PlayerView,
    ShapeKind, SimAngle, SimScalar, SimVec2, Tick, TickBundle, UnitOrder, UnitTypeId,
    WeaponVisualKind,
};

type TestResult = Result<(), Box<dyn std::error::Error>>;
type Outcome = Result<GameCommandReceipt, GameCommandError>;

const ME: PlayerId = PlayerId(0);
const FOE: PlayerId = PlayerId(1);
const ROTATIONS: [u32; 3] = [0, 1, 7];

/// A 64 × 64 flat world on the shipped catalog.
fn flat_world() -> SimWorld {
    let cell = MapCell::default_ground(CliffLevel(0));
    let map = GameMap::new(64, 64, cell).expect("invariant: valid map");
    sim_fixtures::world(map, 0x0b94)
}

fn at(x: f64, y: f64) -> SimVec2 {
    SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(y))
}

/// A melee weapon (range 0.1) dealing 5 every 20 ticks, releasing on the tick it starts.
fn blades() -> WeaponSpec {
    WeaponSpec {
        key: sim_types::WeaponKey::default(),
        name: "AutocastTestBlades".to_string(),
        visual_kind: WeaponVisualKind::Hitscan,
        target_flags: AttributeFlags::all(),
        acquire_excludes: AttributeFlags::empty(),
        min_range: SimScalar::ZERO,
        max_range: SimScalar::from_num(0.1),
        range_slop: SimScalar::ONE,
        firing_arc: SimAngle::from_degrees(360),
        acquire_arc: SimAngle::from_degrees(360),
        has_turret: false,
        turret_turn_rate: SimAngle::ZERO,
        turret_idle: sim_types::TurretIdle::Hold,
        allowed_movement: sim_types::AllowedMovement::Stopped,
        stops_without_deceleration: false,
        fires_outside_attack_order: false,
        fires_at_other_targets: false,
        locks_turret_while_firing: false,
        turret_tracks_any_enemy: false,
        base_damage: SimScalar::from_num(5),
        attribute_bonuses: AttributeBonuses::NONE,
        attacks_count: 1,
        first_strike_delay_ticks: 0,
        strike_interval_ticks: 0,
        uneven_strike_intervals: None,
        followup_max_distance: None,
        channeled: false,
        period_ticks: 20,
        damage_point_ticks: 0,
        backswing_ticks: 0,
        random_delay_min: SimScalar::ZERO,
        random_delay_max: SimScalar::ZERO,
        splash: None,
        projectile_speed: None,
        weapon_class: None,
        upgrade_bonus_per_level: SimScalar::ZERO,
        bonus_upgrade_per_level: SimScalar::ZERO,
        target_loss_behavior: sim_types::ProjectileTargetLossBehavior::Fizzle,
        max_projectile_lifetime_ticks: sim_types::DEFAULT_PROJECTILE_LIFETIME_TICKS,
        suicide_on_attack: false,
        structure_strike: None,
        melee: false,
        attack_visibility: sim_types::AttackVisibility::Snapshot,
        missile_validation: sim_types::MissileValidation::default(),
        launch_visibility: sim_types::AttackVisibility::Snapshot,
        missile_movers: Vec::new(),
        magazine_launch: None,
        impact_spawn: None,
        strafe: None,
        bounce: None,
    }
}

/// A free unit type id.
fn free_id(world: &SimWorld) -> UnitTypeId {
    (1..=u16::MAX)
        .map(UnitTypeId)
        .find(|id| world.catalog.get(*id).is_err())
        .expect("a free unit type id")
}

/// Registers a clone of `base` under a free id and slug `slug`, changed by `edit`.
fn register_clone(
    world: &mut SimWorld,
    base: &UnitArchetype,
    slug: &str,
    edit: impl FnOnce(&mut UnitArchetype),
) -> UnitTypeId {
    let mut arch = base.clone();
    arch.unit_type_id = free_id(world);
    arch.slug = slug.to_string();
    arch.name = slug.to_string();
    edit(&mut arch);
    let id = arch.unit_type_id;
    world.catalog.register(arch);
    id
}

/// Registers a clone of the first shipped armed mobile unit, changed by `edit`: radius 0.5,
/// speed 0.2 per tick reached at once, no turning delay, no autocast and no dash.
fn register_mobile(
    world: &mut SimWorld,
    slug: &str,
    edit: impl FnOnce(&mut UnitArchetype),
) -> UnitTypeId {
    let base = world
        .catalog
        .archetypes()
        .find(|arch| arch.weapon.is_some() && arch.default_locomotion.max_speed > SimScalar::ZERO)
        .expect("a shipped armed unit")
        .clone();
    register_clone(world, &base, slug, |arch| {
        arch.collision_radius = SimScalar::from_num(0.5);
        arch.default_locomotion.terrain_radius = SimScalar::from_num(0.5);
        arch.default_locomotion.max_speed = SimScalar::from_num(0.2);
        arch.default_locomotion.acceleration = SimScalar::from_num(10);
        arch.default_locomotion.deceleration = SimScalar::from_num(10);
        arch.default_locomotion.turn_rate = SimAngle::from_degrees(180);
        arch.default_locomotion.stationary_turn_rate = SimAngle::from_degrees(180);
        arch.default_locomotion.turn_before_move = false;
        arch.capabilities.overclock = None;
        arch.capabilities.barrier = None;
        arch.capabilities.attack_dash = None;
        arch.capabilities.morphs.clear();
        arch.capabilities.autocasts.clear();
        edit(arch);
    })
}

/// A dash doubling speed for 40 ticks, every 100 ticks, within gap 0.6 to centre distance 4.
fn dash() -> AttackDashSpec {
    AttackDashSpec {
        speed_multiplier: SimScalar::from_num(2),
        duration_ticks: 40,
        cooldown_ticks: 100,
        min_gap: SimScalar::from_num(0.6),
        max_distance: SimScalar::from_num(4),
    }
}

fn autocast(source: AutocastSource, on_at_creation: bool) -> AutocastSpec {
    AutocastSpec {
        source,
        name: "Switch".to_owned(),
        on_at_creation,
        toggle: None,
    }
}

/// The scratch dasher: [`blades`], [`dash`], and its `AttackDash` autocast with the default
/// `on_at_creation`.
fn register_dasher(world: &mut SimWorld, on_at_creation: bool) -> UnitTypeId {
    register_mobile(world, "autocast_test_dasher", |arch| {
        arch.weapon = Some(blades());
        arch.ground_weapon = None;
        arch.air_weapon = None;
        arch.capabilities.attack_dash = Some(dash());
        arch.capabilities.autocasts = vec![autocast(AutocastSource::AttackDash, on_at_creation)];
    })
}

/// A passive, unarmed target with 1000 life and no regeneration.
fn register_target(world: &mut SimWorld) -> UnitTypeId {
    register_mobile(world, "autocast_test_target", |arch| {
        arch.weapon = None;
        arch.ground_weapon = None;
        arch.air_weapon = None;
        arch.max_hp = SimScalar::from_num(1000);
        arch.max_shields = SimScalar::ZERO;
        arch.shield_regen_per_tick = SimScalar::ZERO;
        arch.shield_regen_delay_ticks = None;
        arch.hp_regen_per_tick = SimScalar::ZERO;
    })
}

/// A scratch morph spec into `into` lasting `ticks`, a structure's queue job.
fn queued_morph(into: &str, ticks: i32, back_morph: bool) -> MorphSpec {
    MorphSpec {
        into: into.to_owned(),
        via: None,
        ticks: SimScalar::from_i32(ticks),
        refund_percent: 75,
        requires_structures: Vec::new(),
        mobile_while_morphing: false,
        heal_on_finish: false,
        queue: true,
        cancel_kills: false,
        back_morph,
        requires_upgrades: Vec::new(),
        hatch_range: None,
        hatch_crowd_range: None,
        disables_autocast_ticks: None,
        count: 1,
        random_delay_max_ticks: SimScalar::ZERO,
        to_selection: false,
    }
}

const GATE: &str = "autocast_test_gate";
const GATE_TO: &str = "autocast_test_gate_morphed";
const MORPH_TICKS: i32 = 10;

/// The scratch structures: `GATE` with an automatic morph into `GATE_TO` (its one autocast, on
/// at creation) and `GATE_TO` with the declared reverse. Cloned from the first shipped
/// structure that needs no power and trains nothing, with equal costs.
fn register_gates(world: &mut SimWorld) -> (UnitTypeId, UnitTypeId) {
    let base = world
        .catalog
        .archetypes()
        .find(|arch| {
            matches!(arch.shape, ShapeKind::BuildingDome { .. })
                && arch.capabilities.power_user.is_none()
                && arch.trains_units.is_empty()
                && arch.weapon.is_none()
                && arch.capabilities.larva.is_none()
                && arch.capabilities.creep_source.is_none()
                && arch.capabilities.hangar.is_none()
        })
        .expect("a shipped structure needing no power")
        .clone();
    let strip = |arch: &mut UnitArchetype| {
        arch.capabilities.morphs.clear();
        arch.capabilities.power_sources.clear();
        arch.capabilities.warp_train = None;
        arch.capabilities.autocasts.clear();
        arch.researches_upgrades.clear();
        arch.morph_only = false;
    };
    let gate = register_clone(world, &base, GATE, |arch| {
        strip(arch);
        arch.capabilities.morphs = vec![queued_morph(GATE_TO, MORPH_TICKS, false)];
        arch.capabilities.autocasts =
            vec![autocast(AutocastSource::Morph(GATE_TO.to_owned()), true)];
    });
    let morphed = register_clone(world, &base, GATE_TO, |arch| {
        strip(arch);
        arch.capabilities.morphs = vec![queued_morph(GATE, MORPH_TICKS, true)];
    });
    (gate, morphed)
}

/// A world and its own tick counter, stepping with player commands.
struct Arena {
    world: SimWorld,
}

impl Arena {
    fn new(rotation: u32) -> Self {
        let mut world = flat_world();
        world.set_movement_order_rotation(rotation);
        Self { world }
    }

    /// Steps one tick with `commands`, checking for diagnostics.
    fn step(&mut self, commands: Vec<PlayerCommand>) {
        self.world.step(&TickBundle {
            tick: Tick(self.world.current_tick + 1),
            commands,
            state_checksum: None,
        });
        assert_eq!(self.world.diagnostics(), [], "no diagnostic");
    }

    fn idle(&mut self, ticks: u32) {
        for _ in 0..ticks {
            self.step(Vec::new());
        }
    }

    /// Steps one tick with `order` from `player` for `entities`; returns its outcome.
    fn command(&mut self, player: PlayerId, entities: &[EntityId], order: UnitOrder) -> Outcome {
        self.step(vec![PlayerCommand {
            player_id: player,
            entities: entities.to_vec(),
            order,
            queue: false,
        }]);
        self.world
            .game_command_outcomes()
            .last()
            .expect("a game command outcome")
            .result
            .clone()
    }

    /// Steps one tick with `order` from `ME` for `entities`, an order that reports no game
    /// command outcome (an attack, an attack-move).
    fn order(&mut self, entities: &[EntityId], order: UnitOrder) {
        self.step(vec![PlayerCommand {
            player_id: ME,
            entities: entities.to_vec(),
            order,
            queue: false,
        }]);
    }

    /// Steps one tick switching `key` of `entities` to `on`; returns the outcome.
    fn switch(&mut self, entities: &[EntityId], key: AutocastKey, on: bool) -> Outcome {
        self.command(ME, entities, UnitOrder::SetAutocast { ability: key, on })
    }

    fn mask(&self, id: EntityId) -> AutocastMask {
        self.world.entities[&id].autocast()
    }

    fn view(&self, viewer: PlayerId) -> PlayerView {
        let mut view = PlayerView::default();
        self.world.write_player_view(viewer, &mut view);
        view
    }
}

/// A dasher at (10, 10) of `ME` ordered to attack a holding target of `FOE` at (`target_x`, 10).
struct Duel {
    arena: Arena,
    dasher: EntityId,
}

impl Duel {
    fn new(rotation: u32, on_at_creation: bool, target_x: f64) -> Self {
        let mut arena = Arena::new(rotation);
        let dasher_type = register_dasher(&mut arena.world, on_at_creation);
        let target_type = register_target(&mut arena.world);
        let dasher = arena
            .world
            .spawn_unit(dasher_type, ME, at(10.0, 10.0))
            .expect("spawn dasher");
        let target = arena
            .world
            .spawn_unit(target_type, FOE, at(target_x, 10.0))
            .expect("spawn target");
        arena
            .world
            .entities
            .get_mut(&target)
            .expect("target")
            .issue_order(UnitOrder::HoldPosition, false)
            .expect("hold admitted");
        arena
            .world
            .entities
            .get_mut(&dasher)
            .expect("dasher")
            .issue_order(UnitOrder::attack(target), false)
            .expect("attack admitted");
        Self { arena, dasher }
    }

    fn dashing(&self) -> bool {
        self.arena.world.entities[&self.dasher].is_attack_dashing()
    }

    /// The dasher's displacement along x over one idle tick, and whether it dashes after it.
    fn step(&mut self) -> (SimScalar, bool) {
        let x = self.arena.world.entities[&self.dasher].position.x;
        self.arena.idle(1);
        let moved = self.arena.world.entities[&self.dasher].position.x - x;
        (moved, self.dashing())
    }

    fn checksum(&self) -> u64 {
        self.arena.world.compute_checksum()
    }
}

/// The scratch gate of `ME`, completed, at cell (20, 20), its morphs' requirements met.
struct Gates {
    arena: Arena,
    gate: EntityId,
    gate_type: UnitTypeId,
    morphed_type: UnitTypeId,
}

impl Gates {
    fn new(rotation: u32) -> Self {
        let mut arena = Arena::new(rotation);
        let (gate_type, morphed_type) = register_gates(&mut arena.world);
        let gate = arena
            .world
            .spawn_structure(gate_type, ME, 20, 20)
            .expect("spawn the gate");
        Self {
            arena,
            gate,
            gate_type,
            morphed_type,
        }
    }

    fn key(&self) -> AutocastKey {
        AutocastKey::Morph {
            into: self.morphed_type,
        }
    }

    fn kind(&self) -> UnitTypeId {
        self.arena.world.entities[&self.gate].unit_type_id
    }

    /// Whether the gate's production queue holds a job.
    fn busy(&self) -> bool {
        !self.arena.world.entities[&self.gate]
            .production_queue
            .is_empty()
    }
}

fn accepted(recipients: usize) -> Outcome {
    Ok(GameCommandReceipt::Accepted { recipients })
}

/// Runs `scenario` under the rotations 0, 1 and 7 and checks that each gives one checksum
/// (P-16).
fn rotation_free(scenario: impl Fn(u32) -> u64) {
    let sums: Vec<(u32, u64)> = ROTATIONS.iter().map(|&r| (r, scenario(r))).collect();
    assert!(
        sums.windows(2).all(|pair| pair[0].1 == pair[1].1),
        "movement order rotations disagree: {sums:?}"
    );
}

/// P-1: every unit's mask is its archetype's `on_at_creation` bits, whichever path created it:
/// a spawned unit, a spawned structure, and a unit trained in a structure's queue (every path
/// builds the entity through one constructor, `Entity::from_archetype`).
#[test]
fn units_start_with_their_archetypes_defaults() -> TestResult {
    let mut arena = Arena::new(0);
    let world = &mut arena.world;
    let on = register_dasher(world, true);
    let off = register_mobile(world, "autocast_test_off", |arch| {
        arch.supply_cost = sim_types::Supply::ZERO;
        arch.build_time_ticks = 5;
        arch.requires_structures.clear();
        arch.capabilities.attack_dash = Some(dash());
        arch.capabilities.autocasts = vec![
            autocast(AutocastSource::AttackDash, false),
            autocast(AutocastSource::Morph("anything".to_owned()), true),
        ];
    });
    let plain = register_target(world);
    let (gate_type, morphed_type) = register_gates(world);
    let trainer_base = world.catalog.get(gate_type)?.clone();
    let trainer_type = register_clone(world, &trainer_base, "autocast_test_trainer", |arch| {
        arch.capabilities.morphs.clear();
        arch.capabilities.autocasts.clear();
        arch.trains_units = vec!["autocast_test_off".to_owned()];
    });
    let a = world.spawn_unit(on, ME, at(10.0, 10.0))?;
    let b = world.spawn_unit_facing(off, ME, at(12.0, 10.0), SimAngle::ZERO)?;
    let c = world.spawn_unit(plain, ME, at(14.0, 10.0))?;
    let gate = world.spawn_structure(gate_type, ME, 20, 20)?;
    let morphed = world.spawn_structure(morphed_type, ME, 30, 20)?;
    let trainer = world.spawn_structure(trainer_type, ME, 40, 20)?;
    world.player_resources[sim_types::PlayerSlot::ALL[0]].minerals = 10_000;
    world.player_resources[sim_types::PlayerSlot::ALL[0]].gas = 10_000;
    assert_eq!(arena.mask(a), AutocastMask::from_bits(0b1));
    assert_eq!(arena.mask(b), AutocastMask::from_bits(0b10));
    assert_eq!(arena.mask(c), AutocastMask::NONE);
    assert_eq!(arena.mask(gate), AutocastMask::from_bits(0b1));
    assert_eq!(arena.mask(morphed), AutocastMask::NONE);
    assert_eq!(arena.mask(trainer), AutocastMask::NONE);
    let before: Vec<EntityId> = arena.world.entities.keys().copied().collect();
    arena.step(vec![PlayerCommand {
        player_id: ME,
        entities: vec![trainer],
        order: UnitOrder::Produce { unit_type: off },
        queue: false,
    }]);
    let mut trained = None;
    for _ in 0..200 {
        arena.idle(1);
        trained = arena
            .world
            .entities
            .iter()
            .find(|(id, e)| !before.contains(id) && e.unit_type_id == off)
            .map(|(&id, _)| id);
        if trained.is_some() {
            break;
        }
    }
    let trained = trained.ok_or("the trainer trains the unit")?;
    assert_eq!(arena.mask(trained), AutocastMask::from_bits(0b10));
    Ok(())
}

/// P-2, S-2: switched off, a dasher ordered to attack a visible enemy through the dash window
/// never dashes (every tick's step is its base speed), on the approach on which the default
/// dashes.
#[test]
fn a_dasher_switched_off_never_dashes() {
    let base = SimScalar::from_num(0.2);
    let mut on = Duel::new(0, true, 14.5);
    let trace: Vec<(SimScalar, bool)> = (0..12).map(|_| on.step()).collect();
    assert!(
        trace.iter().any(|&(_, dashing)| dashing),
        "the default dashes: {trace:?}"
    );
    rotation_free(|rotation| {
        let mut off = Duel::new(rotation, true, 14.5);
        assert_eq!(
            off.arena
                .switch(&[off.dasher], AutocastKey::AttackDash, false),
            accepted(1)
        );
        let x0 = off.arena.world.entities[&off.dasher].position.x;
        assert!(
            x0 - SimScalar::from_num(10) <= base,
            "the switch tick walks at base speed"
        );
        for tick in 0..40 {
            let (moved, dashing) = off.step();
            assert!(!dashing, "tick {tick}: an off switch never dashes");
            assert!(moved <= base, "tick {tick}: step {moved} above base speed");
        }
        off.checksum()
    });
    // A unit created with the switch off behaves the same.
    let mut created_off = Duel::new(0, false, 14.5);
    assert!((0..40).all(|_| !created_off.step().1));
}

/// P-3: off then on, the dash starts on the first tick the window holds after the switch: the
/// switch tick itself when the window holds then.
#[test]
fn switching_on_dashes_at_the_next_window() {
    rotation_free(|rotation| {
        let mut duel = Duel::new(rotation, false, 14.5);
        for _ in 0..3 {
            assert!(!duel.step().1);
        }
        // The window (gap > 0.6, distance < 4) holds now: the switch tick dashes.
        assert_eq!(
            duel.arena
                .switch(&[duel.dasher], AutocastKey::AttackDash, true),
            accepted(1)
        );
        assert!(duel.dashing(), "the switch acts on its own tick");
        duel.checksum()
    });
    // Switched on before the window holds, the dash starts on the window's first tick, as the
    // default's does.
    let first_window = |created_on: bool| {
        let mut duel = Duel::new(0, created_on, 20.0);
        if !created_on {
            assert_eq!(
                duel.arena
                    .switch(&[duel.dasher], AutocastKey::AttackDash, true),
                accepted(1)
            );
        }
        (0..80).position(|_| duel.step().1)
    };
    let default = first_window(true);
    assert!(default.is_some());
    // The created-off duel spent one tick on the switch command before stepping.
    assert_eq!(first_window(false).map(|t| t + 1), default);
}

/// P-4: switching off during a dash ends nothing: the buff lasts as without the switch, and the
/// cooldown counts the same.
#[test]
fn switching_off_does_not_end_a_running_dash() {
    let run = |switch_off: bool, rotation: u32| {
        let mut duel = Duel::new(rotation, true, 14.5);
        while !duel.dashing() {
            duel.step();
        }
        if switch_off {
            assert_eq!(
                duel.arena
                    .switch(&[duel.dasher], AutocastKey::AttackDash, false),
                accepted(1)
            );
        } else {
            duel.arena.idle(1);
        }
        let mut trace = Vec::new();
        for _ in 0..60 {
            let entity = &duel.arena.world.entities[&duel.dasher];
            trace.push((entity.is_attack_dashing(), entity.position));
            duel.arena.idle(1);
        }
        (trace, duel.checksum())
    };
    let (kept, _) = run(false, 0);
    let (switched, _) = run(true, 0);
    assert_eq!(
        kept, switched,
        "the running dash and the walk are untouched"
    );
    rotation_free(|rotation| run(true, rotation).1);
}

/// P-5, S-3: switched off, an idle structure whose owner meets the morph's requirements stays
/// itself for 1,000 ticks; a manual morph is admitted and runs; switched on again, it queues the
/// morph in that tick's upkeep.
#[test]
fn an_automatic_morph_waits_for_its_switch() {
    // The default morphs at once.
    let mut on = Gates::new(0);
    on.arena.idle(1);
    assert!(
        on.busy(),
        "the default switch starts the morph in the first upkeep"
    );

    rotation_free(|rotation| {
        let mut gates = Gates::new(rotation);
        let key = gates.key();
        assert_eq!(gates.arena.switch(&[gates.gate], key, false), accepted(1));
        // The switch acts in its own tick, before the upkeep (P-9).
        assert!(!gates.busy());
        for _ in 0..1_000 {
            gates.arena.idle(1);
            assert!(!gates.busy(), "an off switch never queues the morph");
        }
        assert_eq!(gates.kind(), gates.gate_type);
        // A manual morph ignores the switch.
        let order = UnitOrder::Morph {
            into: gates.morphed_type,
        };
        assert!(gates.arena.command(ME, &[gates.gate], order).is_ok());
        gates.arena.idle(MORPH_TICKS.unsigned_abs() + 1);
        assert_eq!(gates.kind(), gates.morphed_type);
        gates.arena.world.compute_checksum()
    });

    let mut gates = Gates::new(0);
    let key = gates.key();
    assert_eq!(gates.arena.switch(&[gates.gate], key, false), accepted(1));
    gates.arena.idle(50);
    assert!(!gates.busy());
    assert_eq!(gates.arena.switch(&[gates.gate], key, true), accepted(1));
    assert!(
        gates.busy(),
        "on again, it queues the morph in that tick's upkeep"
    );
}

/// P-6 (replaces plan `2026-12-02-morphs-larva-warpin-power` AB6-6): a finished declared reverse
/// leaves the reversed morph's switch off; the structure does not morph back by itself; switched
/// on by the player, it morphs again.
#[test]
fn a_back_morph_switches_off_and_the_player_switches_on() {
    rotation_free(|rotation| {
        let mut gates = Gates::new(rotation);
        let key = gates.key();
        gates.arena.idle(MORPH_TICKS.unsigned_abs() + 2);
        assert_eq!(gates.kind(), gates.morphed_type, "the automatic morph ran");
        let back = UnitOrder::Morph {
            into: gates.gate_type,
        };
        assert!(gates.arena.command(ME, &[gates.gate], back).is_ok());
        gates.arena.idle(MORPH_TICKS.unsigned_abs() + 1);
        assert_eq!(gates.kind(), gates.gate_type, "the reverse ran");
        assert!(
            !gates.arena.mask(gates.gate).is_on(0),
            "its finish switched off"
        );
        for _ in 0..500 {
            gates.arena.idle(1);
            assert!(!gates.busy());
        }
        assert_eq!(gates.arena.switch(&[gates.gate], key, true), accepted(1));
        assert!(gates.busy());
        gates.arena.idle(MORPH_TICKS.unsigned_abs() + 1);
        assert_eq!(
            gates.kind(),
            gates.morphed_type,
            "switched on, it morphs again"
        );
        gates.arena.world.compute_checksum()
    });
}

/// P-8: a mixed selection switches exactly the completed recipients declaring the key, each once,
/// in ascending id, whatever order and repetition the selection lists; the receipt counts them;
/// none declaring it is refused; the shared refusals hold; orders and queues are untouched; Shift
/// changes nothing.
#[test]
fn admission_switches_only_declaring_units() {
    let build = || {
        let mut arena = Arena::new(0);
        let dasher_type = register_dasher(&mut arena.world, true);
        let plain_type = register_target(&mut arena.world);
        let a = arena
            .world
            .spawn_unit(dasher_type, ME, at(10.0, 10.0))
            .expect("a");
        let b = arena
            .world
            .spawn_unit(dasher_type, ME, at(12.0, 10.0))
            .expect("b");
        let p = arena
            .world
            .spawn_unit(plain_type, ME, at(14.0, 10.0))
            .expect("p");
        let foe = arena
            .world
            .spawn_unit(dasher_type, FOE, at(40.0, 40.0))
            .expect("foe");
        arena
            .world
            .entities
            .get_mut(&a)
            .expect("a")
            .issue_order(
                UnitOrder::Move {
                    target: at(20.0, 30.0),
                },
                false,
            )
            .expect("move");
        (arena, a, b, p, foe)
    };
    let off = UnitOrder::SetAutocast {
        ability: AutocastKey::AttackDash,
        on: false,
    };
    let (mut forward, a, b, p, foe) = build();
    let queue_before = forward.world.entities[&a].order_queue.clone();
    assert_eq!(forward.command(ME, &[a, p, b], off.clone()), accepted(2));
    assert_eq!(forward.mask(a), AutocastMask::NONE);
    assert_eq!(forward.mask(b), AutocastMask::NONE);
    assert_eq!(forward.mask(p), AutocastMask::NONE);
    let (mut reversed, ..) = build();
    assert_eq!(
        reversed.command(ME, &[b, p, a, b, a], off.clone()),
        accepted(2)
    );
    assert_eq!(
        forward.world.compute_checksum(),
        reversed.world.compute_checksum(),
        "a selection's order and repetition change nothing"
    );
    // Idempotent: units already off still count.
    assert_eq!(forward.command(ME, &[a, b], off.clone()), accepted(2));
    // The order queue is untouched (the move still runs).
    assert!(matches!(
        forward.world.entities[&a].order_queue.front(),
        Some(UnitOrder::Move { .. })
    ));
    assert_eq!(queue_before.len(), 1);
    // Shift behaves as a plain switch and enters no queue.
    forward.step(vec![PlayerCommand {
        player_id: ME,
        entities: vec![b],
        order: UnitOrder::SetAutocast {
            ability: AutocastKey::AttackDash,
            on: true,
        },
        queue: true,
    }]);
    assert!(forward.mask(b).is_on(0));
    assert!(forward.world.entities[&b]
        .order_queue
        .iter()
        .all(|order| !matches!(order, UnitOrder::SetAutocast { .. })));
    // None declaring the key.
    assert_eq!(
        forward.command(ME, &[p], off.clone()),
        Err(GameCommandError::Autocast(AutocastRejection::NoAutocast))
    );
    let other_key = UnitOrder::SetAutocast {
        ability: AutocastKey::Morph {
            into: UnitTypeId(1),
        },
        on: false,
    };
    assert_eq!(
        forward.command(ME, &[a, b], other_key),
        Err(GameCommandError::Autocast(AutocastRejection::NoAutocast))
    );
    // The shared refusals.
    assert_eq!(
        forward.command(ME, &[foe], off.clone()),
        Err(GameCommandError::ForeignRecipient(foe))
    );
    assert_eq!(
        forward.command(ME, &[], off.clone()),
        Err(GameCommandError::EmptySelection)
    );
    forward.world.entities.get_mut(&b).expect("b").hp = SimScalar::ZERO;
    let refused = forward.command(ME, &[b], off);
    assert!(refused.is_err(), "a dead recipient is refused: {refused:?}");
}

/// P-9: a switch given for tick T acts on T's dash and on T's automatic morph.
#[test]
fn a_switch_acts_in_its_own_tick() {
    let mut duel = Duel::new(0, false, 14.5);
    // Three idle ticks bring the dasher inside the window (distance below 4).
    for _ in 0..3 {
        assert!(!duel.step().1);
    }
    assert_eq!(
        duel.arena
            .switch(&[duel.dasher], AutocastKey::AttackDash, true),
        accepted(1)
    );
    assert!(duel.dashing(), "T's dash");
    let mut gates = Gates::new(0);
    let key = gates.key();
    // Off on the very first tick: the first upkeep already sees it off.
    assert_eq!(gates.arena.switch(&[gates.gate], key, false), accepted(1));
    assert!(!gates.busy(), "T's automatic morph");
}

/// P-15: the view lists exactly the viewer's living, completed, uncarried declaring units with
/// their masks, sorted; never an enemy's; empty, and skipped in its serialization, without such
/// units.
#[test]
fn the_view_lists_the_viewers_switches() -> TestResult {
    let mut arena = Arena::new(0);
    let dasher_type = register_dasher(&mut arena.world, true);
    let plain_type = register_target(&mut arena.world);
    let p = arena.world.spawn_unit(plain_type, ME, at(14.0, 10.0))?;
    let empty = arena.view(ME);
    assert_eq!(empty.autocasts, []);
    assert!(!ron::to_string(&empty)?.contains("autocasts"));
    let b = arena.world.spawn_unit(dasher_type, ME, at(12.0, 10.0))?;
    let a = arena.world.spawn_unit(dasher_type, ME, at(10.0, 10.0))?;
    arena.world.spawn_unit(dasher_type, FOE, at(40.0, 40.0))?;
    assert_eq!(
        arena.switch(&[b], AutocastKey::AttackDash, false),
        accepted(1)
    );
    let view = arena.view(ME);
    let mut expected = vec![
        AutocastView {
            entity: a,
            on: AutocastMask::from_bits(1),
            locked: AutocastMask::NONE,
        },
        AutocastView {
            entity: b,
            on: AutocastMask::NONE,
            locked: AutocastMask::NONE,
        },
    ];
    expected.sort_by_key(|view| view.entity);
    assert_eq!(view.autocasts, expected);
    assert_eq!(view.autocast(b), Some(AutocastMask::NONE));
    assert_eq!(view.autocast(p), None);
    let foe_view = arena.view(FOE);
    assert_eq!(foe_view.autocasts.len(), 1, "the enemy sees only its own");
    assert!(foe_view
        .autocasts
        .iter()
        .all(|v| v.entity != a && v.entity != b));
    arena.world.entities.get_mut(&a).ok_or("a")?.hp = SimScalar::ZERO;
    arena.world.entities.get_mut(&b).ok_or("b")?.is_completed = false;
    assert!(
        arena.view(ME).autocasts.is_empty(),
        "dead and unfinished units are left out"
    );
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// Amendment 1 (B-306): the acquisition exclusion and its switch.
// ---------------------------------------------------------------------------------------------

/// The scratch excluder's weapon: a melee suicide burst (range 0.25, 16 damage, every 15 ticks)
/// whose acquisition excludes structures and whose structure strike is 80, armour ignored.
fn burst() -> WeaponSpec {
    WeaponSpec {
        name: "AutocastTestBurst".to_string(),
        acquire_excludes: AttributeFlags::STRUCTURE,
        max_range: SimScalar::from_num(0.25),
        range_slop: SimScalar::ONE,
        allowed_movement: sim_types::AllowedMovement::Moving,
        base_damage: SimScalar::from_num(16),
        period_ticks: 15,
        suicide_on_attack: true,
        structure_strike: Some(sim_types::StructureStrike {
            damage: SimScalar::from_num(80),
            upgrade_per_level: SimScalar::from_num(5),
            ignores_armor: true,
        }),
        melee: true,
        ..blades()
    }
}

/// The scratch excluder: [`burst`], scan range 5, and its `AcquireExcluded` autocast with the
/// given default. With `exclusion` false the weapon excludes nothing and the archetype declares
/// no autocast: the control of A-4's ranking.
fn register_excluder(world: &mut SimWorld, on_at_creation: bool, exclusion: bool) -> UnitTypeId {
    let slug = if exclusion {
        "autocast_test_excluder"
    } else {
        "autocast_test_control"
    };
    register_mobile(world, slug, |arch| {
        arch.ground_weapon = None;
        arch.air_weapon = None;
        arch.scan_range = SimScalar::from_num(5);
        arch.attack_target_priority = 20;
        arch.acquire_level = sim_core::catalog::AcquireLevel::Offensive;
        if exclusion {
            arch.weapon = Some(burst());
            arch.capabilities.autocasts = vec![AutocastSpec {
                toggle: Some(sim_types::ToggleNames {
                    enable: "Enable".to_owned(),
                    disable: "Disable".to_owned(),
                }),
                ..autocast(AutocastSource::AcquireExcluded, on_at_creation)
            }];
        } else {
            arch.weapon = Some(WeaponSpec {
                acquire_excludes: AttributeFlags::empty(),
                ..burst()
            });
        }
    })
}

/// A scratch structure cloned from the first shipped structure that needs no power and trains
/// nothing: 1000 life, life armour 3, no regeneration, attack target priority 50 (above the
/// units'), changed by `edit`.
fn register_structure(
    world: &mut SimWorld,
    slug: &str,
    edit: impl FnOnce(&mut UnitArchetype),
) -> UnitTypeId {
    let base = world
        .catalog
        .archetypes()
        .find(|arch| {
            matches!(arch.shape, ShapeKind::BuildingDome { .. })
                && arch.capabilities.power_user.is_none()
                && arch.trains_units.is_empty()
                && arch.weapon.is_none()
                && arch.capabilities.larva.is_none()
                && arch.capabilities.creep_source.is_none()
                && arch.capabilities.hangar.is_none()
        })
        .expect("a shipped structure needing no power")
        .clone();
    register_clone(world, &base, slug, |arch| {
        arch.capabilities.morphs.clear();
        arch.capabilities.power_sources.clear();
        arch.capabilities.warp_train = None;
        arch.capabilities.autocasts.clear();
        arch.researches_upgrades.clear();
        arch.morph_only = false;
        arch.max_hp = SimScalar::from_num(1000);
        arch.max_shields = SimScalar::ZERO;
        arch.shield_regen_per_tick = SimScalar::ZERO;
        arch.shield_regen_delay_ticks = None;
        arch.hp_regen_per_tick = SimScalar::ZERO;
        arch.life_armor = SimScalar::from_num(3);
        arch.attack_target_priority = 50;
        edit(arch);
    })
}

/// The passive scratch wall.
fn register_wall(world: &mut SimWorld) -> UnitTypeId {
    register_structure(world, "autocast_test_wall", |_| {})
}

/// The armed scratch tower: [`blades`] on a turret (a structure does not turn), reaching 6 in
/// every direction, scanning 6.
fn register_tower(world: &mut SimWorld) -> UnitTypeId {
    register_structure(world, "autocast_test_tower", |arch| {
        arch.weapon = Some(WeaponSpec {
            max_range: SimScalar::from_num(6),
            firing_arc: SimAngle::DEG_180,
            acquire_arc: SimAngle::DEG_180,
            has_turret: true,
            turret_turn_rate: SimAngle::DEG_180,
            ..blades()
        });
        arch.scan_range = SimScalar::from_num(6);
    })
}

/// A world with a structure of `FOE` whose footprint starts at cell (30, 30), and its centre
/// and radius in world units.
struct Siege {
    arena: Arena,
    structure: EntityId,
    centre: SimVec2,
    radius: SimScalar,
}

impl Siege {
    fn new(rotation: u32, register: impl FnOnce(&mut SimWorld) -> UnitTypeId) -> Self {
        let mut arena = Arena::new(rotation);
        let kind = register(&mut arena.world);
        let structure = arena
            .world
            .spawn_structure(kind, FOE, 30, 30)
            .expect("spawn the structure");
        let centre = arena.world.entities[&structure].position;
        let radius = arena.world.catalog.get(kind).expect("row").collision_radius;
        Self {
            arena,
            structure,
            centre,
            radius,
        }
    }

    /// The point `gap` world units west of the structure's edge for a unit of radius 0.5,
    /// shifted `dy` along y.
    fn west(&self, gap: f64, dy: f64) -> SimVec2 {
        let offset = self.radius + SimScalar::from_num(0.5) + SimScalar::from_num(gap);
        SimVec2::new(
            self.centre.x - offset,
            self.centre.y + SimScalar::from_num(dy),
        )
    }

    fn spawn(&mut self, kind: UnitTypeId, owner: PlayerId, position: SimVec2) -> EntityId {
        self.arena
            .world
            .spawn_unit(kind, owner, position)
            .expect("spawn a unit")
    }

    fn structure_hp(&self) -> SimScalar {
        self.arena.world.entities[&self.structure].hp
    }

    fn front(&self, id: EntityId) -> Option<UnitOrder> {
        self.arena
            .world
            .entities
            .get(&id)
            .and_then(|unit| unit.order_queue.front().cloned())
    }

    /// Whether `id`'s front order is an attack on the structure.
    fn attacks_structure(&self, id: EntityId) -> bool {
        matches!(
            self.front(id),
            Some(UnitOrder::AttackTarget { target, .. }) if target == self.structure
        )
    }

    fn alive(&self, id: EntityId) -> bool {
        self.arena
            .world
            .entities
            .get(&id)
            .is_some_and(sim_core::Entity::is_alive)
    }

    fn checksum(&self) -> u64 {
        self.arena.world.compute_checksum()
    }
}

/// The holding passive target of `FOE` at `position`.
fn spawn_target(siege: &mut Siege, position: SimVec2) -> EntityId {
    let kind = register_target(&mut siege.arena.world);
    let target = siege.spawn(kind, FOE, position);
    siege
        .arena
        .world
        .entities
        .get_mut(&target)
        .expect("target")
        .issue_order(UnitOrder::HoldPosition, false)
        .expect("hold admitted");
    target
}

/// A-1: switched off (the default), an idle excluder 2 from an enemy structure, and an
/// attack-moving one walking past it, never acquire it in 500 ticks: no attack on it, no damage
/// to it; the attack-mover walks on to its point. A-12: one checksum under rotations 0, 1, 7.
#[test]
fn an_excluder_switched_off_ignores_structures() {
    rotation_free(|rotation| {
        let mut siege = Siege::new(rotation, register_wall);
        let kind = register_excluder(&mut siege.arena.world, false, true);
        let idle = siege.spawn(kind, ME, siege.west(2.0, 0.0));
        let walker = siege.spawn(kind, ME, siege.west(6.0, -4.0));
        // East of the structure: past its far edge by 6 more than its diameter.
        let goal = SimVec2::new(
            siege.centre.x + siege.radius + SimScalar::from_num(8),
            siege.centre.y - SimScalar::from_num(4),
        );
        siege
            .arena
            .order(&[walker], UnitOrder::AttackMove { target: goal });
        let full = siege.structure_hp();
        for tick in 0..500 {
            siege.arena.idle(1);
            assert!(
                !siege.attacks_structure(idle) && !siege.attacks_structure(walker),
                "tick {tick}: no automatic attack on the structure"
            );
        }
        assert_eq!(siege.structure_hp(), full, "the structure is never struck");
        assert!(siege.alive(idle) && siege.alive(walker));
        let reached = siege.arena.world.entities[&walker].position.distance(goal);
        assert!(
            reached < SimScalar::from_num(1),
            "the attack-mover reaches its point ({reached})"
        );
        siege.checksum()
    });
}

/// A-2: switched off, with an enemy unit and a structure in scan range, it acquires the unit,
/// though the structure is nearer and of higher attack target priority; the structure is never
/// struck.
#[test]
fn an_excluder_takes_the_unit_over_the_structure() {
    rotation_free(|rotation| {
        let mut siege = Siege::new(rotation, register_wall);
        let kind = register_excluder(&mut siege.arena.world, false, true);
        let excluder = siege.spawn(kind, ME, siege.west(1.5, 0.0));
        let unit_at = siege.west(5.0, 0.0);
        let target = spawn_target(&mut siege, unit_at);
        let full = siege.structure_hp();
        siege.arena.idle(1);
        assert_eq!(
            siege.front(excluder),
            Some(UnitOrder::AttackTarget {
                target,
                origin: sim_types::AttackOrigin::Acquired
            }),
            "the unit is acquired"
        );
        for _ in 0..200 {
            siege.arena.idle(1);
            assert!(!siege.attacks_structure(excluder));
        }
        assert!(!siege.alive(excluder), "it detonated on the unit");
        assert!(
            siege.arena.world.entities[&target].hp < siege.arena.world.entities[&target].max_hp,
            "the unit took the burst"
        );
        assert_eq!(siege.structure_hp(), full, "the structure is never struck");
        siege.checksum()
    });
}

/// A-3 (B-306's verify): switched off, a player's attack on a structure walks, detonates and
/// deals the structure strike, 80, armour (3) ignored; the order is kept throughout.
#[test]
fn an_explicit_attack_on_a_structure_detonates() {
    rotation_free(|rotation| {
        let mut siege = Siege::new(rotation, register_wall);
        let kind = register_excluder(&mut siege.arena.world, false, true);
        let excluder = siege.spawn(kind, ME, siege.west(4.0, 0.0));
        let full = siege.structure_hp();
        let structure = siege.structure;
        siege.arena.order(&[excluder], UnitOrder::attack(structure));
        let mut ticks = 0;
        while siege.alive(excluder) {
            assert_eq!(
                siege.front(excluder),
                Some(UnitOrder::attack(structure)),
                "the order is never dropped"
            );
            siege.arena.idle(1);
            ticks += 1;
            assert!(ticks < 300, "it detonates within 300 ticks");
        }
        assert_eq!(full - siege.structure_hp(), SimScalar::from_num(80));
        siege.checksum()
    });
}

/// A-4: switched on, the world of A-1 acquires the structure and detonates on it (80); with a
/// unit and a structure in scan range the choice is the ordinary ranking, the one a weapon
/// without the exclusion makes (here the structure: its priority is higher).
#[test]
fn switched_on_it_acquires_structures() {
    rotation_free(|rotation| {
        let mut siege = Siege::new(rotation, register_wall);
        let kind = register_excluder(&mut siege.arena.world, true, true);
        let idle = siege.spawn(kind, ME, siege.west(2.0, 0.0));
        let full = siege.structure_hp();
        siege.arena.idle(1);
        assert!(siege.attacks_structure(idle), "the structure is acquired");
        siege.arena.idle(200);
        assert!(!siege.alive(idle));
        assert_eq!(full - siege.structure_hp(), SimScalar::from_num(80));
        siege.checksum()
    });
    let first_choice = |exclusion: bool| {
        let mut siege = Siege::new(0, register_wall);
        let kind = register_excluder(&mut siege.arena.world, true, exclusion);
        let unit = siege.spawn(kind, ME, siege.west(1.5, 0.0));
        let unit_at = siege.west(5.0, 0.0);
        let target = spawn_target(&mut siege, unit_at);
        siege.arena.idle(1);
        let chosen = match siege.front(unit) {
            Some(UnitOrder::AttackTarget { target: chosen, .. }) => Some(chosen),
            _ => None,
        };
        (chosen, siege.structure, target)
    };
    let (on, structure, _) = first_choice(true);
    let (control, control_structure, _) = first_choice(false);
    assert_eq!(on, Some(structure), "switched on, the higher priority wins");
    assert_eq!(
        control,
        Some(control_structure),
        "as a weapon without the exclusion chooses"
    );
}

/// A-5 (Q0199 (a), answered): switched off while running at a structure under an automatic
/// attack, the next acquisition drops the attack (an attack-move resumes) or engages the best
/// unit candidate; an explicit attack in the same state continues and detonates.
#[test]
fn switching_off_drops_an_automatic_structure_attack() {
    rotation_free(|rotation| {
        let mut siege = Siege::new(rotation, register_wall);
        let kind = register_excluder(&mut siege.arena.world, true, true);
        let mover = siege.spawn(kind, ME, siege.west(4.0, 0.0));
        let goal = siege.west(4.0, -20.0);
        siege
            .arena
            .order(&[mover], UnitOrder::AttackMove { target: goal });
        assert!(siege.attacks_structure(mover), "the structure is acquired");
        siege.arena.idle(2);
        assert!(siege.attacks_structure(mover), "still running at it");
        assert_eq!(
            siege
                .arena
                .switch(&[mover], AutocastKey::AcquireExcluded, false),
            accepted(1)
        );
        assert_eq!(
            siege.front(mover),
            Some(UnitOrder::AttackMove { target: goal }),
            "the attack is dropped in the switch's own tick; the attack-move resumes"
        );
        let full = siege.structure_hp();
        for _ in 0..200 {
            siege.arena.idle(1);
            assert!(!siege.attacks_structure(mover));
        }
        assert_eq!(siege.structure_hp(), full);
        siege.checksum()
    });
    rotation_free(|rotation| {
        let mut siege = Siege::new(rotation, register_wall);
        let kind = register_excluder(&mut siege.arena.world, true, true);
        let runner = siege.spawn(kind, ME, siege.west(2.0, 0.0));
        let unit_at = siege.west(6.0, 0.0);
        let target = spawn_target(&mut siege, unit_at);
        siege.arena.idle(1);
        assert!(
            siege.attacks_structure(runner),
            "switched on, the structure first"
        );
        assert_eq!(
            siege
                .arena
                .switch(&[runner], AutocastKey::AcquireExcluded, false),
            accepted(1)
        );
        assert_eq!(
            siege.front(runner),
            Some(UnitOrder::AttackTarget {
                target,
                origin: sim_types::AttackOrigin::Acquired
            }),
            "the best unit candidate replaces it"
        );
        siege.checksum()
    });
    rotation_free(|rotation| {
        let mut siege = Siege::new(rotation, register_wall);
        let kind = register_excluder(&mut siege.arena.world, true, true);
        let striker = siege.spawn(kind, ME, siege.west(4.0, 0.0));
        let structure = siege.structure;
        let full = siege.structure_hp();
        siege.arena.order(&[striker], UnitOrder::attack(structure));
        siege.arena.idle(2);
        assert_eq!(
            siege
                .arena
                .switch(&[striker], AutocastKey::AcquireExcluded, false),
            accepted(1)
        );
        assert_eq!(siege.front(striker), Some(UnitOrder::attack(structure)));
        siege.arena.idle(200);
        assert!(!siege.alive(striker), "the player's attack goes on");
        assert_eq!(full - siege.structure_hp(), SimScalar::from_num(80));
        siege.checksum()
    });
}

/// A-6: an idle excluder whose ally is struck by an enemy structure answers the call for help
/// only while switched on; switched off it never attacks the structure.
#[test]
fn help_is_answered_only_when_switched_on() {
    let answers = |rotation: u32, on: bool| {
        let mut siege = Siege::new(rotation, register_tower);
        let kind = register_excluder(&mut siege.arena.world, on, true);
        let plain = register_target(&mut siege.arena.world);
        // The ally stands 2.9 from the tower's edge, inside its reach (6); the excluder 3.6
        // further west, beyond the tower's reach and its own scan range (5) of the tower,
        // within the call radius (4, centre to centre) of the ally.
        let ally_at = siege.west(2.9, 0.0);
        let ally = siege.spawn(plain, ME, ally_at);
        let excluder = siege.spawn(kind, ME, siege.west(6.5, 0.0));
        let mut answered = false;
        for _ in 0..100 {
            siege.arena.idle(1);
            answered |= siege.attacks_structure(excluder);
        }
        let struck =
            siege.arena.world.entities[&ally].hp < siege.arena.world.entities[&ally].max_hp;
        assert!(struck, "premise: the tower strikes the ally");
        (answered, siege.checksum())
    };
    rotation_free(|rotation| {
        let (answered, sum) = answers(rotation, false);
        assert!(!answered, "switched off, the call is not answered");
        sum
    });
    rotation_free(|rotation| {
        let (answered, sum) = answers(rotation, true);
        assert!(answered, "switched on, the call is answered");
        sum
    });
}
