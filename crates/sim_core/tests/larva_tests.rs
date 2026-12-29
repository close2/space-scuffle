//! WP7 of plan `2026-12-02-morphs-larva-warpin-power`: larva, eggs and the Queen's inject
//! (5.0.14 `SpawnLarva`, `LarvaTrain`, `SpawnLarva` ability with `QueenSpawnLarvaTimer`,
//! `LarvaWander`, `DeathOffCreep`) as shipped catalog data.
//!
//! # Responsibility
//! Proves, on the shipped catalogs, the larva rules of plan D-8 to D-10 and D-14 with Amendment 1:
//! - Reference values: the spawner rule on the Hatchery, Lair and Hive analogues; the larva's
//!   body; the egg; every larva product's time, requirement, refund, cancel and hatch; the
//!   tech structures train none of them; the Queen's inject.
//! - The natural spawn: three larva 268 updates apart, then the timer stands while three stand,
//!   and runs again when one leaves.
//! - Injects: three larva released after 714 ticks, one per 4.464 ticks; stacked injects run
//!   back to back; the limit of 19 loses what would pass it; only a larva spawner takes one.
//! - Eggs: `Produce` on the spawner consumes its lowest-id larva, charges cost and supply at
//!   once and is refused without supply (never waiting) or without larva; a larva takes `Morph`
//!   directly; the egg hatches the product as a new unit on its spawner's rally after its exact
//!   time; a cancel refunds all and returns the supply, and the egg dies.
//! - The larva's life: it wanders within its leash and identically in two worlds; it touches no
//!   other unit; off creep it dies; after its spawner dies it keeps wandering.
//! - A Lair analogue keeps spawning while it morphs (V6).
//! - B-298: a larva refuses every player order but its morphs, with nothing changed, while it
//!   keeps wandering; a refused order and a morph to one larva in one tick commute.
//!
//! # How it fits
//! Rows are found by their `sc2_analogue` name, never by slug (charter §3.3), in the catalogs
//! loaded from `assets/catalog/` exactly as the game loads them. Behaviour is reached through
//! `SimWorld::step` and `PlayerCommand`; `SimWorld::spawn_larva` is the setup step for worlds
//! that start with larva.
//!
//! # Invariants
//! - `validate_supply_ledger` holds and no diagnostic is raised after every step.
//! - Times are simulation ticks (Normal seconds × 25 ÷ 1.4, exact).

use sim_core::economy::{GameCommandError, GameCommandReceipt};
use sim_core::production::{MorphAdmissionError, ProductionAdmissionError, ProductionReceipt};
use sim_core::{SimWorld, UnitArchetype, UnitCatalog};
use sim_map::{CliffLevel, GameMap, MapCell};
use sim_types::Supply;
use sim_types::{
    AbilityEffectSpec, EntityId, PlayerCommand, PlayerId, PlayerSlot, RallyTarget, ShapeKind,
    SimScalar, SimVec2, Tick, TickBundle, UnitOrder, UnitTypeId,
};
use std::error::Error;

type TestResult = Result<(), Box<dyn Error>>;

const ME: PlayerId = PlayerId(0);
const SIDE: u32 = 64;
/// The Hatchery analogue's minimum cell (a 5 × 5 footprint, centre 30.5, 40.5).
const HATCHERY_CELL: (u32, u32) = (28, 38);

/// The analogue of a row: its `sc2_analogue` up to the first " (".
fn analogue(archetype: &UnitArchetype) -> &str {
    archetype
        .sc2_analogue()
        .and_then(|analogue| analogue.split(" (").next())
        .unwrap_or_default()
}

fn by_analogue(catalog: &UnitCatalog, name: &str) -> Result<UnitTypeId, Box<dyn Error>> {
    Ok(catalog
        .archetypes()
        .find(|archetype| analogue(archetype) == name)
        .ok_or_else(|| format!("an archetype with the analogue {name}"))?
        .unit_type_id)
}

fn exact(normal_seconds: f64) -> SimScalar {
    SimScalar::from_num(normal_seconds * 25.0 / 1.4)
}

/// Whether two authored times agree to a millionth of a tick (the files write nine decimals).
fn near(left: SimScalar, right: SimScalar) -> bool {
    (left - right).abs() < SimScalar::from_num(0.000_001)
}

/// A flat world with the shipped catalogs, a rich player and a completed Hatchery analogue.
struct Field {
    world: SimWorld,
    hatchery: EntityId,
}

impl Field {
    fn new(seed: u64) -> Result<Self, Box<dyn Error>> {
        let directory =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/catalog");
        let catalogs = sim_core::catalog::RuntimeCatalogs::load_from_directory(directory)?;
        let map = GameMap::new(SIDE, SIDE, MapCell::default_ground(CliffLevel(0)))?;
        let mut world = SimWorld::with_catalogs(map, seed, catalogs.units, catalogs.upgrades)?;
        let resources = &mut world.player_resources[PlayerSlot::ALL[0]];
        resources.minerals = 10_000;
        resources.gas = 10_000;
        let kind = by_analogue(&world.catalog, "Hatchery")?;
        let hatchery = world.spawn_structure(kind, ME, HATCHERY_CELL.0, HATCHERY_CELL.1)?;
        Ok(Self { world, hatchery })
    }

    fn id(&self, name: &str) -> Result<UnitTypeId, Box<dyn Error>> {
        by_analogue(&self.world.catalog, name)
    }

    fn structure(&mut self, name: &str, cell: (u32, u32)) -> Result<EntityId, Box<dyn Error>> {
        let kind = self.id(name)?;
        Ok(self.world.spawn_structure(kind, ME, cell.0, cell.1)?)
    }

    fn unit(&mut self, name: &str, at: SimVec2) -> Result<EntityId, Box<dyn Error>> {
        let kind = self.id(name)?;
        Ok(self.world.spawn_unit(kind, ME, at)?)
    }

    fn step(&mut self, commands: Vec<PlayerCommand>) -> TestResult {
        self.world.step(&TickBundle {
            tick: Tick(self.world.current_tick + 1),
            commands,
            state_checksum: None,
        });
        self.world.validate_supply_ledger()?;
        assert_eq!(self.world.diagnostics(), [], "no diagnostic");
        Ok(())
    }

    fn idle(&mut self, updates: u32) -> TestResult {
        for _ in 0..updates {
            self.step(Vec::new())?;
        }
        Ok(())
    }

    fn command(&mut self, entity: EntityId, order: UnitOrder) -> TestResult {
        self.step(vec![PlayerCommand {
            player_id: ME,
            entities: vec![entity],
            order,
            queue: false,
        }])
    }

    /// Steps one tick with `Produce` of `product` to `spawner` and returns its outcome.
    fn produce(
        &mut self,
        spawner: EntityId,
        product: UnitTypeId,
    ) -> Result<Result<ProductionReceipt, ProductionAdmissionError>, Box<dyn Error>> {
        self.command(spawner, UnitOrder::Produce { unit_type: product })?;
        Ok(self
            .world
            .production_outcomes()
            .last()
            .ok_or("a production outcome")?
            .result
            .clone())
    }

    fn game_outcome(&self) -> Result<Result<GameCommandReceipt, GameCommandError>, Box<dyn Error>> {
        Ok(self
            .world
            .game_command_outcomes()
            .last()
            .ok_or("a game command outcome")?
            .result
            .clone())
    }

    /// The spawner's standing larva, in spawn order.
    fn larva(&self, spawner: EntityId) -> Vec<EntityId> {
        let Some(state) = self.world.entities[&spawner].larva() else {
            return Vec::new();
        };
        let kind = self.id("Larva").ok();
        state
            .larva
            .iter()
            .copied()
            .filter(|id| {
                self.world.entities.get(id).is_some_and(|e| {
                    e.is_alive() && !e.is_morphing() && Some(e.unit_type_id) == kind
                })
            })
            .collect()
    }

    /// Minerals, gas and supply used, the supply in half units.
    fn bank(&self) -> [u32; 3] {
        let resources = self.world.player_resources[PlayerSlot::ALL[0]];
        [
            resources.minerals,
            resources.gas,
            resources.supply_used.halves(),
        ]
    }

    /// Fills `spawner` with larva by the setup spawn until `count` stand.
    fn fill(&mut self, spawner: EntityId, count: usize) -> TestResult {
        while self.larva(spawner).len() < count {
            self.world
                .spawn_larva(spawner)?
                .ok_or("a place for a larva")?;
        }
        Ok(())
    }

    /// The index of the Queen analogue's inject ability.
    fn inject_index(&self) -> Result<u8, Box<dyn Error>> {
        let queen = self.world.catalog.get(self.id("Queen")?)?;
        let index = queen
            .abilities
            .iter()
            .position(|ability| ability.name == "Inject Larva")
            .ok_or("the Queen analogue injects")?;
        Ok(u8::try_from(index)?)
    }

    /// Spawns a Queen analogue beside `spawner` with `energy` and orders an inject; returns it.
    fn queen_injecting(
        &mut self,
        spawner: EntityId,
        energy: f32,
    ) -> Result<EntityId, Box<dyn Error>> {
        let at = self.world.entities[&spawner].position + SimVec2::from_i32(0, 4);
        let queen = self.unit("Queen", at)?;
        if let Some(entity) = self.world.entities.get_mut(&queen) {
            entity.energy = SimScalar::from_num(energy);
        }
        self.inject(queen, spawner)?;
        Ok(queen)
    }

    fn inject(&mut self, queen: EntityId, spawner: EntityId) -> TestResult {
        let ability_index = self.inject_index()?;
        self.command(
            queen,
            UnitOrder::CastAbility {
                ability_index,
                target_pos: None,
                target_entity: Some(spawner),
            },
        )
    }

    /// Steps until `spawner` holds `count` queued injects, at most `limit` updates; returns the
    /// tick it first did.
    fn until_injects(
        &mut self,
        spawner: EntityId,
        count: usize,
        limit: u32,
    ) -> Result<u32, Box<dyn Error>> {
        for _ in 0..limit {
            if self.world.entities[&spawner]
                .larva()
                .map_or(0, |s| s.injects.len())
                >= count
            {
                return Ok(self.world.current_tick);
            }
            self.step(Vec::new())?;
        }
        Err(format!("{count} injects within {limit} updates").into())
    }
}

/// 5.0.14's value of one larva product: its analogue, `LarvaTrain` time, requirement and line.
const PRODUCTS: [(&str, f64, Option<&str>, &str); 10] = [
    ("Drone", 17.0, None, "Train1, liberty AbilData:2481"),
    ("Overlord", 25.0, None, "Train3, :2490"),
    (
        "Zergling",
        24.0,
        Some("Spawning Pool"),
        "Train2, :2485 (two per egg, Q0178 (b))",
    ),
    ("Roach", 27.0, Some("Roach Warren"), "Train10, :2510"),
    ("Hydralisk", 33.0, Some("Hydralisk Den"), "Train4, :2494"),
    ("Mutalisk", 33.0, Some("Spire"), "Train5, :2498"),
    ("Corruptor", 40.0, Some("Spire"), "Train12, :2518"),
    ("Infestor", 50.0, Some("Infestation Pit"), "Train11, :2514"),
    (
        "Ultralisk",
        55.0,
        Some("Ultralisk Cavern"),
        "Train7, libertymulti :163",
    ),
    ("Viper", 40.0, Some("Hive"), "Train13, swarm :1312"),
];

/// Reference values (plan S6, S7, D-8, D-14): the spawner rule on the three town halls and the
/// larva and egg rows.
#[test]
fn the_shipped_larva_rows_follow_starcraft() -> TestResult {
    let field = Field::new(1)?;
    let catalog = &field.world.catalog;
    let larva = catalog.get(field.id("Larva")?)?;
    let egg = catalog.get(field.id("Egg")?)?;
    for town_hall in ["Hatchery", "Lair", "Hive"] {
        let row = catalog.get(field.id(town_hall)?)?;
        let spec = row.capabilities.larva.as_ref().ok_or("a spawner")?;
        assert_eq!(spec.larva, larva.unit_type_id, "{town_hall}");
        assert_eq!((spec.natural_cap, spec.limit), (3, 19), "MaxCount 3, 19");
        assert!(near(spec.period_ticks, exact(15.0)), "Delay 15");
        assert!(near(spec.release_ticks, exact(0.25)), "Delay 0.25");
        assert_eq!(spec.spawn_points.len(), 24, "24 offsets");
        assert_eq!(
            spec.spawn_points[0],
            SimVec2::from_i32(0, -4),
            "(0,-3) at range 1"
        );
        assert_eq!(spec.spawn_slop, SimScalar::ONE, "Slop 1");
        let trains: Vec<&str> = row
            .trains_units
            .iter()
            .filter_map(|slug| catalog.get_by_slug(slug))
            .map(analogue)
            .collect();
        assert_eq!(
            trains,
            ["Queen"],
            "{town_hall} queues only the Queen analogue"
        );
    }
    let body = larva.capabilities.larva_body.ok_or("a larva body")?;
    assert_eq!(body.wander_leash, SimScalar::ONE, "Leash 1");
    assert!(
        near(body.wander_range, SimScalar::from_num(0.6)),
        "Range 0.6"
    );
    assert!(near(body.wander_delay_ticks, exact(2.0)), "Delay 2");
    assert!(body.requires_creep, "Mover Creep, DeathOffCreep");
    assert!(
        near(body.creep_radius_bonus, SimScalar::from_num(0.365)),
        "RadiusBonus 0.365"
    );
    assert_eq!(larva.max_hp, SimScalar::from_i32(25), "LifeMax 25");
    assert_eq!(larva.life_armor, SimScalar::from_i32(10), "LifeArmor 10");
    assert_eq!(
        larva.collision_radius,
        SimScalar::from_num(0.125),
        "Radius 0.125"
    );
    assert!(
        near(
            larva.default_locomotion.max_speed,
            SimScalar::from_num(0.0315)
        ),
        "Speed 0.5625 x 0.056"
    );
    assert_eq!(egg.max_hp, SimScalar::from_i32(200), "Egg LifeMax 200");
    assert_eq!(egg.life_armor, SimScalar::from_i32(10), "Egg LifeArmor 10");
    assert_eq!(
        egg.default_locomotion.max_speed,
        SimScalar::ZERO,
        "an egg never walks"
    );
    assert_eq!(
        larva.collision_class, egg.collision_class,
        "the egg touches only larva"
    );
    assert!(larva.collision_class.is_some(), "a class of its own");
    Ok(())
}

/// Reference values (plan S7, S8, D-9, D-10): every larva product's `LarvaTrain` time,
/// requirement, refund, cancel and hatch, no structure trains one, and the Queen's inject.
#[test]
fn the_shipped_larva_products_and_inject_follow_starcraft() -> TestResult {
    let field = Field::new(1)?;
    let catalog = &field.world.catalog;
    let larva = catalog.get(field.id("Larva")?)?;
    let egg = catalog.get(field.id("Egg")?)?;
    for (name, seconds, requires, line) in PRODUCTS {
        let product = catalog.get(field.id(name)?)?;
        let spec = catalog
            .morph_spec(larva, product.unit_type_id)
            .ok_or(name)?;
        assert!(near(spec.ticks, exact(seconds)), "{name}: {line}");
        assert_eq!(
            spec.via.as_deref(),
            Some(egg.slug.as_str()),
            "{name}: MorphUnit Egg"
        );
        assert_eq!(spec.refund_percent, 100, "{name}: a train refunds all");
        assert!(spec.cancel_kills, "{name}: KillOnCancel");
        // Train2 lists the Zergling twice; every other train lists its unit once (plan
        // `2026-12-05-half-unit-supply` D-5).
        let count = if name == "Zergling" { 2 } else { 1 };
        assert_eq!(spec.count, count, "{name}: units per egg");
        assert_eq!(
            spec.hatch_range,
            Some(SimScalar::from_i32(4)),
            "{name}: Range 4"
        );
        let required: Vec<&str> = spec
            .requires_structures
            .iter()
            .filter_map(|slug| catalog.get_by_slug(slug))
            .map(analogue)
            .collect();
        assert_eq!(required, requires.into_iter().collect::<Vec<_>>(), "{name}");
        assert!(
            catalog
                .archetypes()
                .all(|a| !a.trains_units.iter().any(|slug| slug == &product.slug)),
            "{name} comes from larva alone"
        );
    }
    let queen = catalog.get(field.id("Queen")?)?;
    let inject = &queen.abilities[usize::from(field.inject_index()?)];
    assert_eq!(
        inject.energy_cost,
        SimScalar::from_i32(25),
        "Cost Vital Energy 25"
    );
    assert!(
        near(inject.cast_range, SimScalar::from_num(0.1)),
        "Range 0.1"
    );
    let filter = inject.target_filter.as_ref().ok_or("a target filter")?;
    assert!(filter.spawns_larva, "IsHatcheryLairOrHive");
    assert!(matches!(&inject.effect, AbilityEffectSpec::Effect(name) if name == "inject_larva"));
    Ok(())
}

/// D-8: three larva come 268 updates apart; the timer stands while three stand and runs on
/// from where it stood when one leaves.
#[test]
fn three_larva_spawn_268_ticks_apart_and_the_timer_stands_when_full() -> TestResult {
    let mut field = Field::new(2)?;
    let hatchery = field.hatchery;
    let mut arrivals = Vec::new();
    for _ in 0..1200 {
        let before = field.larva(hatchery).len();
        field.step(Vec::new())?;
        if field.larva(hatchery).len() > before {
            arrivals.push(field.world.current_tick);
        }
    }
    // 267.857 accumulated: on updates 268, 536 (carry 0.143) and 804 (carry 0.286).
    assert_eq!(arrivals, [268, 536, 804]);
    let state = field.world.entities[&hatchery].larva().ok_or("a spawner")?;
    let stood = state.spawn_progress;
    assert_eq!(
        stood,
        SimScalar::from_i32(804)
            - SimScalar::from_num(267.857_142_857_f64) * SimScalar::from_i32(3)
    );
    // One larva becomes an egg: the timer runs on from where it stood.
    let drone = field.id("Drone")?;
    let start = field.world.current_tick + 1;
    field.produce(hatchery, drone)?.map_err(|e| e.to_string())?;
    let mut next = None;
    for _ in 0..300 {
        let before = field.larva(hatchery).len();
        field.step(Vec::new())?;
        if field.larva(hatchery).len() > before {
            next = Some(field.world.current_tick);
            break;
        }
    }
    // The egg's tick counts: 0.429 + 267.43 more, the 268th update from the egg's.
    assert_eq!(next, Some(start + 267));
    Ok(())
}

/// D-10: an inject releases three larva after 714.286 ticks, one per 4.464 ticks; the natural
/// timer stands meanwhile (three stand).
#[test]
fn an_inject_releases_three_larva_after_714_ticks() -> TestResult {
    let mut field = Field::new(3)?;
    let hatchery = field.hatchery;
    field.fill(hatchery, 3)?;
    field.queen_injecting(hatchery, 25.0)?;
    let queued = field.until_injects(hatchery, 1, 200)?;
    let mut arrivals = Vec::new();
    for _ in 0..760 {
        let before = field.larva(hatchery).len();
        field.step(Vec::new())?;
        let now = field.larva(hatchery).len();
        if now > before {
            arrivals.push(field.world.current_tick - queued);
        }
    }
    // The inject expires on its 715th update (714.286); the releases come 4, 8 and 13 updates
    // later (4.464 accumulated from the expiring update: 5, 4.536 and 5.072).
    assert_eq!(arrivals, [719, 723, 728]);
    assert_eq!(field.larva(hatchery).len(), 6);
    let state = field.world.entities[&hatchery].larva().ok_or("a spawner")?;
    assert!(state.injects.is_empty() && state.pending_release == 0);
    Ok(())
}

/// D-10: a second inject cast while the first runs waits for it and starts after the stack
/// gap (5.0.14 `SpawnLarvaDelay`, 1.116 ticks): back to back.
#[test]
fn stacked_injects_run_back_to_back() -> TestResult {
    let mut field = Field::new(4)?;
    let hatchery = field.hatchery;
    let queen = field.queen_injecting(hatchery, 50.0)?;
    let first = field.until_injects(hatchery, 1, 200)?;
    field.inject(queen, hatchery)?;
    field.until_injects(hatchery, 2, 200)?;
    let mut expiries = Vec::new();
    let mut held = 2;
    for _ in 0..1500 {
        field.step(Vec::new())?;
        let now = field.world.entities[&hatchery]
            .larva()
            .map_or(0, |s| s.injects.len());
        if now < held {
            expiries.push(field.world.current_tick - first);
            held = now;
        }
    }
    // The first expires on the 715th update; the second, 714.286 + 1.116 with the first's
    // excess (0.714) carried, on the 715th after that.
    assert_eq!(expiries, [715, 1430]);
    Ok(())
}

/// D-8, D-10: injects raise the count to 19 at most; a release that would pass it is lost.
#[test]
fn the_limit_of_19_loses_what_would_pass_it() -> TestResult {
    let mut field = Field::new(5)?;
    let hatchery = field.hatchery;
    field.fill(hatchery, 17)?;
    assert!(field.world.spawn_larva(hatchery)?.is_some());
    assert_eq!(field.larva(hatchery).len(), 18);
    // Setup stops at the limit too.
    field.world.spawn_larva(hatchery)?.ok_or("the 19th")?;
    assert_eq!(field.world.spawn_larva(hatchery)?, None, "no 20th");
    // One larva becomes an egg (18 stand), then an inject releases three: one spawns, two are
    // lost at 19.
    let drone = field.id("Drone")?;
    field.produce(hatchery, drone)?.map_err(|e| e.to_string())?;
    field.queen_injecting(hatchery, 25.0)?;
    field.until_injects(hatchery, 1, 200)?;
    let (mut released, mut lost) = (0, 0);
    for _ in 0..760 {
        field.step(Vec::new())?;
        let stats = field.world.larva_phase_stats();
        released += stats.released;
        lost += stats.lost;
    }
    assert_eq!((released, lost), (1, 2));
    assert_eq!(field.larva(hatchery).len(), 19);
    Ok(())
}

/// D-10: the inject takes only a completed larva spawner of its own owner: the Queen analogue
/// spends no energy on a Spawning Pool analogue nor on an enemy's Hatchery analogue.
#[test]
fn only_a_larva_spawner_of_its_own_takes_an_inject() -> TestResult {
    let mut field = Field::new(6)?;
    let pool = field.structure("Spawning Pool", (10, 10))?;
    let kind = field.id("Hatchery")?;
    let enemy = field.world.spawn_structure(kind, PlayerId(1), 50, 10)?;
    for target in [pool, enemy] {
        let at = field.world.entities[&target].position + SimVec2::from_i32(0, 4);
        let queen = field.unit("Queen", at)?;
        field.inject(queen, target)?;
        field.idle(60)?;
        assert!(
            field.world.entities[&queen].energy >= SimScalar::from_i32(25),
            "no energy spent"
        );
        assert!(field.world.entities[&target]
            .larva()
            .is_none_or(|s| s.injects.is_empty()));
    }
    Ok(())
}

/// D-9: `Produce` on the spawner consumes its lowest-id larva, which becomes the egg at once
/// with the product's full price and supply taken; without supply or larva it is refused and
/// nothing changes; a larva also takes `Morph` directly.
#[test]
fn an_egg_takes_the_lowest_id_larva_and_charges_at_once() -> TestResult {
    let mut field = Field::new(7)?;
    let hatchery = field.hatchery;
    field.fill(hatchery, 3)?;
    let mut larva = field.larva(hatchery);
    larva.sort_unstable();
    let egg_kind = field.id("Egg")?;
    let drone = field.id("Drone")?;
    let bank = field.bank();
    let receipt = field.produce(hatchery, drone)?.map_err(|e| e.to_string())?;
    assert_eq!(receipt.producer, larva[0], "the lowest id");
    assert_eq!(field.world.entities[&larva[0]].unit_type_id, egg_kind);
    assert_eq!(
        field.bank(),
        [bank[0] - 50, bank[1], bank[2] + 2],
        "50 minerals, 1 supply (two halves)"
    );
    assert_eq!(receipt.job.total_ticks, 304, "17 Normal s, 303.571");
    // Supply: the Hatchery analogue provides 6; five Drone analogues fill it, and the next egg
    // is refused, never waiting, with nothing consumed or charged.
    for column in 0..5 {
        field.unit("Drone", SimVec2::from_i32(8 + 2 * column, 56))?;
    }
    let bank = field.bank();
    let refused = field.produce(hatchery, drone)?;
    assert!(matches!(
        refused,
        Err(ProductionAdmissionError::Larva(
            MorphAdmissionError::Supply { .. }
        ))
    ));
    assert_eq!(field.larva(hatchery).len(), 2, "no larva was consumed");
    assert_eq!(field.bank(), bank, "nothing was charged");
    // A larva takes the morph directly (a Zergling analogue needs its pool).
    field.unit("Overlord", SimVec2::from_i32(8, 50))?;
    let zergling = field.id("Zergling")?;
    field.command(larva[1], UnitOrder::Morph { into: zergling })?;
    assert!(matches!(
        field.game_outcome()?,
        Err(GameCommandError::Morph(
            MorphAdmissionError::MissingPrerequisite(_)
        ))
    ));
    field.structure("Spawning Pool", (10, 10))?;
    field.command(larva[1], UnitOrder::Morph { into: zergling })?;
    assert!(field.game_outcome()?.is_ok());
    assert_eq!(field.world.entities[&larva[1]].unit_type_id, egg_kind);
    // No larva left standing but one: consume it, then the spawner has none.
    field.produce(hatchery, drone)?.map_err(|e| e.to_string())?;
    assert!(matches!(
        field.produce(hatchery, drone)?,
        Err(ProductionAdmissionError::NoLarva(id)) if id == hatchery
    ));
    Ok(())
}

/// D-9: the egg hatches its product as a new unit after its exact time, on its spawner's rally,
/// the egg gone without a death and the supply kept; an Overlord analogue's supply arrives.
#[test]
fn an_egg_hatches_on_time_on_the_rally() -> TestResult {
    let mut field = Field::new(8)?;
    let hatchery = field.hatchery;
    field.fill(hatchery, 1)?;
    let rally = SimVec2::from_i32(50, 50);
    field.command(
        hatchery,
        UnitOrder::SetRally {
            target: RallyTarget::Point(rally),
            slot: None,
        },
    )?;
    let overlord = field.id("Overlord")?;
    let egg = field
        .produce(hatchery, overlord)?
        .map_err(|e| e.to_string())?
        .producer;
    let admitted = field.world.current_tick;
    let provided = field.world.player_resources[PlayerSlot::ALL[0]].supply_provided_total;
    let mut hatched = None;
    for _ in 0..500 {
        field.step(Vec::new())?;
        if !field.world.entities.contains_key(&egg) {
            hatched = Some(field.world.current_tick - admitted);
            break;
        }
    }
    // 25 Normal s = 446.429 ticks: the 447th update counting the admitting one.
    assert_eq!(hatched, Some(446));
    let child = field
        .world
        .entities
        .values()
        .find(|e| e.unit_type_id == overlord)
        .ok_or("the hatched unit")?;
    assert!(child.larva_of().is_none());
    assert_eq!(
        child.order_queue.front(),
        Some(&UnitOrder::Move { target: rally }),
        "the spawner's rally"
    );
    assert_eq!(
        Some(field.world.player_resources[PlayerSlot::ALL[0]].supply_provided_total),
        provided.checked_add(Supply::whole(8))
    );
    Ok(())
}

/// An egg whose own army stands shoulder to shoulder round it and its hall hatches on time all the
/// same: past the crowd, further out than its hatch range (seen in two matches: eggs that waited
/// for minutes until the army left).
#[test]
fn an_egg_amid_its_own_army_hatches_on_time() -> TestResult {
    let mut field = Field::new(9)?;
    let hatchery = field.hatchery;
    field.fill(hatchery, 1)?;
    let drone = field.id("Drone")?;
    let egg = field
        .produce(hatchery, drone)?
        .map_err(|e| e.to_string())?
        .producer;
    let admitted = field.world.current_tick;
    let at = field.world.entities[&egg].position;
    let hall = field.world.entities[&hatchery].position;
    let radius = field.world.catalog.get(drone)?.collision_radius;
    let quarters = |x, y| SimVec2::from_i32(x, y) * SimScalar::from_num(0.25);
    // A drone at every quarter of a world unit that is clear of the hall and of the drones before.
    let mut army: Vec<SimVec2> = Vec::new();
    for (x, y) in (-20..=20).flat_map(|x| (-20..=20).map(move |y| (x, y))) {
        let spot = at + quarters(x, y);
        let clear = SimScalar::from_num(2.5) + radius;
        let (x, y) = ((spot - hall).x.abs(), (spot - hall).y.abs());
        // The hall's corners are cut.
        if (x >= clear || y >= clear || x + y >= SimScalar::from_num(3.95))
            && army.iter().all(|&other| spot.distance(other) >= radius * 2)
        {
            field.unit("Drone", spot)?;
            army.push(spot);
        }
    }
    let last = field.world.entities.keys().next_back().copied();
    let larva = field.world.catalog.get(field.id("Larva")?)?;
    let spec = field
        .world
        .catalog
        .morph_spec(larva, drone)
        .ok_or("a morph")?;
    let (range, ticks) = (spec.hatch_range.ok_or("a hatch")?, spec.whole_ticks());
    field.idle(ticks - 1)?;
    assert_eq!(field.world.current_tick - admitted, ticks - 1);
    assert!(!field.world.entities.contains_key(&egg), "hatched on time");
    let child = field
        .world
        .entities
        .values()
        .find(|e| e.unit_type_id == drone && Some(e.id) > last)
        .ok_or("the hatched unit")?;
    let away = child.position.distance(at);
    assert!(away > range && away < SimScalar::from_i32(8), "{away:?}");
    Ok(())
}

/// Amendment 1, D-9 (V2): cancelling an egg returns the whole price and the supply, the egg
/// dies, and no larva comes back.
#[test]
fn cancelling_an_egg_refunds_all_and_loses_the_larva() -> TestResult {
    let mut field = Field::new(9)?;
    let hatchery = field.hatchery;
    field.fill(hatchery, 3)?;
    field.structure("Roach Warren", (10, 10))?;
    let roach = field.id("Roach")?;
    let bank = field.bank();
    let egg = field
        .produce(hatchery, roach)?
        .map_err(|e| e.to_string())?
        .producer;
    assert_eq!(field.bank(), [bank[0] - 75, bank[1] - 25, bank[2] + 4]);
    field.idle(100)?;
    field.command(egg, UnitOrder::CancelMorph)?;
    assert_eq!(
        field.game_outcome()?,
        Ok(GameCommandReceipt::Refunded {
            minerals: 75,
            gas: 25
        })
    );
    assert_eq!(field.bank(), bank);
    assert!(!field.world.entities.contains_key(&egg), "the egg died");
    assert_eq!(field.larva(hatchery).len(), 2, "no larva returns");
    Ok(())
}

/// The larva's positions, the final checksum and the walks started, of one wander run.
type WanderRun = (Vec<(EntityId, SimVec2)>, u64, u32);

/// D-14: larva wander within the leash of their spawn point, and two worlds with the same seed
/// wander identically.
#[test]
fn larva_wander_within_their_leash_identically() -> TestResult {
    let run = || -> Result<WanderRun, Box<dyn Error>> {
        let mut field = Field::new(10)?;
        let hatchery = field.hatchery;
        field.fill(hatchery, 6)?;
        let mut walked = 0;
        for _ in 0..1000 {
            field.step(Vec::new())?;
            walked += field.world.larva_phase_stats().walked;
            for id in field.larva(hatchery) {
                let larva = &field.world.entities[&id];
                let link = larva.larva_of().ok_or("a link")?;
                // The leash bounds every drawn point; a fellow larva (larva touch larva) may nudge
                // a body by less than its radius past it.
                let away = (larva.position - link.anchor).length();
                assert!(
                    away <= SimScalar::ONE + SimScalar::from_num(0.125),
                    "within the leash: {id:?} {away}"
                );
            }
        }
        let positions = field
            .larva(hatchery)
            .into_iter()
            .map(|id| (id, field.world.entities[&id].position))
            .collect();
        Ok((positions, field.world.compute_checksum(), walked))
    };
    let (first, checksum, walked) = run()?;
    let (second, again, _) = run()?;
    assert!(walked > 6 * 10, "every larva walked many times: {walked}");
    assert_eq!(first, second);
    assert_eq!(checksum, again);
    Ok(())
}

/// D-14: a larva's body touches no other unit: a unit standing on it is not pushed, and the
/// larva keeps its place.
#[test]
fn a_larva_touches_no_other_unit() -> TestResult {
    let mut field = Field::new(11)?;
    let hatchery = field.hatchery;
    let larva = field.world.spawn_larva(hatchery)?.ok_or("a larva")?;
    let at = field.world.entities[&larva].position;
    let drone = field.unit("Drone", at)?;
    field.command(drone, UnitOrder::HoldPosition)?;
    for _ in 0..30 {
        field.step(Vec::new())?;
        let (a, b) = (&field.world.entities[&larva], &field.world.entities[&drone]);
        if (a.position - b.position).length() > SimScalar::from_num(0.5) {
            break;
        }
    }
    assert_eq!(
        field.world.entities[&drone].position, at,
        "the drone was not pushed"
    );
    Ok(())
}

/// §11: a larva off creep dies; a larva whose spawner died keeps wandering on its leash (D-8).
#[test]
fn a_larva_dies_off_creep_and_outlives_its_spawner() -> TestResult {
    let mut field = Field::new(12)?;
    let hatchery = field.hatchery;
    field.fill(hatchery, 2)?;
    let larva = field.larva(hatchery);
    // Carried off creep: the far corner has none.
    field
        .world
        .entities
        .get_mut(&larva[0])
        .ok_or("a larva")?
        .position = SimVec2::from_i32(2, 2);
    field.step(Vec::new())?;
    assert!(
        !field.world.entities.contains_key(&larva[0]),
        "died off creep"
    );
    // The spawner dies; its creep recedes only slowly, and the other larva wanders on.
    field
        .world
        .entities
        .get_mut(&hatchery)
        .ok_or("the spawner")?
        .hp = SimScalar::ZERO;
    field.idle(100)?;
    let survivor = &field.world.entities[&larva[1]];
    let link = survivor.larva_of().ok_or("a link")?;
    assert_eq!(link.spawner, hatchery);
    assert!((survivor.position - link.anchor).length() <= SimScalar::from_num(1.01));
    Ok(())
}

/// B-282 (5.0.14 `Mover Creep`): a larva's own wander never leaves creep. Two Hatchery
/// analogues' grown creep leaves a strip two cells wide between them; a larva carried onto the
/// far patch, within its reach of creep but beyond its leash, draws points pulled back towards its
/// anchor, across the strip. It never takes such a walk: it stays alive and within its reach of
/// creep on every tick, and the larva that stayed home still wanders.
#[test]
fn a_larva_never_wanders_across_ground_without_creep() -> TestResult {
    let mut field = Field::new(14)?;
    let hatchery = field.hatchery;
    // Anchor cells (30, 40) and (59, 40); grown masks 13 cells wide each side on the anchor row.
    field.structure("Hatchery", (57, 38))?;
    let creep = |field: &Field, x: u32| field.world.creep().field().has_creep(x, 40);
    assert!(
        creep(&field, 43) && creep(&field, 46),
        "both patches reach the strip"
    );
    assert!(
        !creep(&field, 44) && !creep(&field, 45),
        "the strip has no creep"
    );
    field.fill(hatchery, 2)?;
    let larva = field.larva(hatchery);
    let kind = field.world.catalog.get(field.id("Larva")?)?;
    let body = kind.capabilities.larva_body.ok_or("a larva body")?;
    let reach = kind.collision_radius + body.creep_radius_bonus;
    // Carried onto the far patch, 0.4 from its creep: alive where it stands.
    let carried = SimVec2::new(SimScalar::from_num(45.6), SimScalar::from_num(40.5));
    let entity = field.world.entities.get_mut(&larva[0]).ok_or("a larva")?;
    entity.position = carried;
    entity.pos_at_tick_start = carried;
    let mut walked = 0;
    for _ in 0..600 {
        field.step(Vec::new())?;
        let stats = field.world.larva_phase_stats();
        walked += stats.walked;
        assert_eq!(stats.died_off_creep, 0, "no larva died off creep");
        for &id in &larva {
            let at = field
                .world
                .entities
                .get(&id)
                .ok_or("the larva lives")?
                .position;
            assert!(
                field.world.creep().field().has_creep_near(at, reach),
                "{id:?} within its reach of creep at {at}"
            );
        }
    }
    assert!(walked > 5, "the larva at home still wanders: {walked}");
    Ok(())
}

/// Plan `2026-12-15-swarm-playable` P-12 (D-9, B-282; 5.0.14 `Mover Creep`): larva pushed by a
/// crowd of larva at a creep edge never end a tick without creep within their reach. Eight larva
/// are carried into one spot just inside the Hatchery analogue's creep edge (the cell at x = 43
/// has creep, x = 44 has none), so their contacts push some of them outwards; the contact phase
/// cuts those corrections back, and no larva dies.
#[test]
fn pushed_larva_stay_on_creep() -> TestResult {
    let mut field = Field::new(21)?;
    let hatchery = field.hatchery;
    let creep = |field: &Field, x: u32| field.world.creep().field().has_creep(x, 40);
    assert!(creep(&field, 43) && !creep(&field, 44), "the creep edge");
    field.fill(hatchery, 8)?;
    let larva = field.larva(hatchery);
    let kind = field.world.catalog.get(field.id("Larva")?)?;
    let body = kind.capabilities.larva_body.ok_or("a larva body")?;
    let reach = kind.collision_radius + body.creep_radius_bonus;
    for (index, &id) in larva.iter().enumerate() {
        let offset = SimScalar::from_num(0.01) * i32::try_from(index)?;
        let at = SimVec2::new(
            SimScalar::from_num(43.6) + offset,
            SimScalar::from_num(40.5),
        );
        let entity = field.world.entities.get_mut(&id).ok_or("a larva")?;
        entity.position = at;
        entity.pos_at_tick_start = at;
    }
    let mut holds = 0;
    for _ in 0..200 {
        field.step(Vec::new())?;
        holds += field.world.contact_creep_holds();
        assert_eq!(
            field.world.larva_phase_stats().died_off_creep,
            0,
            "no larva died"
        );
        for &id in &larva {
            let at = field
                .world
                .entities
                .get(&id)
                .ok_or("the larva lives")?
                .position;
            assert!(
                field.world.creep().field().has_creep_near(at, reach),
                "{id:?} within its reach of creep at {at}"
            );
        }
    }
    assert!(holds > 0, "some push was held to creep");
    Ok(())
}

/// Plan `2026-12-15-swarm-playable` P-12 (D-9, V-5): a larva carried off creep by Abduct is not
/// held to creep (a forced displacement), and dies off creep as in 5.0.14 (`DeathOffCreep`).
#[test]
fn carried_larva_die_off_creep() -> TestResult {
    let mut field = Field::new(22)?;
    let hatchery = field.hatchery;
    field.fill(hatchery, 1)?;
    let larva = field.larva(hatchery)[0];
    let start = SimVec2::new(SimScalar::from_num(43.4), SimScalar::from_num(40.5));
    let entity = field.world.entities.get_mut(&larva).ok_or("a larva")?;
    entity.position = start;
    entity.pos_at_tick_start = start;
    // The Viper analogue stands off creep, within Abduct's range of the larva.
    let viper = field.unit(
        "Viper",
        SimVec2::new(SimScalar::from_num(50.5), SimScalar::from_num(40.5)),
    )?;
    assert!(
        !field.world.creep().field().has_creep(50, 40),
        "the caster is off creep"
    );
    let caster = field.world.entities.get_mut(&viper).ok_or("the caster")?;
    caster.energy = SimScalar::from_num(200);
    let kind = field.world.entities[&viper].unit_type_id;
    let ability = field
        .world
        .catalog
        .get(kind)?
        .abilities
        .iter()
        .position(|ability| {
            matches!(ability.effect, AbilityEffectSpec::Effect(_)) && ability.name == "Abduct"
        })
        .ok_or("the Viper analogue's Abduct")?;
    assert!(field
        .world
        .execute_ability(viper, u8::try_from(ability)?, None, Some(larva)));
    let mut died = 0;
    for _ in 0..80 {
        field.step(Vec::new())?;
        died += field.world.larva_phase_stats().died_off_creep;
        if !field.world.entities.contains_key(&larva) {
            break;
        }
    }
    assert_eq!(died, 1, "the carried larva died off creep");
    assert!(!field.world.entities.contains_key(&larva));
    Ok(())
}

/// V6: a Hatchery analogue keeps spawning larva while it morphs into a Lair analogue, and the
/// Lair analogue keeps them.
#[test]
fn a_lair_keeps_spawning_while_it_morphs() -> TestResult {
    let mut field = Field::new(13)?;
    let hatchery = field.hatchery;
    field.structure("Spawning Pool", (10, 10))?;
    let lair = field.id("Lair")?;
    field.command(hatchery, UnitOrder::Morph { into: lair })?;
    assert!(field.game_outcome()?.is_ok());
    field.idle(1000)?;
    assert_eq!(field.larva(hatchery).len(), 3, "spawned while morphing");
    field.idle(429)?;
    assert_eq!(field.world.entities[&hatchery].unit_type_id, lair);
    assert_eq!(
        field.larva(hatchery).len(),
        3,
        "the Lair analogue keeps them"
    );
    let shape = &field.world.catalog.get(lair)?.shape;
    assert!(matches!(shape, ShapeKind::BuildingDome { .. }));
    Ok(())
}

/// Every order a player could give that is neither a morph nor a morph cancel, aimed where it
/// needs a target at `friend` or near `at`.
fn non_morph_orders(friend: EntityId, at: SimVec2, product: UnitTypeId) -> Vec<UnitOrder> {
    vec![
        UnitOrder::Idle,
        UnitOrder::Move { target: at },
        UnitOrder::AttackMove { target: at },
        UnitOrder::attack(friend),
        UnitOrder::Follow {
            target: friend,
            kind: sim_types::FollowKind::Move,
        },
        UnitOrder::Stop,
        UnitOrder::HoldPosition,
        UnitOrder::UseStim,
        UnitOrder::ReturnCargo,
        UnitOrder::UnloadAll,
        UnitOrder::HangarBuild,
        UnitOrder::SetCreepGeneration { on: true },
        UnitOrder::Produce { unit_type: product },
        UnitOrder::CancelProduction { job_index: 0 },
    ]
}

/// B-298: a larva takes no player order but its morphs (5.0.14: its one command is
/// `LarvaTrain`; Liquipedia *Larva (`LotV`)*, "Larvae cannot be directly controlled"). Every other
/// order, immediate or queued, is refused `MorphOrdersOnlyRecipient` and changes nothing: a twin
/// world given no command keeps the same checksum on every tick. In a mixed selection only the
/// larva is dropped. The larva keeps wandering within its leash, and its morph and the egg's
/// cancel are still admitted.
#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one scenario: the refusals, the mixed selection, the wander and the morph in turn"
)]
fn a_larva_refuses_every_order_but_its_morphs() -> TestResult {
    let mut commanded = Field::new(14)?;
    let mut twin = Field::new(14)?;
    let hatchery = commanded.hatchery;
    let at = SimVec2::from_i32(20, 50);
    let mut larva = Vec::new();
    for field in [&mut commanded, &mut twin] {
        field.fill(hatchery, 3)?;
        field.unit("Drone", at)?;
        larva = field.larva(hatchery);
        larva.sort_unstable();
    }
    let drone_kind = commanded.id("Drone")?;
    let friend = commanded
        .world
        .entities
        .values()
        .find(|e| e.unit_type_id == drone_kind)
        .map(|e| e.id)
        .ok_or("the drone")?;
    let body = commanded.world.catalog.get(commanded.id("Larva")?)?;
    assert!(body.capabilities.morph_orders_only, "the larva row says so");
    assert_eq!(
        body.stance_orders(None),
        sim_types::StanceOrders::NONE,
        "no Stop, Hold Position or A command"
    );
    let target = larva[0];
    let mut refused = 0;
    for queue in [false, true] {
        for order in non_morph_orders(friend, at + SimVec2::from_i32(4, 0), drone_kind) {
            commanded.step(vec![PlayerCommand {
                player_id: ME,
                entities: vec![target],
                order: order.clone(),
                queue,
            }])?;
            twin.step(Vec::new())?;
            assert_eq!(
                commanded.game_outcome()?,
                Err(GameCommandError::MorphOrdersOnlyRecipient(target)),
                "{order:?}, queued {queue}"
            );
            assert_eq!(
                commanded.world.compute_checksum(),
                twin.world.compute_checksum(),
                "{order:?} changed nothing"
            );
            refused += 1;
        }
    }
    assert_eq!(refused, 28);
    // A mixed selection: the drone takes the move, the larva is dropped.
    let walk = UnitOrder::Move {
        target: at + SimVec2::from_i32(6, 0),
    };
    for (field, entities) in [
        (&mut commanded, vec![target, friend]),
        (&mut twin, vec![friend]),
    ] {
        field.step(vec![PlayerCommand {
            player_id: ME,
            entities,
            order: walk.clone(),
            queue: false,
        }])?;
        let outcome = field
            .world
            .movement_outcomes()
            .last()
            .ok_or("a move outcome")?;
        assert_eq!(
            outcome
                .result
                .as_ref()
                .map(|receipt| receipt.recipient_count),
            Ok(1),
            "the drone alone"
        );
    }
    assert_eq!(
        commanded.world.compute_checksum(),
        twin.world.compute_checksum()
    );
    // The larva keep wandering, within their leash, as in the twin world.
    let mut walked = 0;
    for _ in 0..400 {
        commanded.step(Vec::new())?;
        twin.step(Vec::new())?;
        walked += commanded.world.larva_phase_stats().walked;
        assert_eq!(
            commanded.world.compute_checksum(),
            twin.world.compute_checksum()
        );
        for &id in &larva {
            let body = &commanded.world.entities[&id];
            let link = body.larva_of().ok_or("a link")?;
            let away = (body.position - link.anchor).length();
            assert!(
                away <= SimScalar::ONE + SimScalar::from_num(0.125),
                "{away}"
            );
        }
    }
    assert!(walked >= 3, "the wander runs: {walked}");
    // Its morph is still admitted, and the egg's cancel.
    commanded.command(larva[1], UnitOrder::Morph { into: drone_kind })?;
    assert!(commanded.game_outcome()?.is_ok());
    assert_eq!(
        commanded.world.entities[&larva[1]].unit_type_id,
        commanded.id("Egg")?
    );
    commanded.command(larva[1], UnitOrder::CancelMorph)?;
    assert!(commanded.game_outcome()?.is_ok());
    Ok(())
}

/// B-298: a refused larva order and an admitted morph to the same larva in one tick commute:
/// the move first (refused, a larva takes no move) or the morph first (the move then meets an
/// egg) leave the same world on every later tick.
#[test]
fn a_refused_larva_order_and_its_morph_commute() -> TestResult {
    let run = |move_first: bool| -> Result<Vec<u64>, Box<dyn Error>> {
        let mut field = Field::new(15)?;
        let hatchery = field.hatchery;
        field.fill(hatchery, 3)?;
        let mut larva = field.larva(hatchery);
        larva.sort_unstable();
        let drone = field.id("Drone")?;
        let order = |order: UnitOrder| PlayerCommand {
            player_id: ME,
            entities: vec![larva[0]],
            order,
            queue: false,
        };
        let walk = order(UnitOrder::Move {
            target: SimVec2::from_i32(20, 20),
        });
        let morph = order(UnitOrder::Morph { into: drone });
        let commands = if move_first {
            vec![walk, morph]
        } else {
            vec![morph, walk]
        };
        field.step(commands)?;
        let refusals: Vec<_> = field
            .world
            .game_command_outcomes()
            .iter()
            .filter_map(|outcome| outcome.result.clone().err())
            .collect();
        let expected = if move_first {
            GameCommandError::MorphOrdersOnlyRecipient(larva[0])
        } else {
            GameCommandError::MorphingRecipient(larva[0])
        };
        assert_eq!(refusals, [expected]);
        let mut checksums = vec![field.world.compute_checksum()];
        for _ in 0..300 {
            field.step(Vec::new())?;
            checksums.push(field.world.compute_checksum());
        }
        Ok(checksums)
    };
    assert_eq!(run(true)?, run(false)?);
    Ok(())
}

/// P-13 of plan `2026-12-15-swarm-playable` (the view half, D-10, B-281): the viewer's view lists
/// each standing larva with its spawner, in ID order; a larva's conjoined larva are exactly its
/// spawner's standing ones; an egg leaves the list and keeps its spawner's group short by one.
#[test]
fn the_view_lists_each_standing_larva_with_its_spawner() -> TestResult {
    let mut field = Field::new(11)?;
    let first = field.hatchery;
    let second = field.structure("Hatchery", (40, 40))?;
    field.fill(first, 2)?;
    field.fill(second, 3)?;
    let mut view = sim_types::PlayerView::default();
    field.world.write_player_view(ME, &mut view);
    let mut expected: Vec<(EntityId, EntityId)> = [first, second]
        .iter()
        .flat_map(|&spawner| {
            field
                .larva(spawner)
                .into_iter()
                .map(move |id| (id, spawner))
        })
        .collect();
    expected.sort_unstable();
    let listed: Vec<(EntityId, EntityId)> = view
        .larva
        .iter()
        .map(|larva| (larva.entity, larva.larva_of))
        .collect();
    assert_eq!(listed, expected);
    for spawner in [first, second] {
        let mut own = field.larva(spawner);
        own.sort_unstable();
        for &larva in &own {
            assert_eq!(view.larva_of(larva), Some(spawner));
            assert_eq!(view.conjoined_larva(larva).collect::<Vec<_>>(), own);
        }
    }
    assert_eq!(
        view.conjoined_larva(first).count(),
        0,
        "a spawner is no larva"
    );
    let drone = field.id("Drone")?;
    let receipt = field.produce(second, drone)?.map_err(|e| e.to_string())?;
    field.world.write_player_view(ME, &mut view);
    assert_eq!(view.larva_of(receipt.producer), None, "the egg is no larva");
    let remaining = field.larva(second);
    assert_eq!(remaining.len(), 2);
    assert_eq!(view.conjoined_larva(remaining[0]).count(), 2);
    Ok(())
}
