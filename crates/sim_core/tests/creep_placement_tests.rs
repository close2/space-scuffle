//! CR-8 of plan `2026-12-02-creep` (WP3): the creep placement rule at admission, on arrival and
//! in the preview.
//!
//! # Responsibility
//! Proves D-6: a structure whose row refuses `Creep` (the Terran and Protoss rows, 5.0.14's
//! default footprint) cannot be ordered on a site with a creeped cell and hears `OnCreep`; a
//! structure whose row requires `Creep` (the Zerg `3x3Creep`, `2x2Creep` and `2x2Creep2`
//! footprints) cannot be ordered on a site with a cell without creep and hears `NeedsCreep`; the
//! Hatchery-family and gas rows accept either. The preview equals admission, and the arrival
//! check runs the rule again on the creep of that tick.
//!
//! # How it fits
//! Creep is latent on `main` (no shipped row names a source), so each world names the first creep
//! rule with a build mask on a town hall analogue that accepts either, chosen by its data, and
//! spawns it complete: its start creep is grown at tick 0 (plan AB-9). Which rows refuse or
//! require creep is read from the catalog (`placement_excludes`, `placement_requires`), never
//! named here; slugs appear nowhere in this file (charter §3.3).
//!
//! # Invariants
//! - Behaviour is reached through `PlayerCommand` and `preview_site`. Setup may spawn, set
//!   money, lift prerequisites, edit the catalog or kill an entity, never while a test measures.
//! - Cells are grid cells; a site is named by its minimum corner.

use sim_core::catalog::{CreepSourceRule, UnitArchetype};
use sim_core::economy::{GameCommandError, GameCommandReceipt, TaskEventKind};
use sim_core::production::construction::BuildRejection;
use sim_core::SimWorld;
use sim_map::{CliffLevel, GameMap, MapCell, ResourceNode};
use sim_types::{
    EntityId, FactionId, PlacementFlag, PlayerCommand, PlayerId, PlayerSlot, ResourceKind,
    ShapeKind, SimScalar, SimVec2, SiteRefusal, Tick, TickBundle, UnitOrder, UnitTypeId,
};
use std::collections::BTreeMap;
use std::error::Error;

type TestResult = Result<(), Box<dyn Error>>;
type Admission = Result<GameCommandReceipt, GameCommandError>;

const ME: PlayerId = PlayerId(0);
const SIDE: u32 = 64;
const RICH: u32 = 1_000_000;
/// The minimum corner of the creep source's 5×5 footprint; its anchor cell is (28, 28).
const SOURCE_SITE: (u32, u32) = (26, 26);
/// A site corner whose 5×5 square lies inside the source's start creep, clear of the source.
const ON_CREEP: (u32, u32) = (18, 26);
/// A site corner far outside every creep mask.
const OFF_CREEP: (u32, u32) = (52, 52);
/// A gas node inside the creep's reach (creep never covers a node's own cells).
const GAS_IN_CREEP: (u32, u32) = (28, 18);
/// A gas node far outside it.
const GAS_OFF_CREEP: (u32, u32) = (52, 8);
/// Ticks a builder may take to reach its site and start the foundation.
const ARRIVAL_LIMIT: u32 = 1_500;

fn centre(cell: (u32, u32)) -> SimVec2 {
    SimVec2::new(
        SimScalar::from_num(cell.0) + SimScalar::HALF,
        SimScalar::from_num(cell.1) + SimScalar::HALF,
    )
}

fn gas(cell: (u32, u32)) -> ResourceNode {
    ResourceNode {
        pos: centre(cell),
        kind: ResourceKind::Gas,
        remaining: 1_500,
        cell,
        placed: None,
    }
}

fn footprint(arch: &UnitArchetype) -> Option<(u32, u32)> {
    match arch.shape {
        ShapeKind::BuildingDome {
            footprint_w,
            footprint_h,
            ..
        } => Some((u32::from(footprint_w), u32::from(footprint_h))),
        ShapeKind::UnitSphere => None,
    }
}

/// Every structure row a worker raises, with its footprint. The row only an ability lays (the
/// Creep Tumor analogue, plan D-10) is `creep_tumor_tests`' subject: no `Build` order reaches it.
fn structures(world: &SimWorld) -> Vec<(&UnitArchetype, (u32, u32))> {
    world
        .catalog
        .archetypes()
        .filter(|arch| !arch.placed_by_ability)
        .filter_map(|arch| footprint(arch).map(|size| (arch, size)))
        .collect()
}

/// The structure rows whose `placement_requires` holds `Creep`.
fn requiring(world: &SimWorld) -> Vec<UnitTypeId> {
    structures(world)
        .into_iter()
        .filter(|(arch, _)| arch.placement_requires.has(PlacementFlag::Creep))
        .map(|(arch, _)| arch.unit_type_id)
        .collect()
}

/// The structure rows whose `placement_excludes` holds `Creep`.
fn refusing(world: &SimWorld) -> Vec<UnitTypeId> {
    structures(world)
        .into_iter()
        .filter(|(arch, _)| arch.placement_excludes.has(PlacementFlag::Creep))
        .map(|(arch, _)| arch.unit_type_id)
        .collect()
}

/// Whether a structure row neither refuses nor requires `Creep`.
fn accepts_either(arch: &UnitArchetype) -> bool {
    !arch.placement_requires.has(PlacementFlag::Creep)
        && !arch.placement_excludes.has(PlacementFlag::Creep)
}

/// The town hall analogue that accepts either (a row refusing `NearResources` and not creep):
/// the Hatchery analogue, which will carry the creep source.
fn creep_hall(world: &SimWorld) -> Result<UnitTypeId, Box<dyn Error>> {
    Ok(structures(world)
        .into_iter()
        .find(|(arch, size)| {
            accepts_either(arch)
                && arch.placement_excludes.has(PlacementFlag::NearResources)
                && *size == (5, 5)
        })
        .ok_or("no town hall analogue accepts creep")?
        .0
        .unit_type_id)
}

/// The gas extractor of the faction of `hall`.
fn extractor_of(world: &SimWorld, hall: UnitTypeId) -> Result<UnitTypeId, Box<dyn Error>> {
    let faction = world.catalog.get(hall)?.faction;
    Ok(world
        .catalog
        .archetypes()
        .find(|arch| arch.capabilities.is_gas_extractor && arch.faction == faction)
        .ok_or("no extractor of the town hall's faction")?
        .unit_type_id)
}

/// The first creep rule with a build mask (the town hall analogues' `makeCreep8x6`).
fn rule_with_build(world: &SimWorld) -> Result<CreepSourceRule, Box<dyn Error>> {
    world
        .catalog
        .creep_rules()
        .sources()
        .iter()
        .find(|rule| rule.build.is_some())
        .cloned()
        .ok_or_else(|| "no creep rule with a build mask".into())
}

/// A flat `SIDE`-cell world with the shipped catalogs, two gas nodes, prerequisites lifted,
/// money that never decides, and the creep hall analogue named as a source and standing
/// complete at [`SOURCE_SITE`] with its start creep. Returns the source's entity.
fn creeped_world() -> Result<(SimWorld, EntityId), Box<dyn Error>> {
    let cells = vec![MapCell::default_ground(CliffLevel(0)); (SIDE * SIDE) as usize];
    let nodes = vec![gas(GAS_IN_CREEP), gas(GAS_OFF_CREEP)];
    let map = GameMap::from_cells(SIDE, SIDE, cells, nodes, Vec::new())?;
    let mut world = sim_fixtures::try_world(map, 17)?;
    let ids: Vec<UnitTypeId> = world.catalog.archetypes().map(|a| a.unit_type_id).collect();
    for id in ids {
        let arch = world.catalog.get_mut(id)?;
        arch.requires_structures.clear();
        // Power is `power_tests.rs`' subject: no site here needs a power field (plan
        // `2026-12-02-morphs-larva-warpin-power` D-12).
        arch.capabilities.power_user = None;
    }
    world.player_resources[PlayerSlot::ALL[0]].minerals = RICH;
    world.player_resources[PlayerSlot::ALL[0]].gas = RICH;
    let hall = creep_hall(&world)?;
    let rule = rule_with_build(&world)?;
    world.catalog.get_mut(hall)?.capabilities.creep_source = Some(rule.name);
    let source = world.spawn_structure(hall, ME, SOURCE_SITE.0, SOURCE_SITE.1)?;
    Ok((world, source))
}

fn step(world: &mut SimWorld, commands: Vec<PlayerCommand>) {
    let bundle = TickBundle {
        tick: Tick(world.current_tick),
        commands,
        state_checksum: None,
    };
    world.step(&bundle);
    assert_eq!(world.diagnostics(), []);
}

/// A unit of `ME` that can raise `structure`, spawned at the centre of `cell`.
fn builder_for(
    world: &mut SimWorld,
    structure: UnitTypeId,
    cell: (u32, u32),
) -> Result<EntityId, Box<dyn Error>> {
    let target = world.catalog.get(structure)?.clone();
    let kind = world
        .catalog
        .archetypes()
        .find(|arch| arch.can_raise(&target))
        .ok_or("no builder for the structure")?
        .unit_type_id;
    Ok(world.spawn_unit(kind, ME, centre(cell))?)
}

/// Keeps every site of `corners` in `ME`'s sight: a unit that can raise `structure` stands three
/// cells below each, then one tick refreshes vision.
fn watch(world: &mut SimWorld, structure: UnitTypeId, corners: &[(u32, u32)]) -> TestResult {
    for &(x, y) in corners {
        builder_for(world, structure, (x + 1, y.saturating_sub(3)))?;
    }
    step(world, Vec::new());
    Ok(())
}

/// Whether some unit row can raise `structure` by a `Build` order.
fn raisable(world: &SimWorld, structure: UnitTypeId) -> Result<bool, Box<dyn Error>> {
    let target = world.catalog.get(structure)?;
    // A morph-only row is reached only by morphing and refused to every builder (plan
    // `2026-12-02-morphs-larva-warpin-power` D-3, `BuildRejection::MorphOnly`).
    Ok(!target.morph_only
        && world
            .catalog
            .archetypes()
            .any(|arch| arch.can_raise(target)))
}

/// Orders `builder` to raise `structure` at `site` and returns what admission said.
fn admit(
    world: &mut SimWorld,
    builder: EntityId,
    structure: UnitTypeId,
    site: (u32, u32),
) -> Result<Admission, Box<dyn Error>> {
    let order = UnitOrder::Build {
        structure_type: structure,
        cell_x: site.0,
        cell_y: site.1,
    };
    step(
        world,
        vec![PlayerCommand {
            player_id: ME,
            entities: vec![builder],
            order,
            queue: false,
        }],
    );
    let outcome = world.game_command_outcomes().first();
    Ok(outcome.ok_or("the order left no outcome")?.result.clone())
}

/// The cells of the `size` site at `corner`, by `y` then `x`.
fn site_cells(corner: (u32, u32), size: (u32, u32)) -> Vec<(u32, u32)> {
    (corner.1..corner.1 + size.1)
        .flat_map(|y| (corner.0..corner.0 + size.0).map(move |x| (x, y)))
        .collect()
}

/// The first cell of the site, by `y` then `x`, whose creep is `creep`.
fn first_cell(
    world: &SimWorld,
    corner: (u32, u32),
    size: (u32, u32),
    creep: bool,
) -> Option<(u32, u32)> {
    site_cells(corner, size)
        .into_iter()
        .find(|&(x, y)| world.creep().field().has_creep(x, y) == creep)
}

/// The preview's account of an admission outcome, for comparing the two.
fn as_refusal(outcome: &Admission) -> Result<(), SiteRefusal> {
    match outcome {
        Ok(_) => Ok(()),
        Err(GameCommandError::Build(BuildRejection::FlaggedSite {
            flag: PlacementFlag::Creep,
            ..
        })) => Err(SiteRefusal::OnCreep),
        Err(GameCommandError::Build(BuildRejection::MissingFlag {
            flag: PlacementFlag::Creep,
            ..
        })) => Err(SiteRefusal::NeedsCreep),
        Err(_) => Err(SiteRefusal::InvalidRequest),
    }
}

/// The census of D-6, by data: two factions' rows require creep (the Sylvan Swarm's and the
/// Nocturne Coven's, derived from it; plan `2026-12-09-nocturne-coven-faction` §6), all but their
/// town halls and their gas buildings; every other faction's rows refuse creep, all but their gas
/// buildings; no row both requires and refuses it. 26 rows require (13 per creep faction: the
/// `3x3Creep`, `2x2Creep` and `2x2Creep2` footprints) and 31 refuse (evidence
/// `docs/evidence/2026-12-02-creep.md`).
#[test]
fn the_rows_follow_the_5_0_14_footprints() -> TestResult {
    let (world, _) = creeped_world()?;
    let mut by_faction: BTreeMap<FactionId, Vec<&UnitArchetype>> = BTreeMap::new();
    for (arch, _) in structures(&world) {
        by_faction.entry(arch.faction).or_default().push(arch);
    }
    let creep_factions: Vec<FactionId> = by_faction
        .iter()
        .filter(|(_, rows)| {
            rows.iter()
                .any(|arch| arch.placement_requires.has(PlacementFlag::Creep))
        })
        .map(|(faction, _)| *faction)
        .collect();
    assert_eq!(creep_factions.len(), 2, "two factions build on creep");
    for (faction, rows) in &by_faction {
        for arch in rows {
            let requires = arch.placement_requires.has(PlacementFlag::Creep);
            let refuses = arch.placement_excludes.has(PlacementFlag::Creep);
            let gas_building = arch.capabilities.is_gas_extractor;
            let hall = arch.placement_excludes.has(PlacementFlag::NearResources);
            if creep_factions.contains(faction) {
                assert!(!refuses, "{}", arch.slug);
                assert_eq!(requires, !gas_building && !hall, "{}", arch.slug);
            } else {
                assert!(!requires, "{}", arch.slug);
                assert_eq!(refuses, !gas_building, "{}", arch.slug);
            }
        }
    }
    assert_eq!(requiring(&world).len(), 26);
    // 31 with the Warp Gate analogue (plan 2026-12-02-morphs-larva-warpin-power WP6).
    assert_eq!(refusing(&world).len(), 31);
    Ok(())
}

/// The fixture is what the other tests assume: the source stands grown, [`ON_CREEP`]'s 5×5
/// square is creeped, and [`OFF_CREEP`]'s is bare.
#[test]
fn the_fixture_has_creep_where_the_tests_need_it() -> TestResult {
    let (world, source) = creeped_world()?;
    assert!(world.creep().source_of(source).is_some());
    assert_eq!(first_cell(&world, ON_CREEP, (5, 5), false), None);
    assert_eq!(first_cell(&world, OFF_CREEP, (5, 5), true), None);
    Ok(())
}

/// D-6: every row that refuses creep hears `OnCreep` for a site with a creeped cell, and is
/// refused at admission naming that flag and the first creeped cell; off creep the rule passes.
#[test]
fn a_row_refusing_creep_is_refused_on_creep() -> TestResult {
    let (probe, _) = creeped_world()?;
    let rows = refusing(&probe);
    assert_ne!(rows.len(), 0);
    for structure in rows {
        let (mut world, _) = creeped_world()?;
        // That a module touches the structure it serves is another rule's business.
        world.catalog.get_mut(structure)?.capabilities.extra_lines = None;
        let size = footprint(world.catalog.get(structure)?).ok_or("not a structure")?;
        assert_eq!(
            world.preview_site(ME, structure, ON_CREEP.0, ON_CREEP.1),
            Err(SiteRefusal::OnCreep),
            "{structure:?}"
        );
        assert_eq!(
            world.preview_site(ME, structure, OFF_CREEP.0, OFF_CREEP.1),
            Ok(()),
            "{structure:?}"
        );
        if !raisable(&world, structure)? {
            continue;
        }
        let cell = first_cell(&world, ON_CREEP, size, true).ok_or("no creeped cell")?;
        let builder = builder_for(&mut world, structure, (4, 4))?;
        assert_eq!(
            admit(&mut world, builder, structure, ON_CREEP)?,
            Err(GameCommandError::Build(BuildRejection::FlaggedSite {
                flag: PlacementFlag::Creep,
                cell,
            })),
            "{structure:?}"
        );
        assert!(admit(&mut world, builder, structure, OFF_CREEP)?.is_ok());
    }
    Ok(())
}

/// D-6: every row that requires creep hears `NeedsCreep` off creep and on a site that is only
/// partly creeped, is refused at admission naming the first cell without creep, and is admitted
/// on a creeped site.
#[test]
fn a_row_requiring_creep_is_refused_off_creep() -> TestResult {
    let (probe, _) = creeped_world()?;
    let rows = requiring(&probe);
    assert_ne!(rows.len(), 0);
    for structure in rows {
        let (mut world, _) = creeped_world()?;
        let size = footprint(world.catalog.get(structure)?).ok_or("not a structure")?;
        // A site across the creep's western edge: some cells creeped, some not.
        let edge = (0..SIDE - size.0)
            .map(|x| (x, SOURCE_SITE.1))
            .find(|&corner| {
                first_cell(&world, corner, size, true).is_some()
                    && first_cell(&world, corner, size, false).is_some()
            })
            .ok_or("no site across the creep edge")?;
        // The crawler analogues also refuse `Fogged`: every site is kept in sight.
        watch(&mut world, structure, &[OFF_CREEP, ON_CREEP, edge])?;
        assert_eq!(
            world.preview_site(ME, structure, OFF_CREEP.0, OFF_CREEP.1),
            Err(SiteRefusal::NeedsCreep),
            "{structure:?}"
        );
        assert_eq!(
            world.preview_site(ME, structure, ON_CREEP.0, ON_CREEP.1),
            Ok(()),
            "{structure:?}"
        );
        assert_eq!(
            world.preview_site(ME, structure, edge.0, edge.1),
            Err(SiteRefusal::NeedsCreep),
            "{structure:?}"
        );
        // A morph-only row keeps its flag (its preview is checked above) but no builder raises
        // it (plan `2026-12-02-morphs-larva-warpin-power` D-3; WP4's Greater Spire analogue).
        if world.catalog.get(structure)?.morph_only {
            continue;
        }
        let builder = builder_for(&mut world, structure, (4, 4))?;
        for corner in [OFF_CREEP, edge] {
            let cell = first_cell(&world, corner, size, false).ok_or("no bare cell")?;
            assert_eq!(
                admit(&mut world, builder, structure, corner)?,
                Err(GameCommandError::Build(BuildRejection::MissingFlag {
                    flag: PlacementFlag::Creep,
                    cell,
                })),
                "{structure:?} at {corner:?}"
            );
        }
        assert!(admit(&mut world, builder, structure, ON_CREEP)?.is_ok());
    }
    Ok(())
}

/// D-6 with S7: the Hatchery-family rows and the gas buildings accept either. The creep hall
/// analogue is admitted on creep and off it; its faction's extractor on a geyser inside the
/// creep and on one outside it.
#[test]
fn town_halls_and_gas_buildings_accept_either() -> TestResult {
    let (probe, _) = creeped_world()?;
    let hall = creep_hall(&probe)?;
    let extractor = extractor_of(&probe, hall)?;
    assert!(accepts_either(probe.catalog.get(extractor)?));
    for site in [ON_CREEP, OFF_CREEP] {
        let (mut world, _) = creeped_world()?;
        assert_eq!(world.preview_site(ME, hall, site.0, site.1), Ok(()));
        let builder = builder_for(&mut world, hall, (4, 4))?;
        assert!(admit(&mut world, builder, hall, site)?.is_ok(), "{site:?}");
    }
    for node in [GAS_IN_CREEP, GAS_OFF_CREEP] {
        let (mut world, _) = creeped_world()?;
        let site = (node.0 - 1, node.1 - 1);
        assert_eq!(world.preview_site(ME, extractor, site.0, site.1), Ok(()));
        let builder = builder_for(&mut world, extractor, (4, 4))?;
        assert!(
            admit(&mut world, builder, extractor, site)?.is_ok(),
            "{node:?}"
        );
    }
    // The geyser inside the creep's reach really is surrounded by creep.
    let ring = first_cell(
        &probe,
        (GAS_IN_CREEP.0 - 2, GAS_IN_CREEP.1 + 2),
        (5, 1),
        false,
    );
    assert_eq!(ring, None, "the row above the geyser is creeped");
    Ok(())
}

/// D-6: the preview equals admission for a row refusing creep and a row requiring it, at every
/// site along a line across the creep's edge.
#[test]
fn the_preview_equals_admission_across_the_edge() -> TestResult {
    let (probe, _) = creeped_world()?;
    let rows = [
        *refusing(&probe).first().ok_or("no row refuses creep")?,
        *requiring(&probe).first().ok_or("no row requires creep")?,
    ];
    for structure in rows {
        let (mut world, _) = creeped_world()?;
        let builder = builder_for(&mut world, structure, (4, 40))?;
        let mut verdicts: BTreeMap<String, u32> = BTreeMap::new();
        for x in 2..SOURCE_SITE.0 - 4 {
            let site = (x, SOURCE_SITE.1);
            let preview = world.preview_site(ME, structure, site.0, site.1);
            let outcome = admit(&mut world, builder, structure, site)?;
            assert_eq!(preview, as_refusal(&outcome), "{structure:?} at {site:?}");
            *verdicts.entry(format!("{preview:?}")).or_default() += 1;
        }
        assert_eq!(verdicts.len(), 2, "{structure:?}: {verdicts:?}");
    }
    Ok(())
}

/// D-6: the arrival check judges the creep of its own tick. A row requiring creep is admitted
/// on the cells its source claimed last; the source dies, those cells recede first, and the
/// builder arriving later gives the order up with `MissingFlag`.
#[test]
fn arrival_rechecks_the_creep() -> TestResult {
    let (mut world, source) = creeped_world()?;
    let structure = *requiring(&world).first().ok_or("no row requires creep")?;
    let size = footprint(world.catalog.get(structure)?).ok_or("not a structure")?;
    let state = world.creep().source_of(source).ok_or("no source")?;
    let claimed = state
        .order()
        .get(..state.cursor() as usize)
        .ok_or("cursor past the order")?;
    // Recession removes the claimed cells in reverse order, so the fully creeped site whose
    // latest-claimed cell comes last in the order loses its creep first.
    let place = |cell: (u32, u32)| claimed.iter().position(|&c| c == cell.1 * SIDE + cell.0);
    let source_cells = site_cells(SOURCE_SITE, (5, 5));
    let corner = (0..=SIDE - size.1)
        .flat_map(|y| (0..=SIDE - size.0).map(move |x| (x, y)))
        .filter(|&corner| {
            let cells = site_cells(corner, size);
            cells.iter().all(|&cell| place(cell).is_some())
                && !cells.iter().any(|cell| source_cells.contains(cell))
        })
        .max_by_key(|&corner| site_cells(corner, size).into_iter().filter_map(place).max())
        .ok_or("no fully creeped site")?;
    let far = if corner.1 < SIDE / 2 { SIDE - 4 } else { 4 };
    let builder = builder_for(&mut world, structure, (corner.0, far))?;
    assert!(admit(&mut world, builder, structure, corner)?.is_ok());
    world.entities.get_mut(&source).ok_or("no source")?.hp = SimScalar::ZERO;
    for _ in 0..ARRIVAL_LIMIT {
        step(&mut world, Vec::new());
        assert!(
            !world
                .entities
                .values()
                .any(|entity| entity.unit_type_id == structure),
            "the foundation stood on receded creep"
        );
        if let Some(event) = world.task_events().first() {
            let TaskEventKind::BuildAbandoned(rejection) = &event.kind else {
                return Err(format!("unexpected event {event:?}").into());
            };
            let cell = first_cell(&world, corner, size, false).ok_or("the site kept its creep")?;
            assert_eq!(
                *rejection,
                BuildRejection::MissingFlag {
                    flag: PlacementFlag::Creep,
                    cell,
                }
            );
            return Ok(());
        }
    }
    Err("the builder neither built nor gave up".into())
}

/// The shipped sources (plan census, `docs/evidence/2026-12-02-creep.md`): exactly the town hall
/// analogues that accept creep name a source, and each names the town hall rule, the one with a
/// build mask (`makeCreep8x6`); each row only an ability lays (the Creep Tumor analogue, plan
/// D-10, and the Nydus Worm analogue, plan `2026-12-09-nydus-network` D-8) names a rule with
/// neither a build mask nor a delay (`makeCreep4x4`, the Worm's own growth). No other
/// structure and no unit names one.
#[test]
fn the_town_halls_that_accept_creep_name_the_town_hall_source() -> TestResult {
    let catalogs = sim_fixtures::shipped_catalogs();
    let rule = catalogs
        .units
        .creep_rules()
        .sources()
        .iter()
        .find(|rule| rule.build.is_some())
        .ok_or("no creep rule with a build mask")?
        .name
        .clone();
    let laid_rules: Vec<_> = catalogs
        .units
        .creep_rules()
        .sources()
        .iter()
        .filter(|rule| rule.build.is_none() && rule.delay_ticks == SimScalar::ZERO)
        .map(|rule| Some(rule.name.clone()))
        .collect();
    assert!(
        !laid_rules.is_empty(),
        "no creep rule without a build mask and a delay"
    );
    let mut laid = 0;
    let mut named = 0;
    for arch in catalogs.units.archetypes() {
        let hall = footprint(arch).is_some()
            && accepts_either(arch)
            && arch.placement_excludes.has(PlacementFlag::NearResources);
        if arch.placed_by_ability {
            assert!(
                laid_rules.contains(&arch.capabilities.creep_source),
                "{}",
                arch.slug
            );
            laid += usize::from(!catalogs.units.factions().is_derived(arch.faction));
        } else {
            let expected = hall.then(|| rule.clone());
            assert_eq!(arch.capabilities.creep_source, expected, "{}", arch.slug);
        }
        named += usize::from(hall && !catalogs.units.factions().is_derived(arch.faction));
    }
    assert_eq!(named, 3, "the authored Hatchery, Lair and Hive analogues");
    assert_eq!(laid, 2, "the authored Creep Tumor and Nydus Worm analogues");
    Ok(())
}

/// End to end on shipped data, with no catalog edit: a town hall analogue that names a source,
/// standing complete, has its grown creep, and a builder of its faction orders a tech structure
/// that requires creep (one whose prerequisites the town hall alone meets) onto that creep, walks
/// there and lays its foundation; the same order off creep is refused with `MissingFlag`.
#[test]
fn a_builder_places_tech_on_its_town_halls_creep() -> TestResult {
    let cells = vec![MapCell::default_ground(CliffLevel(0)); (SIDE * SIDE) as usize];
    let map = GameMap::from_cells(SIDE, SIDE, cells, Vec::new(), Vec::new())?;
    let mut world = sim_fixtures::try_world(map, 31)?;
    world.player_resources[PlayerSlot::ALL[0]].minerals = RICH;
    world.player_resources[PlayerSlot::ALL[0]].gas = RICH;
    let hall = world
        .catalog
        .archetypes()
        .find(|arch| arch.capabilities.creep_source.is_some())
        .ok_or("no shipped structure names a creep source")?;
    let (hall, hall_slug) = (hall.unit_type_id, hall.slug.clone());
    let tech = world
        .catalog
        .archetypes()
        .find(|arch| {
            arch.placement_requires.has(PlacementFlag::Creep)
                && !arch.placement_excludes.has(PlacementFlag::Fogged)
                && !arch.requires_structures.is_empty()
                && arch
                    .requires_structures
                    .iter()
                    .all(|slug| *slug == hall_slug)
        })
        .ok_or("no tech row needs only the town hall")?
        .unit_type_id;
    world.spawn_structure(hall, ME, SOURCE_SITE.0, SOURCE_SITE.1)?;
    let size = footprint(world.catalog.get(tech)?).ok_or("not a structure")?;
    assert_eq!(
        first_cell(&world, ON_CREEP, size, false),
        None,
        "grown creep"
    );
    let builder = builder_for(&mut world, tech, (12, 20))?;
    assert_eq!(
        admit(&mut world, builder, tech, OFF_CREEP)?,
        Err(GameCommandError::Build(BuildRejection::MissingFlag {
            flag: PlacementFlag::Creep,
            cell: OFF_CREEP,
        }))
    );
    assert_eq!(world.preview_site(ME, tech, ON_CREEP.0, ON_CREEP.1), Ok(()));
    assert!(admit(&mut world, builder, tech, ON_CREEP)?.is_ok());
    for _ in 0..ARRIVAL_LIMIT {
        step(&mut world, Vec::new());
        if world
            .entities
            .values()
            .any(|entity| entity.unit_type_id == tech)
        {
            return Ok(());
        }
        if let Some(event) = world.task_events().first() {
            return Err(format!("the build ended: {event:?}").into());
        }
    }
    Err("the builder never laid the foundation".into())
}
