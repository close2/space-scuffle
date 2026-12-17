//! P-2 to P-4 of plan `2026-12-16-per-faction-creep` (D-3): whose creep each cell is, through
//! the public tick API.
//!
//! # Responsibility
//! Proves the attribution rule on worlds with real creep of two factions:
//! - every cell with creep is in exactly one faction's bitset and no other cell is in any, and a
//!   supported cell's faction is its oldest live supporter's (P-2);
//! - the attribution kept tick by tick equals the one rebuilt from the sources and patches alone,
//!   over random sources of two factions that overlap and die, and generators that switch (P-3);
//! - two overlapping sources of different factions: the overlap is the older's; when the older
//!   dies the overlap is the younger's at once, and the older's lone cells recede in the older's
//!   faction (P-4).
//!
//! # How it fits
//! The sources are complete town halls whose rows name a creep source (their start creep grows
//! at once, creep plan AB-9) and units with a creep generation switch, of two factions that both
//! spread creep. Rows are chosen by their data, never named (charter §3.3); with the shipped
//! data the two factions are a faction and the one derived from it.
//!
//! # Invariants
//! - Behaviour is reached through `step`; setup may spawn, kill or switch an entity between
//!   steps, never while a test measures.
//! - The attribution is presentation: the tests only read it.

use proptest::prelude::*;
use sim_core::SimWorld;
use sim_map::{CliffLevel, GameMap, MapCell};
use sim_types::{
    EntityId, FactionId, PlacementFlag, PlayerCommand, PlayerId, ShapeKind, SimScalar, SimVec2,
    Tick, TickBundle, UnitOrder, UnitTypeId,
};
use std::collections::BTreeMap;
use std::error::Error;

type TestResult = Result<(), Box<dyn Error>>;

const SIDE: u32 = 96;

fn step(world: &mut SimWorld) {
    step_with(world, Vec::new());
}

fn step_with(world: &mut SimWorld, commands: Vec<PlayerCommand>) {
    let bundle = TickBundle {
        tick: Tick(world.current_tick),
        commands,
        state_checksum: None,
    };
    world.step(&bundle);
    assert_eq!(world.diagnostics(), []);
}

/// A structure row `row`'s creep generation switch requires, if any.
fn required_structure(world: &SimWorld, row: UnitTypeId) -> Option<UnitTypeId> {
    let spec = world
        .catalog
        .get(row)
        .ok()?
        .capabilities
        .creep_generation
        .as_ref()?;
    let slug = spec.requires_any_structure.first()?;
    world
        .catalog
        .get_by_slug(slug)
        .map(|arch| arch.unit_type_id)
}

fn flat_world(seed: u64) -> Result<SimWorld, Box<dyn Error>> {
    let cells = vec![MapCell::default_ground(CliffLevel(0)); (SIDE * SIDE) as usize];
    let map = GameMap::from_cells(SIDE, SIDE, cells, Vec::new(), Vec::new())?;
    Ok(sim_fixtures::try_world(map, seed)?)
}

/// Two creep-spreading town halls of different factions: the first such row of the lowest
/// faction, and the first of the next faction.
fn two_halls(world: &SimWorld) -> Result<[(UnitTypeId, FactionId); 2], Box<dyn Error>> {
    let mut by_faction: BTreeMap<FactionId, UnitTypeId> = BTreeMap::new();
    for arch in world.catalog.archetypes() {
        if arch.capabilities.creep_source.is_some()
            && matches!(arch.shape, ShapeKind::BuildingDome { .. })
            && arch.placement_excludes.has(PlacementFlag::NearResources)
        {
            by_faction.entry(arch.faction).or_insert(arch.unit_type_id);
        }
    }
    let mut halls = by_faction.into_iter().map(|(faction, id)| (id, faction));
    match (halls.next(), halls.next()) {
        (Some(first), Some(second)) => Ok([first, second]),
        _ => Err("two factions with a creep-spreading town hall".into()),
    }
}

/// A unit type of `faction` with a creep generation switch, if it has one.
fn generator_of(world: &SimWorld, faction: FactionId) -> Option<UnitTypeId> {
    world
        .catalog
        .archetypes()
        .find(|arch| arch.faction == faction && arch.capabilities.creep_generation.is_some())
        .map(|arch| arch.unit_type_id)
}

/// Whether bit `cell` of `words` is set.
fn bit(words: &[u64], cell: u32) -> bool {
    words
        .get((cell / 64) as usize)
        .is_some_and(|word| word & (1 << (cell % 64)) != 0)
}

/// The live sources whose claimed prefix holds `cell`, in entity order.
fn supporters(world: &SimWorld, cell: u32) -> Vec<(EntityId, FactionId)> {
    world
        .creep()
        .sources()
        .iter()
        .filter(|source| source.order()[..source.cursor() as usize].contains(&cell))
        .map(|source| (source.entity(), source.faction()))
        .collect()
}

/// P-2 and P-3 on `world` now: every creep cell in exactly one bitset, no other cell in any, a
/// supported cell's faction its oldest supporter's, and the kept attribution equal to the
/// rebuilt one.
fn check_attribution(world: &SimWorld) {
    let creep = world.creep();
    let field = creep.field();
    let attribution = creep.attribution();
    for cell in 0..SIDE * SIDE {
        let owners = attribution
            .factions()
            .iter()
            .filter(|(_, words)| bit(words, cell))
            .count();
        let has = field.has_creep_index(cell);
        assert_eq!(
            owners,
            usize::from(has),
            "tick {}: cell {cell}",
            world.current_tick
        );
        if has && field.support()[cell as usize] > 0 {
            let oldest = supporters(world, cell).first().map(|(_, faction)| *faction);
            assert_eq!(
                attribution.faction_of(cell),
                oldest,
                "tick {}: supported cell {cell} is its oldest supporter's",
                world.current_tick
            );
        }
    }
    assert!(
        attribution.agrees_with(&creep.rebuilt_attribution()),
        "tick {}: the kept attribution equals the rebuilt one",
        world.current_tick
    );
}

/// P-4: the overlap of two sources of different factions is the older's; when the older dies,
/// the overlap is the younger's at once, and the older's lone cells recede in the older's
/// faction until they are gone.
#[test]
fn older_source_holds_the_overlap() -> TestResult {
    let mut world = flat_world(17)?;
    let [(older_type, older_faction), (younger_type, younger_faction)] = two_halls(&world)?;
    let older = world.spawn_structure(older_type, PlayerId(0), 28, 28)?;
    let younger = world.spawn_structure(younger_type, PlayerId(1), 40, 28)?;
    assert!(older < younger, "premise: the first spawned is older");
    step(&mut world);
    check_attribution(&world);
    let field = world.creep().field();
    let mut overlap = Vec::new();
    let mut lone = Vec::new();
    for cell in 0..SIDE * SIDE {
        if !field.has_creep_index(cell) {
            continue;
        }
        let held: Vec<EntityId> = supporters(&world, cell).iter().map(|s| s.0).collect();
        let faction = world.creep().attribution().faction_of(cell);
        match held.as_slice() {
            [a, b] if *a == older && *b == younger => {
                assert_eq!(faction, Some(older_faction), "overlap cell {cell}");
                overlap.push(cell);
            }
            [a] if *a == older => {
                assert_eq!(faction, Some(older_faction));
                lone.push(cell);
            }
            [b] if *b == younger => assert_eq!(faction, Some(younger_faction)),
            other => return Err(format!("cell {cell} held by {other:?}").into()),
        }
    }
    assert!(!overlap.is_empty(), "premise: the creep overlaps");
    assert!(!lone.is_empty(), "premise: the older has cells of its own");

    world.entities.get_mut(&older).ok_or("the older hall")?.hp = SimScalar::ZERO;
    // The dead hall is reaped, and its source stops on the creep phase that no longer finds it.
    for _ in 0..4 {
        if world.creep().source_of(older).is_none() {
            break;
        }
        step(&mut world);
        check_attribution(&world);
    }
    assert!(
        world.creep().source_of(older).is_none(),
        "the older source stopped"
    );
    let attribution = world.creep().attribution();
    for &cell in &overlap {
        assert_eq!(
            attribution.faction_of(cell),
            Some(younger_faction),
            "overlap cell {cell} is the younger's at once"
        );
    }
    let mut receded = 0;
    for _ in 0..600 {
        let attribution = world.creep().attribution();
        let field = world.creep().field();
        for &cell in &lone {
            if field.has_creep_index(cell) {
                assert_eq!(
                    attribution.faction_of(cell),
                    Some(older_faction),
                    "lone cell {cell} recedes in the older's faction"
                );
            }
        }
        step(&mut world);
        check_attribution(&world);
        receded = lone
            .iter()
            .filter(|&&cell| !world.creep().field().has_creep_index(cell))
            .count();
    }
    // One cell recedes per 18.75 ticks (creep plan D-5): 600 ticks take 32 of them.
    assert!(receded >= 30, "the older's lone cells recede ({receded})");
    Ok(())
}

/// One random source of a P-3 world: which faction's row, where, and when it stops.
#[derive(Debug, Clone)]
struct HallPlan {
    second_faction: bool,
    site: (u32, u32),
    dies_at: Option<u32>,
}

/// One random generator of a P-3 world: which faction's row, where, and when its switch is on.
#[derive(Debug, Clone)]
struct GeneratorPlan {
    second_faction: bool,
    site: (i32, i32),
    on: (u32, u32),
}

fn hall_plan() -> impl Strategy<Value = HallPlan> {
    (
        any::<bool>(),
        (8_u32..80, 8_u32..80),
        proptest::option::of(1_u32..160),
    )
        .prop_map(|(second_faction, site, dies_at)| HallPlan {
            second_faction,
            site,
            dies_at,
        })
}

fn generator_plan() -> impl Strategy<Value = GeneratorPlan> {
    (
        any::<bool>(),
        (6_i32..90, 6_i32..90),
        (0_u32..80, 0_u32..140),
    )
        .prop_map(|(second_faction, site, (start, length))| GeneratorPlan {
            second_faction,
            site,
            on: (start, start + length),
        })
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 8, ..ProptestConfig::default() })]

    /// P-3: over random sources of two factions that overlap and die, and generators of both
    /// whose switches turn on and off, the kept attribution equals the rebuilt one on every
    /// tick, and P-2's invariants hold.
    #[test]
    fn incremental_equals_rebuilt(
        halls in proptest::collection::vec(hall_plan(), 1..5),
        generators in proptest::collection::vec(generator_plan(), 0..3),
    ) {
        let mut world = flat_world(23).map_err(|e| TestCaseError::fail(e.to_string()))?;
        let types = two_halls(&world).map_err(|e| TestCaseError::fail(e.to_string()))?;
        let mut spawned = Vec::new();
        for plan in &halls {
            let (row, _) = types[usize::from(plan.second_faction)];
            // A site another hall already holds is skipped: placement refuses it.
            if let Ok(id) = world.spawn_structure(row, PlayerId(0), plan.site.0, plan.site.1) {
                spawned.push((id, plan.dies_at));
            }
        }
        let mut units = Vec::new();
        for (index, plan) in generators.iter().enumerate() {
            let faction = types[usize::from(plan.second_faction)].1;
            let Some(row) = generator_of(&world, faction) else { continue };
            // The switch turns on only beside a completed structure it requires (5.0.14
            // `HaveLair`); one is set down in a corner for each generator.
            let corner = 4 + 10 * u32::try_from(index).unwrap_or(0);
            if let Some(required) = required_structure(&world, row) {
                // A corner another structure holds is skipped: the switch is then refused.
                if world.spawn_structure(required, PlayerId(1), corner, 84).is_err() {
                    continue;
                }
            }
            let at = SimVec2::from_i32(plan.site.0, plan.site.1);
            if let Ok(id) = world.spawn_unit(row, PlayerId(1), at) {
                units.push((id, plan.on));
            }
        }
        for tick in 0..220_u32 {
            for &(id, dies_at) in &spawned {
                if dies_at == Some(tick) {
                    if let Some(hall) = world.entities.get_mut(&id) {
                        hall.hp = SimScalar::ZERO;
                    }
                }
            }
            let commands = units
                .iter()
                .filter(|(_, (on, off))| tick == *on || tick == *off)
                .map(|&(id, (on, _))| PlayerCommand {
                    player_id: PlayerId(1),
                    entities: vec![id],
                    order: UnitOrder::SetCreepGeneration { on: tick == on },
                    queue: false,
                })
                .collect();
            step_with(&mut world, commands);
            check_attribution(&world);
        }
    }
}
