//! WP4 of plan `2026-12-02-morphs-larva-warpin-power`: the Swarm's morphs (5.0.14
//! `UpgradeToLair`, `UpgradeToHive`, `UpgradeToGreaterSpire`, `MorphToRavager`, `MorphToLurker`
//! and `MorphToBroodLord`) as shipped catalog data.
//!
//! # Responsibility
//! Proves that the shipped catalog makes the Lair, Hive, Greater Spire, Ravager, Lurker and Brood
//! Lord analogues reachable only by morph, with `StarCraft` II's values:
//! - Reference values (plan S2–S5): each morph's time in exact ticks and whole updates, its
//!   required structure, its cocoon (the S3 rows: life, armour, radius, flight and speed), its
//!   heal and movement, the default 75 % refund, and the targets' totals, so the increments are
//!   the game's morph prices; no structure trains a target.
//! - Per row: every morph pays its increment, takes its supply increment, passes its cocoon (a
//!   unit) or keeps its type while the queue job runs (a structure), and becomes its target with
//!   the same `EntityId` on its last update; the unit morphs end at full life (`PostMorphHeal`),
//!   and only the Brood Lord analogue's cocoon walks.
//! - The Lurker analogue's morph is refused without the Lurker Den analogue.
//! - A morph keeps the structure's tech: a Hive analogue meets a requirement of the Lair
//!   analogue (5.0.14 `TechAliasArray`), and the Lair, Hive and Greater Spire analogues train and
//!   research what their sources do.
//!
//! # How it fits
//! Rows are found by their `sc2_inspiration` or `sc2_analogue` name, never by slug (charter
//! §3.3), in the catalogs loaded from `assets/catalog/` exactly as the game loads them.
//! Behaviour is reached through `SimWorld::step` and `PlayerCommand`, as in
//! `command_hall_morph_tests.rs` (the Directorate's morphs, WP2) and `morph_tests.rs` (the morph
//! model on a test catalog, WP1).
//!
//! # Invariants
//! - `validate_supply_ledger` holds and no diagnostic is raised after every step.
//! - Times are simulation ticks (Normal seconds × 25 ÷ 1.4, exact); a morph takes
//!   `MorphSpec::whole_ticks` updates, the admitting update included (WP1 AB-4).

use sim_core::economy::{GameCommandError, GameCommandReceipt};
use sim_core::production::{MorphAdmissionError, ProductionAdmissionError};
use sim_core::{SimWorld, UnitArchetype, UnitCatalog, UpgradeCatalog};
use sim_map::{CliffLevel, GameMap, MapCell};
use sim_types::Supply;
use sim_types::{
    EntityId, MoverType, PlayerCommand, PlayerId, PlayerSlot, ShapeKind, SimScalar, SimVec2, Tick,
    TickBundle, UnitOrder, UnitTypeId,
};
use std::error::Error;

type TestResult = Result<(), Box<dyn Error>>;
type Outcome = Result<GameCommandReceipt, GameCommandError>;

const ME: PlayerId = PlayerId(0);
const SIDE: u32 = 64;

/// `StarCraft` II's values for one shipped Swarm morph.
struct Reference {
    /// The source's analogue.
    source: &'static str,
    /// The target's analogue.
    target: &'static str,
    /// The morph's `Stats` delay in Normal seconds.
    normal_seconds: f32,
    /// The whole updates the morph takes: the exact ticks rounded up.
    whole_ticks: u32,
    /// The analogue of the structure the morph requires.
    requires: &'static str,
    /// The increment's minerals, gas and supply (the morph's own price in 5.0.14).
    increment: [u32; 3],
    /// The cocoon's analogue, for a unit morph.
    cocoon: Option<&'static str>,
    /// Whether the cocoon walks (`AbilClassEnableArray CAbilMove`).
    mobile: bool,
    /// The 5.0.14 lines of the values.
    lines: &'static str,
}

const STRUCTURES: [Reference; 3] = [
    Reference {
        source: "Hatchery",
        target: "Lair",
        normal_seconds: 80.0,
        whole_ticks: 1429,
        requires: "Spawning Pool",
        increment: [150, 100, 0],
        cocoon: None,
        mobile: false,
        lines: "UpgradeToLair liberty AbilData:2293-2316 (HaveSpawningPool); voidmulti UnitData:650, :936",
    },
    Reference {
        source: "Lair",
        target: "Hive",
        normal_seconds: 100.0,
        whole_ticks: 1786,
        requires: "Infestation Pit",
        increment: [200, 150, 0],
        cocoon: None,
        mobile: false,
        lines: "UpgradeToHive liberty AbilData:2319-2342 (HaveInfestationPit); voidmulti UnitData:936, :697",
    },
    Reference {
        source: "Spire",
        target: "Greater Spire",
        normal_seconds: 100.0,
        whole_ticks: 1786,
        requires: "Hive",
        increment: [100, 150, 0],
        cocoon: None,
        mobile: false,
        lines: "UpgradeToGreaterSpire liberty AbilData:2345-2370 (HaveHive); UnitData:9062-9063, :9131-9132",
    },
];

const UNITS: [Reference; 4] = [
    Reference {
        source: "Roach",
        target: "Ravager",
        normal_seconds: 17.0,
        whole_ticks: 304,
        requires: "Roach Warren",
        increment: [25, 75, 1],
        cocoon: Some("Ravager Cocoon"),
        mobile: false,
        lines: "MorphToRavager void AbilData:216-240 (HaveBanelingNest2, the Roach's own \
                requirement), voidmulti :732-746; liberty UnitData:7231-7232, :1002-1003",
    },
    Reference {
        source: "Hydralisk",
        target: "Lurker",
        normal_seconds: 25.25,
        whole_ticks: 451,
        requires: "Lurker Den",
        increment: [50, 100, 1],
        cocoon: Some("Lurker Egg"),
        mobile: false,
        lines: "MorphToLurker void AbilData:245-269 (HaveLurkerDen), voidmulti :712-726; \
                liberty UnitData:7719-7720, :721-722",
    },
    Reference {
        source: "Corruptor",
        target: "Brood Lord",
        normal_seconds: 33.8332,
        whole_ticks: 605,
        requires: "Greater Spire",
        increment: [150, 150, 2],
        cocoon: Some("Brood Lord Cocoon"),
        mobile: true,
        lines: "MorphToBroodLord liberty AbilData:2524-2550 (HaveGreaterSpire; move and stop \
                enabled); UnitData:11155-11156, :11266-11267",
    },
    // Plan `2026-12-05-half-unit-supply` WP3 (Q0178 (b)): the increment is the Baneling's 50/25 and
    // half a supply less the Zergling's 25 and half a supply.
    Reference {
        source: "Zergling",
        target: "Baneling",
        normal_seconds: 20.0,
        whole_ticks: 358,
        requires: "Baneling Nest",
        increment: [25, 25, 0],
        cocoon: Some("Baneling Cocoon"),
        mobile: false,
        lines: "MorphToBaneling voidmulti AbilData:1695-1722 (HaveBanelingNest; SuppressMovement; \
                PostMorphHeal); liberty UnitData:7600, :7558, :9365-9366, :9315",
    },
];

/// One S3 cocoon row: life, armour, radius, whether it flies, and its speed per tick.
struct Cocoon {
    name: &'static str,
    life: f32,
    armour: f32,
    radius: f32,
    flying: bool,
    speed: f32,
}

const COCOONS: [Cocoon; 4] = [
    // RavagerCocoon: liberty UnitData:1086-1118 (LifeMax 100, LifeArmor 5, Radius 0.75, no Speed).
    Cocoon {
        name: "Ravager Cocoon",
        life: 100.0,
        armour: 5.0,
        radius: 0.75,
        flying: false,
        speed: 0.0,
    },
    // LurkerMPEgg: void UnitData:778-795 (LifeMax 100, LifeArmor 1, move removed), core Radius 0.5.
    Cocoon {
        name: "Lurker Egg",
        life: 100.0,
        armour: 1.0,
        radius: 0.5,
        flying: false,
        speed: 0.0,
    },
    // BroodLordCocoon: liberty UnitData:7958-8003 (LifeMax 200, LifeArmor 2, Radius 0.625, Mover
    // Fly, Speed 1.4062 = 0.0787 per tick).
    Cocoon {
        name: "Brood Lord Cocoon",
        life: 200.0,
        armour: 2.0,
        radius: 0.625,
        flying: true,
        speed: 0.0787,
    },
    // BanelingCocoon: liberty UnitData:7313-7353 (LifeMax 50, LifeArmor 2, Radius 0.375, Speed 2.5
    // suppressed by the morph: it never walks).
    Cocoon {
        name: "Baneling Cocoon",
        life: 50.0,
        armour: 2.0,
        radius: 0.375,
        flying: false,
        speed: 0.0,
    },
];

/// The analogue of a row: its `sc2_inspiration` or `sc2_analogue` up to the first " (".
fn analogue(archetype: &UnitArchetype) -> &str {
    archetype
        .sc2_analogue()
        .and_then(|analogue| analogue.split(" (").next())
        .unwrap_or_default()
}

fn load() -> Result<(UnitCatalog, UpgradeCatalog), Box<dyn Error>> {
    let directory = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/catalog");
    let catalogs = sim_core::catalog::RuntimeCatalogs::load_from_directory(directory)?;
    Ok((catalogs.units, catalogs.upgrades))
}

/// The row whose analogue is `name`.
fn by_analogue(catalog: &UnitCatalog, name: &str) -> Result<UnitTypeId, Box<dyn Error>> {
    Ok(catalog
        .archetypes()
        .find(|archetype| analogue(archetype) == name)
        .ok_or_else(|| format!("an archetype with the analogue {name}"))?
        .unit_type_id)
}

fn is_structure(archetype: &UnitArchetype) -> bool {
    matches!(archetype.shape, ShapeKind::BuildingDome { .. })
}

fn point(x: f32, y: f32) -> SimVec2 {
    SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(y))
}

/// A flat world with the shipped catalogs, a rich player and a completed Hatchery analogue (its
/// supply).
struct Field {
    world: SimWorld,
    /// The next free structure cell along the bottom row.
    next_cell: u32,
}

impl Field {
    fn new() -> Result<Self, Box<dyn Error>> {
        let (units, upgrades) = load()?;
        let map = GameMap::new(SIDE, SIDE, MapCell::default_ground(CliffLevel(0)))?;
        let world = SimWorld::with_catalogs(map, 43, units, upgrades)?;
        let mut field = Self {
            world,
            next_cell: 2,
        };
        let resources = &mut field.world.player_resources[PlayerSlot::ALL[0]];
        resources.minerals = 10_000;
        resources.gas = 10_000;
        field.structure("Hatchery")?;
        Ok(field)
    }

    fn id(&self, name: &str) -> Result<UnitTypeId, Box<dyn Error>> {
        by_analogue(&self.world.catalog, name)
    }

    /// Spawns a completed structure of the analogue `name` at the next free cell of the bottom
    /// rows, far from the units' column.
    fn structure(&mut self, name: &str) -> Result<EntityId, Box<dyn Error>> {
        let kind = self.id(name)?;
        let cell = self.next_cell;
        self.next_cell += 7;
        let (row, column) = (2 + (cell / 56) * 7, cell % 56);
        Ok(self.world.spawn_structure(kind, ME, column, row)?)
    }

    fn unit(&mut self, name: &str) -> Result<EntityId, Box<dyn Error>> {
        let kind = self.id(name)?;
        Ok(self.world.spawn_unit(kind, ME, point(32.0, 40.0))?)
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

    /// Steps one tick with `commands`, checks the ledger and the diagnostics, and returns the
    /// last game command outcome of the tick, if any.
    fn step(&mut self, commands: Vec<PlayerCommand>) -> Result<Option<Outcome>, Box<dyn Error>> {
        self.world.step(&TickBundle {
            tick: Tick(self.world.current_tick + 1),
            commands,
            state_checksum: None,
        });
        self.world.validate_supply_ledger()?;
        assert_eq!(self.world.diagnostics(), [], "no diagnostic");
        Ok(self
            .world
            .game_command_outcomes()
            .last()
            .map(|outcome| outcome.result.clone()))
    }

    fn idle(&mut self, updates: u32) -> TestResult {
        for _ in 0..updates {
            self.step(Vec::new())?;
        }
        Ok(())
    }

    fn order(&mut self, entity: EntityId, order: UnitOrder) -> Result<Outcome, Box<dyn Error>> {
        self.step(vec![PlayerCommand {
            player_id: ME,
            entities: vec![entity],
            order,
            queue: false,
        }])?
        .ok_or_else(|| "an outcome".into())
    }

    /// Steps one tick with a research order to `lab` and returns its production outcome.
    fn research(
        &mut self,
        lab: EntityId,
        upgrade: u32,
    ) -> Result<Result<(), ProductionAdmissionError>, Box<dyn Error>> {
        self.step(vec![PlayerCommand {
            player_id: ME,
            entities: vec![lab],
            order: UnitOrder::Research { upgrade },
            queue: false,
        }])?;
        Ok(self
            .world
            .production_outcomes()
            .last()
            .ok_or("a production outcome")?
            .result
            .clone()
            .map(|_| ()))
    }

    fn kind(&self, id: EntityId) -> UnitTypeId {
        self.world.entities[&id].unit_type_id
    }
}

/// Checks one reference's authored morph and target row against the shipped catalog.
fn check_reference(catalog: &UnitCatalog, reference: &Reference) -> TestResult {
    let source = catalog.get(by_analogue(catalog, reference.source)?)?;
    let target = catalog.get(by_analogue(catalog, reference.target)?)?;
    let required = catalog.get(by_analogue(catalog, reference.requires)?)?;
    let name = reference.target;
    let spec = catalog
        .morph_spec(source, target.unit_type_id)
        .ok_or_else(|| format!("a morph into the {name} analogue"))?;
    let exact = reference.normal_seconds * 25.0 / 1.4;
    assert!(
        (spec.ticks.to_f32() - exact).abs() < 0.001,
        "{name}: {} ticks, StarCraft II {exact} ({})",
        spec.ticks.to_f32(),
        reference.lines
    );
    assert_eq!(spec.whole_ticks(), reference.whole_ticks, "{name}");
    assert_eq!(
        spec.requires_structures,
        std::slice::from_ref(&required.slug),
        "{name} requires the {} analogue ({})",
        reference.requires,
        reference.lines
    );
    assert_eq!(spec.refund_percent, 75, "{name}: RefundFraction -0.75 (S1)");
    assert_eq!(spec.queue, is_structure(source), "{name}: D-6");
    assert_eq!(
        spec.heal_on_finish,
        !is_structure(source),
        "{name}: unit morphs heal (PostMorphHeal, S2), structure morphs do not (S4)"
    );
    assert_eq!(spec.mobile_while_morphing, reference.mobile, "{name}");
    assert!(!spec.cancel_kills && !spec.back_morph, "{name}");
    let cocoon = match reference.cocoon {
        Some(cocoon) => Some(catalog.get(by_analogue(catalog, cocoon)?)?.slug.clone()),
        None => None,
    };
    assert_eq!(spec.via, cocoon, "{name}: the cocoon (S3)");
    assert!(target.morph_only, "{name} is reached only by morph");
    let increment = UnitCatalog::morph_increment(source, target, spec.count)
        .ok_or_else(|| format!("an increment into {name}"))?;
    let [minerals, gas, supply] = reference.increment;
    assert_eq!(
        (increment.minerals, increment.gas, increment.supply),
        (minerals, gas, Supply::whole(supply)),
        "{name}: the morph's price ({})",
        reference.lines
    );
    assert!(
        catalog
            .archetypes()
            .all(|trainer| !trainer.trains_units.contains(&target.slug)),
        "no row trains {name}"
    );
    Ok(())
}

/// S2–S5: every Swarm morph is authored with `StarCraft` II's time, requirement, cocoon, heal,
/// movement and refund, and its target is morph-only at the game's totals.
#[test]
fn the_swarm_morphs_follow_starcraft() -> TestResult {
    let (catalog, _) = load()?;
    for reference in STRUCTURES.iter().chain(&UNITS) {
        check_reference(&catalog, reference)?;
    }
    // The totals of D-2: the Hatchery analogue is 275 (325 less the Drone's 50).
    let totals = [
        ("Hatchery", [275, 0]),
        ("Lair", [425, 100]),
        ("Hive", [625, 250]),
        ("Spire", [200, 200]),
        ("Greater Spire", [300, 350]),
        ("Ravager", [100, 100]),
        ("Lurker", [150, 150]),
        ("Brood Lord", [300, 250]),
        ("Baneling", [50, 25]),
    ];
    for (name, total) in totals {
        let row = catalog.get(by_analogue(&catalog, name)?)?;
        assert_eq!([row.mineral_cost, row.gas_cost], total, "{name}");
    }
    Ok(())
}

/// S3: the cocoon rows carry the game's life, armour, radius, flight and speed, cost nothing,
/// are trained by no row and are no showcase subject.
#[test]
fn the_cocoons_follow_starcraft() -> TestResult {
    let (catalog, _) = load()?;
    for cocoon in &COCOONS {
        let row = catalog.get(by_analogue(&catalog, cocoon.name)?)?;
        let name = cocoon.name;
        assert_eq!(row.max_hp.to_f32(), cocoon.life, "{name}: LifeMax");
        assert_eq!(row.life_armor.to_f32(), cocoon.armour, "{name}: LifeArmor");
        assert_eq!(
            row.collision_radius.to_f32(),
            cocoon.radius,
            "{name}: Radius"
        );
        assert_eq!(
            row.default_locomotion.mover_type == MoverType::Air,
            cocoon.flying,
            "{name}"
        );
        assert!(
            (row.default_locomotion.max_speed.to_f32() - cocoon.speed).abs() < 0.0001,
            "{name}: Speed"
        );
        assert_eq!(row.attack_target_priority, 10, "{name}: priority 10 (S3)");
        assert!(row.ground_weapon.is_none() && row.air_weapon.is_none());
        assert_eq!(
            (row.mineral_cost, row.gas_cost, row.supply_cost),
            (0, 0, Supply::ZERO),
            "{name}: the morph pays, not the cocoon"
        );
        assert!(!row.showcase_hero, "{name}: not a showcase subject");
        assert!(
            catalog
                .archetypes()
                .all(|trainer| !trainer.trains_units.contains(&row.slug)),
            "no row trains {name}"
        );
    }
    Ok(())
}

/// Every unit morph runs: it pays the increment and the supply, is its cocoon for its whole time
/// with the same id, and ends as the target at full life.
#[test]
fn each_unit_morph_runs_through_its_cocoon() -> TestResult {
    for reference in &UNITS {
        let mut f = Field::new()?;
        f.structure(reference.requires)?;
        let name = reference.target;
        let target = f.id(name)?;
        let cocoon = f.id(reference.cocoon.ok_or("a cocoon")?)?;
        let unit = f.unit(reference.source)?;
        f.idle(1)?;
        // Wounded to half: the heal at the end fills it (PostMorphHeal).
        {
            let entity = f.world.entities.get_mut(&unit).ok_or("the source")?;
            entity.hp = entity.max_hp / SimScalar::from_i32(2);
        }
        let before = f.bank();
        assert_eq!(
            f.order(unit, UnitOrder::Morph { into: target })?,
            Ok(GameCommandReceipt::Accepted { recipients: 1 }),
            "{name}"
        );
        let [minerals, gas, supply] = reference.increment;
        assert_eq!(
            f.bank(),
            [
                before[0] - minerals,
                before[1] - gas,
                before[2] + 2 * supply
            ],
            "{name}: the increment is paid and its supply taken at once (V3)"
        );
        assert_eq!(f.kind(unit), cocoon, "{name}: the source is its cocoon");
        f.idle(reference.whole_ticks - 2)?;
        assert_eq!(f.kind(unit), cocoon, "{name}: still a cocoon");
        f.idle(1)?;
        assert_eq!(
            f.kind(unit),
            target,
            "{name}: the same entity is the target"
        );
        let entity = &f.world.entities[&unit];
        assert_eq!(entity.hp, entity.max_hp, "{name}: healed at the end");
        assert_eq!(
            f.bank()[2],
            before[2] + 2 * supply,
            "{name}: the supply stays"
        );
    }
    Ok(())
}

/// Every structure morph runs as a queue job: it pays the increment, keeps the source's type for
/// its whole time and ends as the target with the same id.
#[test]
fn each_structure_morph_runs_as_a_queue_job() -> TestResult {
    for reference in &STRUCTURES {
        let mut f = Field::new()?;
        f.structure(reference.requires)?;
        let name = reference.target;
        let source_type = f.id(reference.source)?;
        let target = f.id(name)?;
        let source = f.structure(reference.source)?;
        let before = f.bank();
        assert_eq!(
            f.order(source, UnitOrder::Morph { into: target })?,
            Ok(GameCommandReceipt::Accepted { recipients: 1 }),
            "{name}"
        );
        let [minerals, gas, _] = reference.increment;
        assert_eq!(
            f.bank(),
            [before[0] - minerals, before[1] - gas, before[2]],
            "{name}: the increment is paid"
        );
        f.idle(reference.whole_ticks - 2)?;
        assert_eq!(f.kind(source), source_type, "{name}: still the source");
        f.idle(1)?;
        assert_eq!(
            f.kind(source),
            target,
            "{name}: the same entity is the target"
        );
        assert!(f.world.entities[&source].production_queue.is_empty());
    }
    Ok(())
}

/// D-5, S2: only the Brood Lord analogue's cocoon walks; the Ravager cocoon and the Lurker egg
/// refuse a move.
#[test]
fn only_the_brood_lord_cocoon_walks() -> TestResult {
    for reference in &UNITS {
        let mut f = Field::new()?;
        f.structure(reference.requires)?;
        let target = f.id(reference.target)?;
        let unit = f.unit(reference.source)?;
        f.idle(1)?;
        f.order(unit, UnitOrder::Morph { into: target })?
            .map_err(|error| format!("{error}"))?;
        let start = f.world.entities[&unit].position;
        // A move is no game command: only its refusal is reported as an outcome.
        let outcome = f.step(vec![PlayerCommand {
            player_id: ME,
            entities: vec![unit],
            order: UnitOrder::Move {
                target: point(32.0, 60.0),
            },
            queue: false,
        }])?;
        f.idle(40)?;
        let moved = f.world.entities[&unit].position != start;
        assert_eq!(moved, reference.mobile, "{}", reference.target);
        if !reference.mobile {
            assert_eq!(
                outcome,
                Some(Err(GameCommandError::MorphingRecipient(unit)))
            );
        }
    }
    Ok(())
}

/// S2: the Lurker analogue's morph is refused without the Lurker Den analogue (`HaveLurkerDen`),
/// changing nothing, and admitted once the den stands.
#[test]
fn a_lurker_morph_is_refused_without_its_den() -> TestResult {
    let mut f = Field::new()?;
    let lurker = f.id("Lurker")?;
    let den = f.id("Lurker Den")?;
    let hydralisk = f.unit("Hydralisk")?;
    f.idle(1)?;
    let before = f.bank();
    assert_eq!(
        f.order(hydralisk, UnitOrder::Morph { into: lurker })?,
        Err(MorphAdmissionError::MissingPrerequisite(den).into())
    );
    assert_eq!(f.bank(), before, "nothing is charged");
    assert_eq!(f.kind(hydralisk), f.id("Hydralisk")?);
    let mut twin = Field::new()?;
    let twin_unit = twin.unit("Hydralisk")?;
    twin.idle(2)?;
    assert_eq!(twin_unit, hydralisk);
    assert_eq!(
        f.world.compute_checksum(),
        twin.world.compute_checksum(),
        "the refusal leaves the world as a world that never asked"
    );
    f.structure("Lurker Den")?;
    assert_eq!(
        f.order(hydralisk, UnitOrder::Morph { into: lurker })?,
        Ok(GameCommandReceipt::Accepted { recipients: 1 })
    );
    Ok(())
}

/// 5.0.14 `TechAliasArray` (the Hive aliases the Lair and the Hatchery, liberty UnitData:8355):
/// a morphed structure still meets a requirement of the structure it was. An upgrade that
/// requires the Lair analogue is admitted with a Hive analogue and no Lair analogue.
#[test]
fn a_hive_meets_a_lair_requirement() -> TestResult {
    let mut f = Field::new()?;
    let lair_slug = f.world.catalog.get(f.id("Lair")?)?.slug.clone();
    let upgrade = f
        .world
        .upgrade_catalog
        .upgrades()
        .find(|upgrade| {
            upgrade.level == 1
                && upgrade.requires_structures == std::slice::from_ref(&lair_slug)
                && f.world
                    .catalog
                    .get_by_slug(&upgrade.researched_at)
                    .is_some_and(|lab| {
                        !lab.morph_only && lab.researches_upgrades.contains(&upgrade.slug)
                    })
        })
        .ok_or("a first-level upgrade requiring only the Lair analogue")?;
    let (upgrade_id, lab_slug) = (upgrade.upgrade_id, upgrade.researched_at.clone());
    let lab_type = f
        .world
        .catalog
        .get_by_slug(&lab_slug)
        .ok_or("the upgrade's lab")?
        .unit_type_id;
    let lab = f.world.spawn_structure(lab_type, ME, 40, 40)?;
    f.idle(1)?;
    let lair = f.id("Lair")?;
    assert_eq!(
        f.research(lab, upgrade_id)?,
        Err(ProductionAdmissionError::MissingPrerequisite(lair)),
        "a Hatchery analogue does not meet it"
    );
    f.structure("Hive")?;
    assert!(
        f.research(lab, upgrade_id)?.is_ok(),
        "the Hive analogue meets the Lair analogue's requirement"
    );
    Ok(())
}

/// A morph keeps what the source made: the Lair and Hive analogues train and research what the
/// Hatchery analogue does, and the Greater Spire analogue what the Spire analogue does (5.0.14:
/// the larva's `HaveSpire` is met by the Greater Spire, and the Lair and Hive keep the
/// Hatchery's research card).
#[test]
fn a_morphed_structure_keeps_its_sources_card() -> TestResult {
    let (catalog, _) = load()?;
    for (source, target) in [
        ("Hatchery", "Lair"),
        ("Hatchery", "Hive"),
        ("Spire", "Greater Spire"),
    ] {
        let source = catalog.get(by_analogue(&catalog, source)?)?;
        let target_row = catalog.get(by_analogue(&catalog, target)?)?;
        assert_eq!(source.trains_units, target_row.trains_units, "{target}");
        for upgrade in &source.researches_upgrades {
            assert!(
                target_row.researches_upgrades.contains(upgrade),
                "{target} researches {upgrade}"
            );
        }
    }
    Ok(())
}

/// Each cocoon moves in its source's layer: the Brood Lord analogue's cocoon flies as the
/// Corruptor analogue does, the Ravager cocoon and the Lurker egg stand on the ground.
#[test]
fn each_cocoon_keeps_its_sources_layer() -> TestResult {
    let (catalog, _) = load()?;
    for reference in &UNITS {
        let cocoon = catalog.get(by_analogue(&catalog, reference.cocoon.ok_or("a cocoon")?)?)?;
        let source = catalog.get(by_analogue(&catalog, reference.source)?)?;
        assert_eq!(
            cocoon.default_locomotion.mover_type, source.default_locomotion.mover_type,
            "{}",
            reference.target
        );
    }
    Ok(())
}

/// Plan `2026-12-05-half-unit-supply` WP3, H5, H8: a Zergling analogue at 200 / 200 morphs into
/// the Baneling analogue, since the increment takes no supply: it pays 25/25, is the cocoon
/// with the same id, neither walks nor attacks, and on its 358th update is the Baneling analogue
/// at full life with the supply still 200 / 200.
#[test]
fn a_zergling_at_the_cap_morphs_into_a_baneling() -> TestResult {
    let mut f = Field::new()?;
    f.structure("Baneling Nest")?;
    for _ in 0..25 {
        let overlord = f.id("Overlord")?;
        f.world.spawn_unit(overlord, ME, point(4.0, 60.0))?;
    }
    let zergling = f.unit("Zergling")?;
    // Fill to the cap with Drone analogues (one supply each) and a last Zergling analogue's half.
    let drone = f.id("Drone")?;
    let mut spot = 0_u16;
    while f.world.player_resources[PlayerSlot::ALL[0]].supply_used < Supply::from_halves(399) {
        let (x, y) = (2 + spot % 60, 52 + 2 * (spot / 60));
        f.world
            .spawn_unit(drone, ME, point(f32::from(x), f32::from(y)))?;
        spot += 1;
    }
    f.world
        .spawn_unit(f.id("Zergling")?, ME, point(10.0, 30.0))?;
    let used = f.world.player_resources[PlayerSlot::ALL[0]].supply_used;
    assert_eq!(used, Supply::whole(200));
    f.idle(1)?;
    let baneling = f.id("Baneling")?;
    let cocoon = f.id("Baneling Cocoon")?;
    let before = f.bank();
    assert_eq!(
        f.order(zergling, UnitOrder::Morph { into: baneling })?,
        Ok(GameCommandReceipt::Accepted { recipients: 1 })
    );
    assert_eq!(f.bank(), [before[0] - 25, before[1] - 25, before[2]]);
    assert_eq!(f.kind(zergling), cocoon, "the same id is the cocoon");
    let start = f.world.entities[&zergling].position;
    let row = f.world.catalog.get(cocoon)?;
    assert!(
        row.weapon.is_none() && row.ground_weapon.is_none() && row.air_weapon.is_none(),
        "the cocoon cannot attack"
    );
    f.idle(356)?;
    assert_eq!(
        f.kind(zergling),
        cocoon,
        "still a cocoon on its 357th update"
    );
    assert_eq!(
        f.world.entities[&zergling].position, start,
        "it never walks"
    );
    f.idle(1)?;
    assert_eq!(f.kind(zergling), baneling);
    let entity = &f.world.entities[&zergling];
    assert_eq!(entity.hp, entity.max_hp, "PostMorphHeal");
    assert_eq!(
        f.world.player_resources[PlayerSlot::ALL[0]].supply_used,
        Supply::whole(200)
    );
    assert_eq!(entity.captured_supply_used, Supply::HALF);
    Ok(())
}

/// A-9 (plan `2026-12-07-autocast-toggle` Amendment 1, D-A6; B-306): a Zergling analogue
/// morphed into the Baneling analogue starts with Building Attack off (5.0.14: no
/// `BehaviorArray` applies `VolatileBurstBuilding`, `voidmulti` UnitData:2191), as one spawned
/// does; `SetAutocast` on switches the selection's declaring units, and the receipt counts
/// only them.
#[test]
fn a_morphed_baneling_starts_off() -> TestResult {
    let mut f = Field::new()?;
    f.structure("Baneling Nest")?;
    let baneling = f.id("Baneling")?;
    let zergling = f.unit("Zergling")?;
    let other = f.unit("Zergling")?;
    f.idle(1)?;
    assert_eq!(
        f.order(zergling, UnitOrder::Morph { into: baneling })?,
        Ok(GameCommandReceipt::Accepted { recipients: 1 })
    );
    for _ in 0..400 {
        if f.kind(zergling) == baneling {
            break;
        }
        f.idle(1)?;
    }
    assert_eq!(f.kind(zergling), baneling, "the morph finished");
    let row = f.world.catalog.get(baneling)?;
    let index = f
        .world
        .catalog
        .autocast_index(row, sim_types::AutocastKey::AcquireExcluded)
        .ok_or("the Building Attack switch")?;
    assert!(
        !f.world.entities[&zergling].autocast().is_on(index),
        "the morphed unit starts off"
    );
    let spawned = f.unit("Baneling")?;
    assert!(!f.world.entities[&spawned].autocast().is_on(index));
    let outcome = f.step(vec![PlayerCommand {
        player_id: ME,
        entities: vec![zergling, other, spawned],
        order: UnitOrder::SetAutocast {
            ability: sim_types::AutocastKey::AcquireExcluded,
            on: true,
        },
        queue: false,
    }])?;
    assert_eq!(
        outcome,
        Some(Ok(GameCommandReceipt::Accepted { recipients: 2 })),
        "the two declaring units take it; the Zergling analogue does not"
    );
    assert!(f.world.entities[&zergling].autocast().is_on(index));
    assert!(f.world.entities[&spawned].autocast().is_on(index));
    Ok(())
}

/// WP3: without the Baneling Nest analogue the morph is refused, changing nothing; a cancel
/// returns 75 % rounded down (18 minerals, 18 gas) and reverts at the same life fraction; one
/// command to three Zergling analogues morphs one (Q0176 (a)).
#[test]
fn the_baneling_morph_is_refused_cancelled_and_given_to_one() -> TestResult {
    let mut f = Field::new()?;
    let baneling = f.id("Baneling")?;
    let nest = f.id("Baneling Nest")?;
    let zergling = f.unit("Zergling")?;
    f.idle(1)?;
    let before = f.bank();
    assert_eq!(
        f.order(zergling, UnitOrder::Morph { into: baneling })?,
        Err(MorphAdmissionError::MissingPrerequisite(nest).into())
    );
    assert_eq!(f.bank(), before, "nothing is charged");
    let mut twin = Field::new()?;
    let twin_unit = twin.unit("Zergling")?;
    twin.idle(2)?;
    assert_eq!(twin_unit, zergling);
    assert_eq!(
        f.world.compute_checksum(),
        twin.world.compute_checksum(),
        "the refusal leaves the world as a world that never asked"
    );
    f.structure("Baneling Nest")?;
    {
        let entity = f.world.entities.get_mut(&zergling).ok_or("the zergling")?;
        entity.hp = entity.max_hp / SimScalar::from_i32(2);
    }
    let before = f.bank();
    f.order(zergling, UnitOrder::Morph { into: baneling })?
        .map_err(|error| format!("{error}"))?;
    f.idle(100)?;
    let fraction = {
        let entity = &f.world.entities[&zergling];
        entity.hp / entity.max_hp
    };
    assert_eq!(
        f.order(zergling, UnitOrder::CancelMorph)?,
        Ok(GameCommandReceipt::Refunded {
            minerals: 18,
            gas: 18
        })
    );
    assert_eq!(f.bank(), [before[0] - 7, before[1] - 7, before[2]]);
    let entity = &f.world.entities[&zergling];
    assert_eq!(entity.unit_type_id, f.id("Zergling")?, "reverted");
    // The same fraction, give or take the one update of regeneration since it was read.
    let drift = (entity.hp / entity.max_hp - fraction).abs();
    assert!(
        drift < SimScalar::from_num(0.001),
        "at the same life fraction ({drift:?})"
    );
    let three = [
        f.unit("Zergling")?,
        f.unit("Zergling")?,
        f.unit("Zergling")?,
    ];
    f.idle(1)?;
    f.step(vec![PlayerCommand {
        player_id: ME,
        entities: three.to_vec(),
        order: UnitOrder::Morph { into: baneling },
        queue: false,
    }])?;
    let cocoon = f.id("Baneling Cocoon")?;
    let morphing = three.iter().filter(|id| f.kind(**id) == cocoon).count();
    assert_eq!(morphing, 1, "one command morphs one");
    Ok(())
}

/// WP3, H7: the Baneling Nest analogue trains nothing and has no rally; `Produce` of the
/// Baneling analogue to it is refused, and the Baneling analogue is reached only by morph.
#[test]
fn the_baneling_nest_trains_nothing() -> TestResult {
    let mut f = Field::new()?;
    let nest = f.structure("Baneling Nest")?;
    let baneling = f.id("Baneling")?;
    let row = f.world.catalog.get(f.id("Baneling Nest")?)?;
    assert_eq!(row.trains_units, Vec::<String>::new());
    assert!(row.rally.is_none(), "no Rally");
    assert!(f.world.catalog.get(baneling)?.morph_only);
    f.idle(1)?;
    f.step(vec![PlayerCommand {
        player_id: ME,
        entities: vec![nest],
        order: UnitOrder::Produce {
            unit_type: baneling,
        },
        queue: false,
    }])?;
    let outcome = f
        .world
        .production_outcomes()
        .last()
        .ok_or("a production outcome")?
        .result
        .clone();
    assert!(outcome.is_err(), "{outcome:?}");
    assert!(f.world.entities[&nest].production_queue.is_empty());
    Ok(())
}

/// Playtest 12 F4: every side's cocoon or egg that becomes one thing only is called after it, so a
/// player reads on it what comes out. A larva's egg becomes many things and is left out.
#[test]
fn an_egg_or_cocoon_names_the_unit_it_becomes() -> TestResult {
    let (catalog, _) = load()?;
    let mut becomes = std::collections::BTreeMap::<&str, std::collections::BTreeSet<&str>>::new();
    for morph in catalog.archetypes().flat_map(|a| &a.capabilities.morphs) {
        if let Some(via) = &morph.via {
            becomes.entry(via).or_default().insert(&morph.into);
        }
    }
    let named = |slug: &str| {
        catalog
            .archetypes()
            .find(|a| a.slug == slug)
            .map(|a| a.display_name.as_str())
            .ok_or_else(|| format!("an archetype {slug}"))
    };
    let mut checked = 0;
    for (via, into) in becomes {
        let mut into = into.into_iter();
        if let (Some(only), None) = (into.next(), into.next()) {
            let (form, result) = (named(via)?, named(only)?);
            assert!(form.contains(result), "{form:?} becomes {result:?}");
            checked += 1;
        }
    }
    assert!(checked > 0, "the shipped catalog has cocoons");
    Ok(())
}
