//! Half-unit supply through the whole ledger (plan `2026-12-05-half-unit-supply` WP1).
//!
//! # Responsibility
//! Proves that a supply amount of one half, authored in a copied `units.ron` and loaded at run
//! time (charter C6), is admitted, reserved, captured, returned and released exactly: two
//! half-supply jobs fill the last whole unit below the cap, a third is refused with the exact
//! amounts, a refusal changes nothing, a cancel and a death return one half, a morph whose
//! increment is zero is admitted at the cap, and the player view shows `12.5`.
//!
//! # How it fits
//! The ledger is `sim_types::Supply` (half units) everywhere; these tests are the end-to-end
//! counterpart of `sim_types::supply`'s unit tests. No identity is named: the product is the
//! shipped catalog's first trained mobile product with supply of the first supply provider that
//! trains one, as `production_supply_tests.rs` picks it.
//!
//! # Invariants
//! - `validate_supply_ledger` holds after every step.
//! - The copied bundle lives in a fresh temporary directory removed at the end.

use sim_core::catalog::{RuntimeCatalogs, UnitCatalog};
use sim_core::economy::{GameCommandError, GameCommandReceipt};
use sim_core::production::{ProductionAdmissionError, STANDARD_SUPPLY_CAP};
use sim_core::{SimWorld, UpgradeCatalog};
use sim_map::{CliffLevel, GameMap, MapCell};
use sim_types::{
    EntityId, MoverType, PlayerCommand, PlayerId, PlayerSlot, PlayerView, ShapeKind, SimScalar,
    SimVec2, Supply, Tick, TickBundle, UnitOrder, UnitTypeId,
};
use std::error::Error;
use std::path::{Path, PathBuf};

type TestResult = Result<(), Box<dyn Error>>;

/// The rule files a catalog bundle holds.
const FILES: [&str; 11] = [
    "units.ron",
    "structures.ron",
    "upgrades.ron",
    "movement_rules.ron",
    "statuses.ron",
    "ability_effects.ron",
    "placement_rules.ron",
    "creep_rules.ron",
    "match_rules.ron",
    "factions.ron",
    "faction_derivations.ron",
];

const ME: PlayerId = PlayerId(0);

fn catalog_directory() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/catalog")
}

/// The shipped producer type and its product: the first supply provider that trains a mobile
/// product with supply.
fn producer_and_product(catalog: &UnitCatalog) -> Result<(UnitTypeId, UnitTypeId), Box<dyn Error>> {
    catalog
        .archetypes()
        .filter(|a| !a.supply_provided.is_zero())
        .find_map(|a| {
            a.trains_units.iter().find_map(|slug| {
                catalog
                    .get_by_slug(slug)
                    .filter(|p| {
                        !matches!(p.shape, ShapeKind::BuildingDome { .. })
                            && !p.supply_cost.is_zero()
                            && p.build_time_ticks > 1
                    })
                    .map(|p| (a.unit_type_id, p.unit_type_id))
            })
        })
        .ok_or_else(|| "no authored producer of a mobile product with supply".into())
}

/// `units` with the `supply_cost` of the row `slug` rewritten as `value`, in the authored text.
fn with_supply_cost(units: &str, slug: &str, value: &str) -> Result<String, Box<dyn Error>> {
    let row = units
        .find(&format!("slug: \"{slug}\""))
        .ok_or("the row's slug")?;
    let field = row + units[row..].find("supply_cost:").ok_or("its supply_cost")?;
    let start = field + "supply_cost:".len();
    let end = start + units[start..].find(',').ok_or("the field's comma")?;
    Ok(format!("{} {value}{}", &units[..start], &units[end..]))
}

/// A copy of the shipped catalog bundle in a fresh temporary directory, its product row's supply
/// rewritten as `value`, loaded at run time.
fn load_with_product_supply(label: &str, value: &str) -> Result<UnitCatalog, Box<dyn Error>> {
    let shipped = RuntimeCatalogs::load_from_directory(catalog_directory())?.units;
    let (_, product) = producer_and_product(&shipped)?;
    let slug = shipped.get(product)?.slug.clone();
    let directory = std::env::temp_dir().join(format!(
        "space-scuffle-half-supply-{}-{label}",
        std::process::id()
    ));
    std::fs::create_dir(&directory)?;
    for file in FILES {
        std::fs::copy(catalog_directory().join(file), directory.join(file))?;
    }
    let units = std::fs::read_to_string(directory.join("units.ron"))?;
    std::fs::write(
        directory.join("units.ron"),
        with_supply_cost(&units, &slug, value)?,
    )?;
    let loaded = RuntimeCatalogs::load_from_directory(&directory);
    std::fs::remove_dir_all(&directory)?;
    Ok(loaded?.units)
}

/// A flat world with three completed producers whose supply covers the cap, the product at half
/// a supply, and a bank that never runs out.
struct Field {
    world: SimWorld,
    producers: [EntityId; 3],
    product: UnitTypeId,
    next_spot: i32,
}

impl Field {
    fn new(label: &str) -> Result<Self, Box<dyn Error>> {
        let mut catalog = load_with_product_supply(label, "0.5")?;
        let (producer_type, product) = producer_and_product(&catalog)?;
        assert_eq!(
            catalog.get(product)?.supply_cost,
            Supply::HALF,
            "read from the copy"
        );
        // Three producers cover the cap whatever one provides in the shipped catalog.
        catalog.get_mut(producer_type)?.supply_provided = Supply::whole(100);
        let map = GameMap::new(64, 64, MapCell::default_ground(CliffLevel(0)))?;
        let mut world = SimWorld::with_catalogs(map, 2311, catalog, UpgradeCatalog::default())?;
        let producers = [
            world.spawn_structure(producer_type, ME, 8, 8)?,
            world.spawn_structure(producer_type, ME, 20, 8)?,
            world.spawn_structure(producer_type, ME, 32, 8)?,
        ];
        let bank = &mut world.player_resources[PlayerSlot::ALL[0]];
        bank.minerals = 100_000;
        bank.gas = 100_000;
        assert_eq!(bank.supply_max, STANDARD_SUPPLY_CAP);
        Ok(Self {
            world,
            producers,
            product,
            next_spot: 0,
        })
    }

    fn used(&self) -> Supply {
        self.world.player_resources[PlayerSlot::ALL[0]].supply_used
    }

    /// A free spot in the southern half of the map for the next filler unit.
    fn spot(&mut self) -> SimVec2 {
        let (x, y) = (
            2 + 2 * (self.next_spot % 30),
            24 + 2 * (self.next_spot / 30),
        );
        self.next_spot += 1;
        SimVec2::new(SimScalar::from_i32(x), SimScalar::from_i32(y))
    }

    /// Places units by the setup spawn until exactly `target` is used: whole mobile units of the
    /// largest cost that fits, then the half-supply product for a last half.
    fn fill_to(&mut self, target: Supply) -> TestResult {
        let mut fillers: Vec<(Supply, UnitTypeId)> = self
            .world
            .catalog
            .archetypes()
            .filter(|a| {
                !matches!(a.shape, ShapeKind::BuildingDome { .. })
                    && a.default_locomotion.mover_type == MoverType::Ground
                    && a.supply_cost.is_whole()
                    && !a.supply_cost.is_zero()
                    && a.capabilities.larva.is_none()
                    && a.capabilities.larva_body.is_none()
                    && a.capabilities.morphs.is_empty()
                    && a.capabilities.death_spawn.is_none()
            })
            .map(|a| (a.supply_cost, a.unit_type_id))
            .collect();
        fillers.sort_unstable_by(|a, b| b.cmp(a));
        while self.used() < target {
            let room = target.checked_sub(self.used()).ok_or("room")?;
            let kind = fillers
                .iter()
                .find(|(cost, _)| *cost <= room)
                .map_or(self.product, |&(_, kind)| kind);
            let at = self.spot();
            self.world.spawn_unit(kind, ME, at)?;
        }
        assert_eq!(self.used(), target, "filled exactly");
        self.world.validate_supply_ledger()?;
        Ok(())
    }

    fn admit(&mut self, producer: usize) -> Result<(), ProductionAdmissionError> {
        self.world
            .try_queue_production(ME, &[self.producers[producer]], self.product)
            .map(|_| ())
    }

    /// One tick with `commands`; the ledger holds after it.
    fn step(&mut self, commands: Vec<PlayerCommand>) -> TestResult {
        self.world.step(&TickBundle {
            tick: Tick(self.world.current_tick + 1),
            commands,
            state_checksum: None,
        });
        assert_eq!(self.world.diagnostics(), [], "no diagnostic");
        self.world.validate_supply_ledger()?;
        Ok(())
    }

    fn order(&mut self, entities: Vec<EntityId>, order: UnitOrder) -> TestResult {
        self.step(vec![PlayerCommand {
            player_id: ME,
            entities,
            order,
            queue: false,
        }])
    }

    fn outcome(&self) -> Result<Result<GameCommandReceipt, GameCommandError>, Box<dyn Error>> {
        Ok(self
            .world
            .game_command_outcomes()
            .last()
            .ok_or("an outcome")?
            .result
            .clone())
    }
}

/// D-1, D-3: at 199 / 200 two half-supply jobs are admitted (199.5, then 200), and a third is
/// refused with the exact amounts; the refusal changes nothing.
#[test]
fn two_half_supply_jobs_fill_the_last_unit_below_the_cap() -> TestResult {
    let mut f = Field::new("cap")?;
    f.fill_to(Supply::whole(199))?;
    f.admit(0)?;
    assert_eq!(f.used(), Supply::from_halves(399), "199.5");
    f.world.validate_supply_ledger()?;
    f.admit(1)?;
    assert_eq!(f.used(), Supply::whole(200));
    f.world.validate_supply_ledger()?;
    let before = f.world.compute_checksum();
    assert_eq!(
        f.admit(2),
        Err(ProductionAdmissionError::Supply {
            used: Supply::whole(200),
            required: Supply::HALF,
            capacity: Supply::whole(200),
        })
    );
    assert_eq!(
        f.world.compute_checksum(),
        before,
        "a refusal changes nothing"
    );
    assert_eq!(
        f.world.entities[&f.producers[2]].production_queue.len(),
        0,
        "nothing queued"
    );
    Ok(())
}

/// D-1, D-3: at 199.5 / 200 a whole unit does not fit, and the refusal names 199.5.
#[test]
fn a_whole_unit_does_not_fit_in_the_last_half() -> TestResult {
    let mut f = Field::new("last-half")?;
    f.fill_to(Supply::from_halves(399))?;
    let whole = f
        .world
        .catalog
        .archetypes()
        .find(|a| a.supply_cost == Supply::ONE)
        .map(|a| a.unit_type_id)
        .ok_or("a one-supply row")?;
    let producer = f.producers[0];
    let whole_slug = f.world.catalog.get(whole)?.slug.clone();
    let producer_type = f.world.entities[&producer].unit_type_id;
    f.world
        .catalog
        .get_mut(producer_type)?
        .trains_units
        .push(whole_slug);
    let refusal = f.world.try_queue_production(ME, &[producer], whole);
    assert_eq!(
        refusal.err(),
        Some(ProductionAdmissionError::Supply {
            used: Supply::from_halves(399),
            required: Supply::ONE,
            capacity: Supply::whole(200),
        })
    );
    assert_eq!(
        ProductionAdmissionError::Supply {
            used: Supply::from_halves(399),
            required: Supply::ONE,
            capacity: Supply::whole(200),
        }
        .to_string(),
        "insufficient supply: used 199.5, requested 1, capacity 200"
    );
    Ok(())
}

/// D-3: a cancel returns the job's half, the finished unit captures a half, and its death
/// releases it; the player view shows the halves exactly (D-4, D-9).
#[test]
fn a_half_returns_on_cancel_and_on_death_and_the_view_shows_it() -> TestResult {
    let mut f = Field::new("cancel")?;
    f.fill_to(Supply::whole(12))?;
    f.admit(0)?;
    assert_eq!(f.used(), Supply::from_halves(25));
    let mut view = PlayerView::default();
    f.world.write_player_view(ME, &mut view);
    assert_eq!(view.status.supply_used, Supply::from_halves(25));
    assert_eq!(view.status.supply_used.to_string(), "12.5");
    assert_eq!(view.status.supply_max.to_string(), "200");
    let producer = f.producers[0];
    f.order(vec![producer], UnitOrder::CancelProduction { job_index: 0 })?;
    assert!(f.outcome()?.is_ok());
    assert_eq!(f.used(), Supply::whole(12), "the cancel returns the half");
    f.admit(0)?;
    let build_time = f.world.catalog.get(f.product)?.build_time_ticks;
    let before: Vec<EntityId> = f.world.entities.keys().copied().collect();
    for _ in 0..=build_time {
        f.step(Vec::new())?;
    }
    let unit = f
        .world
        .entities
        .values()
        .find(|e| e.unit_type_id == f.product && !before.contains(&e.id))
        .map(|e| e.id)
        .ok_or("the trained unit")?;
    assert_eq!(f.world.entities[&unit].captured_supply_used, Supply::HALF);
    assert_eq!(
        f.used(),
        Supply::from_halves(25),
        "the unit holds the job's half"
    );
    f.world.entities.get_mut(&unit).ok_or("the unit")?.hp = SimScalar::ZERO;
    f.world.reap_dead_and_emit_shatter();
    f.world.validate_supply_ledger()?;
    assert_eq!(f.used(), Supply::whole(12), "its death releases the half");
    Ok(())
}

/// D-3, H8: a unit morph whose increment is zero (source and target both half a supply) is
/// admitted at 200 / 200 and leaves the supply at 200.
#[test]
fn a_morph_without_a_supply_increment_is_admitted_at_the_cap() -> TestResult {
    let mut f = Field::new("morph")?;
    let (source, target) = f
        .world
        .catalog
        .archetypes()
        .find_map(|a| {
            a.capabilities
                .morphs
                .iter()
                .find(|spec| spec.via.is_some() && spec.hatch_range.is_none() && !spec.queue)
                .and_then(|spec| f.world.catalog.get_by_slug(&spec.into))
                .map(|into| (a.unit_type_id, into.unit_type_id))
        })
        .ok_or("a shipped unit morph through a cocoon")?;
    for kind in [source, target] {
        f.world.catalog.get_mut(kind)?.supply_cost = Supply::HALF;
    }
    for spec in &mut f.world.catalog.get_mut(source)?.capabilities.morphs {
        spec.requires_structures.clear();
        spec.requires_upgrades.clear();
    }
    let at = f.spot();
    let unit = f.world.spawn_unit(source, ME, at)?;
    f.fill_to(Supply::whole(200))?;
    f.order(vec![unit], UnitOrder::Morph { into: target })?;
    assert_eq!(
        f.outcome()?,
        Ok(GameCommandReceipt::Accepted { recipients: 1 })
    );
    assert_eq!(f.used(), Supply::whole(200), "no supply taken");
    let morph = f.world.entities[&unit].morph().ok_or("morphing")?;
    assert!(morph.supply_delta.is_zero());
    Ok(())
}
