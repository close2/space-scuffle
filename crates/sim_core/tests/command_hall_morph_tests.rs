//! WP2 of plan `2026-12-02-morphs-larva-warpin-power`: the Directorate's command-hall morphs
//! (5.0.14 `UpgradeToOrbital` and `UpgradeToPlanetaryFortress`) as shipped catalog data.
//!
//! # Responsibility
//! Proves that the shipped catalog makes the Orbital Command and Planetary Fortress analogues
//! reachable only by morphing the Command Center analogue, with `StarCraft` II's values:
//! - Reference values (plan S4, S5): the morph times (35 and 50 Normal seconds), the required
//!   structures (the Barracks and the Engineering Bay analogues; the second fixes B-280), the
//!   default 75 % cancel refund, no heal, a production-queue job, and the targets' totals (550
//!   and 550/150), so the increments are 150 and 150/150.
//! - The Orbital analogue starts with 50 energy on the update its morph finishes, keeping the
//!   structure's `EntityId`.
//! - The Planetary Fortress analogue gains its weapon when its morph finishes: the structure
//!   does not fire while it morphs and fires at an enemy in range afterwards. Its morph is
//!   refused with the Armory analogue alone (B-280).
//! - A builder can no longer raise either target (`BuildRejection::MorphOnly`), while it still
//!   raises the Command Center analogue at the same site.
//!
//! # How it fits
//! The rows are found by their `sc2_inspiration` analogue, never by slug (charter §3.3), in the
//! catalogs loaded from `assets/catalog/` exactly as the game loads them. Behaviour is reached
//! through `SimWorld::step` and `PlayerCommand`, as in `morph_tests.rs`, which proves the morph
//! model itself on a test catalog.
//!
//! # Invariants
//! - `validate_supply_ledger` holds and no diagnostic is raised after every step.
//! - Times are simulation ticks (Normal seconds × 25 ÷ 1.4); a structure morph takes
//!   `MorphSpec::whole_ticks` updates, the admitting update included (WP1 AB-4).

use sim_core::economy::{GameCommandError, GameCommandReceipt};
use sim_core::production::construction::BuildRejection;
use sim_core::production::MorphAdmissionError;
use sim_core::{SimWorld, UnitArchetype, UnitCatalog, UpgradeCatalog};
use sim_map::{CliffLevel, GameMap, MapCell};
use sim_types::{
    EntityId, MoverType, PlayerCommand, PlayerId, PlayerSlot, ShapeKind, SimScalar, SimVec2, Tick,
    TickBundle, UnitOrder, UnitTypeId,
};
use std::error::Error;

type TestResult = Result<(), Box<dyn Error>>;
type Outcome = Result<GameCommandReceipt, GameCommandError>;

const ME: PlayerId = PlayerId(0);
const FOE: PlayerId = PlayerId(1);
const SIDE: u32 = 64;
/// The command hall's cell: its 5×5 footprint covers cells 20 to 24, centre (22.5, 22.5).
const HALL_CELL: u32 = 20;

/// One shipped command-hall morph and `StarCraft` II's values for it.
struct Reference {
    /// The target's analogue.
    target: &'static str,
    /// The morph's `Stats` delay in Normal seconds.
    normal_seconds: f32,
    /// The whole updates the morph takes: the exact ticks rounded up.
    whole_ticks: u32,
    /// The analogue of the structure the morph requires.
    requires: &'static str,
    /// The target's total minerals and gas.
    totals: [u32; 2],
    /// The 5.0.14 lines of the values.
    source: &'static str,
}

const REFERENCES: [Reference; 2] = [
    Reference {
        target: "Orbital Command",
        normal_seconds: 35.0,
        whole_ticks: 625,
        requires: "Barracks",
        totals: [550, 0],
        source: "UpgradeToOrbital liberty AbilData:3230-3249 (HaveBarracks); UnitData:10520",
    },
    Reference {
        target: "Planetary Fortress",
        normal_seconds: 50.0,
        whole_ticks: 893,
        requires: "Engineering Bay",
        totals: [550, 150],
        source: "UpgradeToPlanetaryFortress liberty AbilData:3143-3162 (HaveEngineeringBay); \
                 UnitData:10657-10658",
    },
];

/// The analogue of a structure row: its `sc2_inspiration`.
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

fn point(x: f32, y: f32) -> SimVec2 {
    SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(y))
}

/// A flat world with the shipped catalogs, a rich player, and a completed command hall.
struct Field {
    world: SimWorld,
    hall_type: UnitTypeId,
    hall: EntityId,
}

impl Field {
    fn new() -> Result<Self, Box<dyn Error>> {
        let (units, upgrades) = load()?;
        let hall_type = by_analogue(&units, "Command Center")?;
        let map = GameMap::new(SIDE, SIDE, MapCell::default_ground(CliffLevel(0)))?;
        let mut world = SimWorld::with_catalogs(map, 41, units, upgrades)?;
        let resources = &mut world.player_resources[PlayerSlot::ALL[0]];
        resources.minerals = 5_000;
        resources.gas = 5_000;
        let hall = world.spawn_structure(hall_type, ME, HALL_CELL, HALL_CELL)?;
        Ok(Self {
            world,
            hall_type,
            hall,
        })
    }

    fn id(&self, name: &str) -> Result<UnitTypeId, Box<dyn Error>> {
        by_analogue(&self.world.catalog, name)
    }

    /// Spawns a completed structure of the analogue `name` for `owner` at `cell`.
    fn structure(
        &mut self,
        name: &str,
        owner: PlayerId,
        cell: (u32, u32),
    ) -> Result<EntityId, Box<dyn Error>> {
        let kind = self.id(name)?;
        Ok(self.world.spawn_structure(kind, owner, cell.0, cell.1)?)
    }

    fn minerals_and_gas(&self) -> [u32; 2] {
        let resources = self.world.player_resources[PlayerSlot::ALL[0]];
        [resources.minerals, resources.gas]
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

    /// Steps one tick with `order` from `player` to `entities` and returns its outcome.
    fn order(
        &mut self,
        player: PlayerId,
        entities: &[EntityId],
        order: UnitOrder,
    ) -> Result<Outcome, Box<dyn Error>> {
        self.step(vec![PlayerCommand {
            player_id: player,
            entities: entities.to_vec(),
            order,
            queue: false,
        }])?
        .ok_or_else(|| "an outcome".into())
    }

    fn morph_hall(&mut self, into: UnitTypeId) -> Result<Outcome, Box<dyn Error>> {
        let hall = self.hall;
        self.order(ME, &[hall], UnitOrder::Morph { into })
    }

    fn kind(&self, id: EntityId) -> UnitTypeId {
        self.world.entities[&id].unit_type_id
    }
}

/// S4, S5, B-280: the Command Center analogue authors both morphs with `StarCraft` II's times,
/// requirements and refund; the targets are morph-only and carry the game's totals.
#[test]
fn the_command_hall_morphs_follow_starcraft() -> TestResult {
    let (catalog, _) = load()?;
    let hall = catalog.get(by_analogue(&catalog, "Command Center")?)?;
    assert!(!hall.morph_only, "the Command Center analogue is built");
    assert_eq!([hall.mineral_cost, hall.gas_cost], [400, 0]);
    assert_eq!(
        hall.capabilities.morphs.len(),
        REFERENCES.len(),
        "{}: one morph per target",
        hall.slug
    );
    for reference in &REFERENCES {
        let target = catalog.get(by_analogue(&catalog, reference.target)?)?;
        let required = catalog.get(by_analogue(&catalog, reference.requires)?)?;
        let spec = catalog
            .morph_spec(hall, target.unit_type_id)
            .ok_or_else(|| format!("a morph into the {} analogue", reference.target))?;
        let exact = reference.normal_seconds * 25.0 / 1.4;
        assert!(
            (spec.ticks.to_f32() - exact).abs() < 0.001,
            "{}: {} ticks, StarCraft II {exact} ({})",
            reference.target,
            spec.ticks.to_f32(),
            reference.source
        );
        assert_eq!(
            spec.whole_ticks(),
            reference.whole_ticks,
            "{}",
            reference.target
        );
        assert_eq!(
            spec.requires_structures,
            std::slice::from_ref(&required.slug),
            "{} requires the {} analogue ({})",
            reference.target,
            reference.requires,
            reference.source
        );
        assert_eq!(spec.refund_percent, 75, "RefundFraction -0.75 (S1)");
        assert!(spec.queue, "a structure morph is a queue job (D-6)");
        assert!(!spec.heal_on_finish, "no structure morph heals (S4)");
        assert!(spec.via.is_none() && !spec.mobile_while_morphing && !spec.cancel_kills);
        assert!(
            target.morph_only,
            "{} is reached only by morph",
            target.slug
        );
        assert_eq!(
            [target.mineral_cost, target.gas_cost],
            reference.totals,
            "{}: totals ({})",
            reference.target,
            reference.source
        );
        let increment = UnitCatalog::morph_increment(hall, target, 1)
            .ok_or_else(|| format!("an increment into {}", target.slug))?;
        assert_eq!(
            [increment.minerals, increment.gas],
            [reference.totals[0] - 400, reference.totals[1]]
        );
        assert!(
            increment.supply.is_zero(),
            "a structure morph takes no supply"
        );
        assert!(
            catalog
                .archetypes()
                .all(|trainer| !trainer.trains_units.contains(&target.slug)),
            "no structure trains {}",
            target.slug
        );
    }
    Ok(())
}

/// The Orbital analogue's morph needs the Barracks analogue, pays 150, takes 625 updates and
/// ends with the structure, same id, as the target with its 50 start energy.
#[test]
fn the_orbital_starts_with_fifty_energy() -> TestResult {
    let mut f = Field::new()?;
    let orbital = f.id("Orbital Command")?;
    let barracks = f.id("Barracks")?;
    assert_eq!(
        f.morph_hall(orbital)?,
        Err(MorphAdmissionError::MissingPrerequisite(barracks).into())
    );
    f.structure("Barracks", ME, (40, 40))?;
    let before = f.minerals_and_gas();
    assert_eq!(
        f.morph_hall(orbital)?,
        Ok(GameCommandReceipt::Accepted { recipients: 1 })
    );
    assert_eq!(f.minerals_and_gas(), [before[0] - 150, before[1]]);
    f.idle(623)?;
    assert_eq!(
        f.kind(f.hall),
        f.hall_type,
        "still morphing after 624 updates"
    );
    assert_eq!(f.world.entities[&f.hall].energy, SimScalar::ZERO);
    f.idle(1)?;
    assert_eq!(f.kind(f.hall), orbital, "the same entity is the target");
    let hall = &f.world.entities[&f.hall];
    assert_eq!(
        hall.energy,
        SimScalar::from_i32(50),
        "the Orbital's start energy"
    );
    assert!(hall.production_queue.is_empty());
    Ok(())
}

/// A plain ground unit row with a ground weapon, chosen by its data.
fn plain_armed_unit(catalog: &UnitCatalog) -> Result<UnitTypeId, Box<dyn Error>> {
    Ok(catalog
        .archetypes()
        .find(|a| {
            !matches!(a.shape, ShapeKind::BuildingDome { .. })
                && a.default_locomotion.mover_type == MoverType::Ground
                && a.ground_weapon.is_some()
                && a.selectable
                && a.capabilities.hangar.is_none()
                && a.capabilities.death_spawn.is_none()
                && a.modes.is_empty()
                && a.abilities.is_empty()
        })
        .ok_or("a plain armed ground unit")?
        .unit_type_id)
}

/// B-280 and S4: the Planetary Fortress analogue's morph needs the Engineering Bay analogue (the
/// Armory analogue is not enough); the structure fires at an enemy in range only once its morph
/// has finished.
#[test]
fn the_planetary_fortress_gains_its_weapon_at_finish() -> TestResult {
    let mut f = Field::new()?;
    let fortress = f.id("Planetary Fortress")?;
    let bay = f.id("Engineering Bay")?;
    f.structure("Armory", ME, (40, 40))?;
    assert_eq!(
        f.morph_hall(fortress)?,
        Err(MorphAdmissionError::MissingPrerequisite(bay).into()),
        "the Armory analogue alone does not admit it (B-280)"
    );
    f.structure("Engineering Bay", ME, (40, 48))?;
    // An enemy two cells past the hall's edge, well inside the cannons' range of 6, holding its
    // spot with life no volley can take.
    let kind = plain_armed_unit(&f.world.catalog)?;
    let enemy = f.world.spawn_unit(kind, FOE, point(28.0, 22.5))?;
    {
        let entity = f.world.entities.get_mut(&enemy).ok_or("the enemy")?;
        entity.max_hp = SimScalar::from_i32(1_000_000);
        entity.hp = SimScalar::from_i32(1_000_000);
    }
    f.step(vec![PlayerCommand {
        player_id: FOE,
        entities: vec![enemy],
        order: UnitOrder::HoldPosition,
        queue: false,
    }])?;
    let whole = f.world.entities[&enemy].hp;
    let before = f.minerals_and_gas();
    assert_eq!(
        f.morph_hall(fortress)?,
        Ok(GameCommandReceipt::Accepted { recipients: 1 })
    );
    assert_eq!(f.minerals_and_gas(), [before[0] - 150, before[1] - 150]);
    f.idle(891)?;
    assert_eq!(
        f.kind(f.hall),
        f.hall_type,
        "still morphing after 892 updates"
    );
    assert_eq!(
        f.world.entities[&enemy].hp, whole,
        "the command hall has no weapon while it morphs"
    );
    f.idle(1)?;
    assert_eq!(f.kind(f.hall), fortress, "the same entity is the target");
    f.idle(150)?;
    assert!(
        f.world.entities[&enemy].hp < whole,
        "the Planetary Fortress analogue fires once its morph has finished"
    );
    Ok(())
}

/// D-3: no builder raises either target, while the same builder raises the Command Center
/// analogue at the same site.
#[test]
fn a_builder_raises_neither_target() -> TestResult {
    let mut f = Field::new()?;
    // Every requirement either target or its morph names is met.
    f.structure("Barracks", ME, (40, 40))?;
    f.structure("Engineering Bay", ME, (40, 48))?;
    f.structure("Armory", ME, (48, 40))?;
    let hall_type = f.hall_type;
    let builder_type = {
        let hall = f.world.catalog.get(hall_type)?;
        f.world
            .catalog
            .archetypes()
            .find(|a| a.can_raise(hall))
            .ok_or("a builder of the command hall")?
            .unit_type_id
    };
    let builder = f.world.spawn_unit(builder_type, ME, point(10.0, 50.0))?;
    f.idle(1)?;
    let site = (6, 52);
    for name in ["Orbital Command", "Planetary Fortress"] {
        let target = f.id(name)?;
        assert_eq!(
            f.order(
                ME,
                &[builder],
                UnitOrder::Build {
                    structure_type: target,
                    cell_x: site.0,
                    cell_y: site.1,
                },
            )?,
            Err(GameCommandError::Build(BuildRejection::MorphOnly(target))),
            "{name}"
        );
    }
    assert!(
        f.order(
            ME,
            &[builder],
            UnitOrder::Build {
                structure_type: hall_type,
                cell_x: site.0,
                cell_y: site.1,
            },
        )?
        .is_ok(),
        "the Command Center analogue is raised at the same site"
    );
    Ok(())
}
