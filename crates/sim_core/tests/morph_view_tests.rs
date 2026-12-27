//! WP8 of plan `2026-12-02-morphs-larva-warpin-power`: what a player's view tells its HUD of
//! power fields, warp gates, larva spawners and unit morphs.
//!
//! # Responsibility
//! Proves, on the shipped catalogs, that `SimWorld::write_player_view` lists:
//! - the viewer's active power fields (source, network, level, centre, radius), a fast field
//!   beside the plain one, and never another player's; a field leaves with its structure;
//! - the viewer's gates with a warp ability, their charge counting down after a warp-in and their
//!   power, and one warp-in option per product at the unit's price, locked by its required
//!   structure;
//! - the viewer's larva spawners with their standing larva, natural cap and running inject, and
//!   the spawner's larva products as options whether or not a larva stands;
//! - the viewer's eggs and cocoons with their target, count, kind and whole ticks, counting
//!   down, and gone when the morph ends.
//!
//! # How it fits
//! The client's power rings, warp-in entries, larva line and egg and cocoon cards read only these
//! records (plan WP8), so these tests stand in for the HUD's view of the simulation. Rows are
//! found by their `sc2_analogue` name or their capabilities, never by slug (charter §3.3), in the
//! catalogs loaded from `assets/catalog/` as the game loads them.
//!
//! # Invariants
//! - Behaviour is reached through `SimWorld::step` and `PlayerCommand`; setup may spawn entities
//!   and set money.
//! - `validate_supply_ledger` holds and no diagnostic is raised after every step.

use sim_core::{SimWorld, UnitArchetype, UnitCatalog};
use sim_map::{CliffLevel, GameMap, MapCell};
use sim_types::{
    CommandSubject, EntityId, OptionLock, PlayerCommand, PlayerId, PlayerSlot, PlayerView,
    SimScalar, SimVec2, Tick, TickBundle, UnitOrder, UnitTypeId,
};
use std::error::Error;

type TestResult = Result<(), Box<dyn Error>>;

const ME: PlayerId = PlayerId(0);
const FOE: PlayerId = PlayerId(1);
const SIDE: u32 = 64;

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

/// A flat world with the shipped catalogs and a rich player.
struct Field {
    world: SimWorld,
}

impl Field {
    fn new() -> Result<Self, Box<dyn Error>> {
        let directory =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/catalog");
        let catalogs = sim_core::catalog::RuntimeCatalogs::load_from_directory(directory)?;
        let map = GameMap::new(SIDE, SIDE, MapCell::default_ground(CliffLevel(0)))?;
        let mut world = SimWorld::with_catalogs(map, 7, catalogs.units, catalogs.upgrades)?;
        let resources = &mut world.player_resources[PlayerSlot::ALL[0]];
        resources.minerals = 20_000;
        resources.gas = 20_000;
        Ok(Self { world })
    }

    fn id(&self, name: &str) -> Result<UnitTypeId, Box<dyn Error>> {
        by_analogue(&self.world.catalog, name)
    }

    fn structure(
        &mut self,
        name: &str,
        owner: PlayerId,
        cell: (u32, u32),
    ) -> Result<EntityId, Box<dyn Error>> {
        let kind = self.id(name)?;
        Ok(self.world.spawn_structure(kind, owner, cell.0, cell.1)?)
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

    fn command(&mut self, entity: EntityId, order: UnitOrder) -> TestResult {
        self.step(vec![PlayerCommand {
            player_id: ME,
            entities: vec![entity],
            order,
            queue: false,
        }])
    }

    fn view(&self) -> PlayerView {
        let mut view = PlayerView::default();
        self.world.write_player_view(ME, &mut view);
        view
    }

    fn kill(&mut self, id: EntityId) -> TestResult {
        self.world.entities.get_mut(&id).ok_or("a live entity")?.hp = SimScalar::ZERO;
        Ok(())
    }
}

/// The option of `subject` in `view`, if it offers one.
fn option(view: &PlayerView, subject: CommandSubject) -> Option<sim_types::CommandOptionView> {
    view.options
        .iter()
        .find(|option| option.subject == subject)
        .copied()
}

/// Whole ticks of an exact count, rounded up.
fn whole(ticks: SimScalar) -> u32 {
    ticks.saturating_ceil().saturating_to_u32()
}

/// WP8 (D-12): the view lists the viewer's active fields, a Pylon's plain field and, beside a
/// Nexus, its fast field with the Nexus's own enabler; never the enemy's; a field leaves with its
/// structure.
#[test]
fn the_view_lists_the_viewers_power_fields_only() -> TestResult {
    let mut field = Field::new()?;
    let pylon = field.structure("Pylon", ME, (10, 10))?;
    let fast_pylon = field.structure("Pylon", ME, (40, 40))?;
    let nexus = field.structure("Nexus", ME, (44, 40))?;
    field.structure("Pylon", FOE, (20, 50))?;
    field.step(Vec::new())?;
    let power = field
        .world
        .catalog
        .power_network("power")
        .ok_or("the shipped power network")?;
    let view = field.view();
    let sources: Vec<EntityId> = view.power_fields.iter().map(|f| f.source).collect();
    let mut sorted = sources.clone();
    sorted.sort_unstable();
    assert_eq!(sources, sorted, "sorted by source");
    assert!(sources
        .iter()
        .all(|source| [pylon, fast_pylon, nexus].contains(source)));

    let plain: Vec<_> = view
        .power_fields
        .iter()
        .filter(|f| f.source == pylon)
        .collect();
    assert_eq!(plain.len(), 1, "{plain:?}");
    let centre = field.world.entities[&pylon].position.to_f32_array();
    assert_eq!(plain[0].network, power);
    assert_eq!(plain[0].level, 1);
    assert_eq!(plain[0].centre, centre);
    assert!((plain[0].radius - 6.5).abs() < 1e-6);

    let levels: Vec<u8> = view
        .power_fields
        .iter()
        .filter(|f| f.source == fast_pylon && f.network == power)
        .map(|f| f.level)
        .collect();
    assert_eq!(levels, [1, 2], "the Pylon beside the Nexus is fast too");
    let enabler: Vec<_> = view
        .power_fields
        .iter()
        .filter(|f| f.source == nexus)
        .collect();
    assert_eq!(enabler.len(), 1);
    assert_ne!(enabler[0].network, power);
    assert!((enabler[0].radius - 7.0).abs() < 1e-6);

    field.kill(pylon)?;
    field.step(Vec::new())?;
    field.step(Vec::new())?;
    assert!(
        !field.view().power_fields.iter().any(|f| f.source == pylon),
        "a dead Pylon's field is gone"
    );
    Ok(())
}

/// WP8 (D-13): a Warp Gate analogue is listed with a ready charge while powered, offers each
/// product at the unit's price locked by its required structure, recharges after a warp-in (its
/// whole ticks counting down by one per update) and reads unpowered once its Pylon dies.
#[test]
fn the_view_lists_gates_their_charge_and_power_and_offers_their_warp_ins() -> TestResult {
    let mut field = Field::new()?;
    let gate = field.structure("Warp Gate", ME, (20, 20))?;
    let pylon = field.structure("Pylon", ME, (26, 20))?;
    field.step(Vec::new())?;
    let view = field.view();
    let listed = view.warp_gate(gate).ok_or("the gate is listed")?;
    assert_eq!((listed.charge_ticks, listed.unpowered), (0, false));
    assert!(listed.is_ready());
    let spec = field
        .world
        .catalog
        .get(field.world.entities[&gate].unit_type_id)?
        .capabilities
        .warp_train
        .clone()
        .ok_or("a warp ability")?;
    let mut free = None;
    for product in &spec.products {
        let arch = field.world.catalog.get(product.unit)?;
        let option = option(&view, CommandSubject::Warp(product.unit)).ok_or("a warp-in option")?;
        assert_eq!(
            (option.minerals, option.gas, option.supply, option.count),
            (arch.mineral_cost, arch.gas_cost, arch.supply_cost, 1)
        );
        let required = arch
            .requires_structures
            .first()
            .and_then(|slug| field.world.catalog.get_by_slug(slug))
            .map(|a| a.unit_type_id);
        assert_eq!(option.lock, required.map(OptionLock::MissingStructure));
        if required.is_none() {
            free = Some(*product);
        }
    }
    let product = free.ok_or("a product without a requirement")?;
    field.command(
        gate,
        UnitOrder::WarpIn {
            product: product.unit,
            point: SimVec2::from_i32(28, 26),
        },
    )?;
    let after = field.view().warp_gate(gate).copied().ok_or("listed")?;
    assert!(
        after.charge_ticks > 0 && after.charge_ticks <= whole(product.charge_ticks),
        "{after:?}"
    );
    field.step(Vec::new())?;
    let next = field.view().warp_gate(gate).copied().ok_or("listed")?;
    assert_eq!(next.charge_ticks + 1, after.charge_ticks);
    field.kill(pylon)?;
    field.step(Vec::new())?;
    field.step(Vec::new())?;
    assert!(field.view().warp_gate(gate).ok_or("listed")?.unpowered);
    Ok(())
}

/// WP8 (D-8, D-10): a Hatchery analogue offers its larva's products before any larva stands, and
/// is listed with its standing larva, its natural cap and its running inject's larva and whole
/// ticks.
#[test]
fn the_view_lists_spawners_their_larva_and_their_inject() -> TestResult {
    let mut field = Field::new()?;
    let hatchery = field.structure("Hatchery", ME, (28, 38))?;
    field.step(Vec::new())?;
    let view = field.view();
    let listed = view.larva_spawner(hatchery).copied().ok_or("listed")?;
    assert_eq!(
        (listed.larva, listed.natural_cap, listed.injects),
        (0, 3, 0)
    );
    let larva_type = field
        .world
        .catalog
        .get(field.world.entities[&hatchery].unit_type_id)?
        .capabilities
        .larva
        .as_ref()
        .ok_or("a spawner")?
        .larva;
    let larva_arch = field.world.catalog.get(larva_type)?;
    for spec in &larva_arch.capabilities.morphs {
        let product = field
            .world
            .catalog
            .get_by_slug(&spec.into)
            .ok_or("a product")?;
        let option = option(&view, CommandSubject::Morph(product.unit_type_id))
            .ok_or("the spawner offers its larva's product")?;
        assert_eq!(option.count, spec.count);
    }
    for _ in 0..2 {
        field.world.spawn_larva(hatchery)?.ok_or("a place")?;
    }
    assert_eq!(
        field.view().larva_spawner(hatchery).ok_or("listed")?.larva,
        2
    );

    let queen_type = field.id("Queen")?;
    let at = field.world.entities[&hatchery].position + SimVec2::from_i32(0, 4);
    let queen = field.world.spawn_unit(queen_type, ME, at)?;
    field.world.entities.get_mut(&queen).ok_or("queen")?.energy = SimScalar::from_i32(25);
    let ability_index = field
        .world
        .catalog
        .get(queen_type)?
        .abilities
        .iter()
        .position(|ability| ability.name == "Inject Larva")
        .ok_or("the Queen analogue injects")?;
    field.command(
        queen,
        UnitOrder::CastAbility {
            ability_index: u8::try_from(ability_index)?,
            target_pos: None,
            target_entity: Some(hatchery),
        },
    )?;
    let mut listed = None;
    for _ in 0..200 {
        let spawner = field.view().larva_spawner(hatchery).copied();
        if spawner.is_some_and(|s| s.injects > 0) {
            listed = spawner;
            break;
        }
        field.step(Vec::new())?;
    }
    let listed = listed.ok_or("the inject is queued within 200 updates")?;
    assert_eq!((listed.injects, listed.inject_larva), (1, 3));
    assert!(
        (700..=715).contains(&listed.inject_remaining_ticks),
        "{listed:?}"
    );
    field.step(Vec::new())?;
    let next = field
        .view()
        .larva_spawner(hatchery)
        .copied()
        .ok_or("listed")?;
    assert_eq!(
        next.inject_remaining_ticks + 1,
        listed.inject_remaining_ticks
    );
    Ok(())
}

/// Playtest 11, F3: the view tells when a hall grows its next larva, and that none is on the way
/// while its cap stands.
#[test]
fn the_view_times_a_spawners_next_larva() -> TestResult {
    let mut field = Field::new()?;
    let hatchery = field.structure("Hatchery", ME, (28, 38))?;
    field.step(Vec::new())?;
    let listed = |field: &Field| {
        let view = field.view();
        view.larva_spawner(hatchery).copied().ok_or("listed")
    };
    let first = listed(&field)?;
    assert_eq!(first.spawn_total_ticks, 268, "267.86, rounded up");
    assert!((1..=268).contains(&first.spawn_remaining_ticks));
    field.step(Vec::new())?;
    let next = listed(&field)?;
    assert_eq!(next.spawn_remaining_ticks + 1, first.spawn_remaining_ticks);
    for _ in 0..first.natural_cap {
        assert!(listed(&field)?.spawn_remaining_ticks > 0);
        field.world.spawn_larva(hatchery)?.ok_or("a place")?;
    }
    assert_eq!(listed(&field)?.spawn_remaining_ticks, 0);
    Ok(())
}

/// WP8 (D-5, D-9; AB3-1): an egg is listed hatching its product, a Zergling analogue's egg two
/// of them, a cocoon becoming its target; the whole ticks count down and the record leaves
/// when the morph ends.
#[test]
fn the_view_lists_eggs_and_cocoons_counting_down() -> TestResult {
    let mut field = Field::new()?;
    let hatchery = field.structure("Hatchery", ME, (28, 38))?;
    field.structure("Spawning Pool", ME, (10, 10))?;
    field.step(Vec::new())?;
    let larva = field.world.spawn_larva(hatchery)?.ok_or("a place")?;
    let pair = field.world.spawn_larva(hatchery)?.ok_or("a place")?;
    let drone = field.id("Drone")?;
    let zergling = field.id("Zergling")?;
    field.command(hatchery, UnitOrder::Produce { unit_type: drone })?;
    field.command(larva.max(pair), UnitOrder::Morph { into: zergling })?;
    let view = field.view();
    let egg = view.unit_morph(larva.min(pair)).copied().ok_or("an egg")?;
    assert_eq!((egg.target, egg.count, egg.hatches), (drone, 1, true));
    assert!(egg.remaining_ticks < egg.total_ticks, "{egg:?}");
    let pair_egg = view.unit_morph(larva.max(pair)).copied().ok_or("an egg")?;
    assert_eq!(
        (pair_egg.target, pair_egg.count, pair_egg.hatches),
        (zergling, 2, true)
    );
    field.step(Vec::new())?;
    let next = field
        .view()
        .unit_morph(larva.min(pair))
        .copied()
        .ok_or("an egg")?;
    assert_eq!(next.remaining_ticks + 1, egg.remaining_ticks);
    for _ in 0..egg.remaining_ticks {
        field.step(Vec::new())?;
    }
    assert!(
        field.view().unit_morph(larva.min(pair)).is_none(),
        "the egg has hatched"
    );

    field.structure("Roach Warren", ME, (10, 20))?;
    let roach = field.id("Roach")?;
    let ravager = field.id("Ravager")?;
    let unit = field
        .world
        .spawn_unit(roach, ME, SimVec2::from_i32(50, 10))?;
    field.command(unit, UnitOrder::Morph { into: ravager })?;
    let cocoon = field.view().unit_morph(unit).copied().ok_or("a cocoon")?;
    assert_eq!(
        (cocoon.target, cocoon.count, cocoon.hatches),
        (ravager, 1, false)
    );
    let source = field.world.catalog.get(roach)?;
    let spec = field
        .world
        .catalog
        .morph_spec(source, ravager)
        .ok_or("the morph")?;
    assert_eq!(cocoon.total_ticks, whole(spec.ticks));
    Ok(())
}
