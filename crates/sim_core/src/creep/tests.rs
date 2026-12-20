//! Unit tests of the creep field, sources and patches (plan `2026-12-02-creep` D-4, D-5) on
//! small hand-made maps and rules, without a world.

use super::*;
use crate::catalog::CreepRules;
use sim_map::{CliffLevel, GameMap, MapCell};
use std::error::Error;

type TestResult = Result<(), Box<dyn Error>>;

const ONE: &str = "(area: (0, 0, 1, 1), rows: [\"o\"])";
const THREE: &str = "(area: (-1, -1, 2, 2), rows: [\"ooo\", \"ooo\", \"ooo\"])";
const FIVE: &str =
    "(area: (-2, -2, 3, 3), rows: [\"ooooo\", \"ooooo\", \"ooooo\", \"ooooo\", \"ooooo\"])";

/// Rules with one source `s`: build `ONE`, the given birth mask, grown `FIVE`, the given period
/// and count, and the given decay.
fn rules(birth: &str, period: &str, count: u16, decay: &str) -> Result<CreepRules, Box<dyn Error>> {
    let text = format!(
        "(sources: [(name: \"s\", build_mask: Some({ONE}), birth_mask: {birth}, \
         grown_mask: {FIVE}, start_mask: {FIVE}, period_ticks: {period}, delay_ticks: 0.0, \
         cells_per_period: {count})], decay: {decay})"
    );
    Ok(CreepRules::from_ron_str(&text)?)
}

fn default_rules() -> Result<CreepRules, Box<dyn Error>> {
    rules(THREE, "2.5", 1, "(step_ticks: 1.5, cells_per_step: 1)")
}

fn flat(side: u32) -> Result<GameMap, Box<dyn Error>> {
    let cells = vec![MapCell::default_ground(CliffLevel(0)); (side * side) as usize];
    Ok(GameMap::from_cells(
        side,
        side,
        cells,
        Vec::new(),
        Vec::new(),
    )?)
}

const SOURCE: CreepSourceId = CreepSourceId(0);
/// The faction of every test source.
const F: FactionId = FactionId(2);

fn tick_world(world: &mut CreepWorld, rules: &CreepRules) -> Vec<SimulationDiagnostic> {
    let mut diagnostics = Vec::new();
    let existing = world.patches.len();
    world.grow(rules, Tick(0), &mut diagnostics);
    world.recede(rules.decay(), existing, Tick(0), &mut diagnostics);
    assert!(
        world
            .attribution()
            .agrees_with(&world.rebuilt_attribution()),
        "the kept attribution equals the rebuilt one (P-3)"
    );
    diagnostics
}

#[test]
fn a_new_field_has_no_creep_and_reads_false_off_the_map() {
    let field = CreepField::new(10, 7);
    assert_eq!((field.width(), field.height()), (10, 7));
    assert_eq!(field.words().len(), 2);
    assert_eq!(field.count(), 0);
    assert!(!field.has_creep(0, 0));
    assert!(!field.has_creep(10, 0));
    assert!(!field.has_creep_at(SimVec2::from_i32(-1, 2)));
    assert_eq!(field.support_at(99, 99), 0);
}

#[test]
fn support_sets_creep_and_overflow_and_underflow_are_errors() -> TestResult {
    let mut field = CreepField::new(4, 4);
    assert!(field.add_support(5)?);
    assert!(
        !field.add_support(5)?,
        "a second source passes a creeped cell free"
    );
    assert!(field.has_creep(1, 1));
    assert_eq!(field.support_at(1, 1), 2);
    for _ in 2..255 {
        field.add_support(5)?;
    }
    assert_eq!(
        field.add_support(5),
        Err(CreepError::SupportOverflow { cell: 5 })
    );
    assert_eq!(field.support_at(1, 1), 255);
    assert_eq!(
        field.remove_support(6),
        Err(CreepError::SupportUnderflow { cell: 6 })
    );
    assert_eq!(
        field.add_support(16),
        Err(CreepError::SupportOverflow { cell: 16 })
    );
    Ok(())
}

#[test]
fn creep_near_reaches_a_cells_closest_point() -> TestResult {
    let mut field = CreepField::new(8, 8);
    field.add_support(3 * 8 + 5)?; // cell (5, 3): x in [5, 6), y in [3, 4)
    let point = SimVec2::from_i32(3, 3) + SimVec2::new(SimScalar::HALF, SimScalar::HALF);
    // (3.5, 3.5) is 1.5 from the cell's left edge.
    assert!(!field.has_creep_near(point, SimScalar::ONE));
    assert!(field.has_creep_near(point, SimScalar::from_num(1.5)));
    assert!(field.has_creep_at(SimVec2::from_i32(5, 3)));
    assert!(!field.has_creep_at(SimVec2::from_i32(4, 3)));
    // The corner (6, 4) of the cell lies √2 from (7, 5).
    assert!(!field.has_creep_near(SimVec2::from_i32(7, 5), SimScalar::from_num(1.41)));
    assert!(field.has_creep_near(SimVec2::from_i32(7, 5), SimScalar::from_num(1.42)));
    assert!(!field.has_creep_near(SimVec2::from_i32(0, 0), -SimScalar::ONE));
    Ok(())
}

#[test]
fn a_build_stage_holds_its_mask_and_birth_replaces_it_without_a_gap() -> TestResult {
    let map = flat(16)?;
    let rules = default_rules()?;
    let mut world = CreepWorld::new(16, 16);
    let source = (EntityId(7), SOURCE, (8, 8), F);
    world.activate(&map, &rules, source, CreepStage::Build)?;
    assert_eq!(world.field.count(), 1);
    assert_eq!(world.sources[0].phase, CreepPhase::Build);
    // A build-stage source does not grow.
    for _ in 0..10 {
        assert_eq!(tick_world(&mut world, &rules), []);
    }
    assert_eq!(world.field.count(), 1);
    world.activate(&map, &rules, source, CreepStage::Birth)?;
    assert_eq!(world.sources.len(), 1);
    assert_eq!(world.sources[0].phase, CreepPhase::Growing);
    assert_eq!(world.field.count(), 9);
    assert!(
        world.patches.is_empty(),
        "the build cell is inside the birth mask"
    );
    assert_eq!(world.rebuilt_support(), world.field.support);
    Ok(())
}

/// WP6 (AB-12): a waiting source holds no cell and counts one tick per grow step; once its
/// delay has elapsed it takes its mask and carries the ticks past the delay into its first
/// period. Waiting again for an entity with a source changes nothing; stopping a waiting source
/// leaves no patch.
#[test]
fn a_waiting_source_counts_its_delay_and_carries_the_rest_into_its_period() -> TestResult {
    let map = flat(16)?;
    let rules = default_rules()?;
    let mut world = CreepWorld::new(16, 16);
    let source = (EntityId(3), SOURCE, (8, 8), F);
    let delay = SimScalar::from_num(2.5);
    world.wait(source);
    world.wait(source);
    assert_eq!(world.sources.len(), 1);
    assert_eq!(world.sources[0].phase, CreepPhase::Delay);
    for tick in 1..=2 {
        assert_eq!(tick_world(&mut world, &rules), []);
        assert!(!world.delay_elapsed(EntityId(3), delay), "tick {tick}");
        assert_eq!(world.field.count(), 0);
    }
    assert_eq!(tick_world(&mut world, &rules), []);
    assert!(world.delay_elapsed(EntityId(3), delay));
    // The rule's own delay is 0, so the whole three ticks carry; 3 >= 2.5 claims next tick.
    world.activate_after_delay(&map, &rules, source, CreepStage::Birth)?;
    assert_eq!(world.sources[0].phase, CreepPhase::Growing);
    assert_eq!(world.sources[0].period_acc, SimScalar::from_i32(3));
    assert_eq!(world.field.count(), 9);
    assert_eq!(tick_world(&mut world, &rules), []);
    assert_eq!(
        world.field.count(),
        10,
        "the carried ticks complete a period at once"
    );

    let waiting = (EntityId(4), SOURCE, (2, 2), F);
    world.wait(waiting);
    let taken = world.sources.remove(0);
    world.stop(taken)?;
    let waiter = world.sources.remove(0);
    assert_eq!(waiter.entity, EntityId(4));
    let patches = world.patches.len();
    world.stop(waiter)?;
    assert_eq!(
        world.patches.len(),
        patches,
        "a waiting source leaves no patch"
    );
    Ok(())
}

#[test]
fn growth_claims_one_cell_per_exact_period_then_is_grown() -> TestResult {
    let map = flat(16)?;
    let rules = default_rules()?;
    let mut world = CreepWorld::new(16, 16);
    world.activate(
        &map,
        &rules,
        (EntityId(1), SOURCE, (8, 8), F),
        CreepStage::Birth,
    )?;
    // Period 2.5: claims on ticks 3, 5, 8, 10, 13, … (⌈2.5 k⌉).
    let mut claims = Vec::new();
    for tick in 1..=60_u32 {
        let before = world.field.count();
        assert_eq!(tick_world(&mut world, &rules), []);
        if world.field.count() > before {
            claims.push(tick);
        }
    }
    let expected: Vec<u32> = (1..=16).map(|k: u32| (5 * k).div_ceil(2)).collect();
    assert_eq!(claims, expected);
    assert_eq!(world.field.count(), 25);
    assert_eq!(world.sources[0].phase, CreepPhase::Grown);
    Ok(())
}

#[test]
fn a_shared_cell_is_passed_free_and_several_cells_per_period_are_claimed() -> TestResult {
    let map = flat(16)?;
    let rules = rules(THREE, "1.0", 3, "(step_ticks: 1.0, cells_per_step: 1)")?;
    let mut world = CreepWorld::new(16, 16);
    world.activate(
        &map,
        &rules,
        (EntityId(1), SOURCE, (8, 8), F),
        CreepStage::Birth,
    )?;
    world.activate(
        &map,
        &rules,
        (EntityId(2), SOURCE, (10, 8), F),
        CreepStage::Birth,
    )?;
    // Two 3 × 3 births two cells apart share one column.
    assert_eq!(world.field.count(), 15);
    tick_world(&mut world, &rules);
    // Each source claims three new cells, passing the shared ones.
    assert_eq!(world.field.count(), 21);
    assert_eq!(world.rebuilt_support(), world.field.support);
    Ok(())
}

#[test]
fn a_stopped_source_recedes_farthest_first_and_shared_cells_stay() -> TestResult {
    let map = flat(16)?;
    let rules = default_rules()?;
    let mut world = CreepWorld::new(16, 16);
    world.activate(
        &map,
        &rules,
        (EntityId(1), SOURCE, (5, 8), F),
        CreepStage::Start,
    )?;
    world.activate(
        &map,
        &rules,
        (EntityId(2), SOURCE, (8, 8), F),
        CreepStage::Start,
    )?;
    assert_eq!(world.field.count(), 40);
    let first = world.sources.remove(0);
    let order: Vec<u32> = first.order.clone();
    world.stop(first)?;
    assert_eq!(world.patches.len(), 1);
    let patch: Vec<u32> = world.patches[0].cells.clone();
    // Shared cells (x = 6, 7) keep their support and are not in the patch.
    assert_eq!(patch.len(), 15);
    let expected: Vec<u32> = order
        .iter()
        .rev()
        .copied()
        .filter(|cell| cell % 16 < 6)
        .collect();
    assert_eq!(patch, expected, "farthest first");
    // Step 1.5: removals on ticks 2, 3, 5, 6, … (⌈1.5 k⌉).
    let mut removals = Vec::new();
    for tick in 1..=30_u32 {
        let before = world.field.count();
        tick_world(&mut world, &rules);
        if world.field.count() < before {
            removals.push(tick);
        }
    }
    let expected_ticks: Vec<u32> = (1..=15).map(|k: u32| (3 * k).div_ceil(2)).collect();
    assert_eq!(removals, expected_ticks);
    assert_eq!(world.field.count(), 25);
    assert_eq!(world.patches.len(), 0);
    assert_eq!(world.pool.len(), 1, "the patch's buffer is pooled");
    Ok(())
}

#[test]
fn a_cell_supported_again_is_passed_and_keeps_its_creep() -> TestResult {
    let map = flat(16)?;
    let rules = default_rules()?;
    let mut world = CreepWorld::new(16, 16);
    world.activate(
        &map,
        &rules,
        (EntityId(1), SOURCE, (8, 8), F),
        CreepStage::Start,
    )?;
    let state = world.sources.remove(0);
    world.stop(state)?;
    assert_eq!(world.patches[0].cells.len(), 25);
    // A new source on the same spot supports its birth cells again.
    world.activate(
        &map,
        &rules,
        (EntityId(2), SOURCE, (8, 8), F),
        CreepStage::Birth,
    )?;
    for _ in 0..200 {
        tick_world(&mut world, &rules);
    }
    // The new source regrew everything; nothing it supports was removed for good.
    assert_eq!(world.field.count(), 25);
    assert_eq!(world.patches.len(), 0);
    assert_eq!(world.rebuilt_support(), world.field.support);
    Ok(())
}

#[test]
fn an_unknown_rule_is_an_error_that_changes_nothing() -> TestResult {
    let map = flat(16)?;
    let rules = default_rules()?;
    let mut world = CreepWorld::new(16, 16);
    let result = world.activate(
        &map,
        &rules,
        (EntityId(1), CreepSourceId(4), (8, 8), F),
        CreepStage::Birth,
    );
    assert_eq!(
        result,
        Err(CreepError::UnknownRule {
            rule: CreepSourceId(4)
        })
    );
    assert!(world.is_idle());
    assert_eq!(world.field.count(), 0);
    // A growing source whose rule vanished is reported each tick, not dropped silently.
    world.activate(
        &map,
        &rules,
        (EntityId(1), SOURCE, (8, 8), F),
        CreepStage::Birth,
    )?;
    let diagnostics = tick_world(&mut world, &CreepRules::NONE);
    assert_eq!(diagnostics.len(), 1);
    Ok(())
}

#[test]
fn a_patch_without_a_decay_rule_is_reported() -> TestResult {
    let map = flat(16)?;
    let rules = default_rules()?;
    let mut world = CreepWorld::new(16, 16);
    world.activate(
        &map,
        &rules,
        (EntityId(1), SOURCE, (8, 8), F),
        CreepStage::Start,
    )?;
    let state = world.sources.remove(0);
    world.stop(state)?;
    let diagnostics = tick_world(&mut world, &CreepRules::NONE);
    assert!(matches!(
        diagnostics.as_slice(),
        [SimulationDiagnostic::CreepInvariant {
            source: CreepError::NoDecayRule,
            ..
        }]
    ));
    assert_eq!(world.field.count(), 25);
    Ok(())
}

#[test]
fn buffers_are_reused_in_steady_state() -> TestResult {
    let map = flat(16)?;
    let rules = default_rules()?;
    let mut world = CreepWorld::new(16, 16);
    for round in 0..3_u32 {
        world.activate(
            &map,
            &rules,
            (EntityId(round), SOURCE, (8, 8), F),
            CreepStage::Start,
        )?;
        let state = world.sources.remove(0);
        world.stop(state)?;
        for _ in 0..60 {
            tick_world(&mut world, &rules);
        }
        assert!(world.is_idle());
        assert_eq!(world.pool.len(), 1, "round {round}: one buffer, reused");
    }
    Ok(())
}

/// A shipped world on a flat 48-cell map whose first structure archetype with an odd square
/// footprint names the first creep rule, with one such structure spawned at setup.
fn world_with_source() -> Result<(crate::SimWorld, EntityId), Box<dyn Error>> {
    let mut world = crate::test_support::world(flat(48)?, 3);
    let name = world
        .catalog
        .creep_rules()
        .sources()
        .first()
        .ok_or("no creep rule")?
        .name
        .clone();
    let structure = world
        .catalog
        .archetypes()
        .find(|archetype| {
            matches!(archetype.shape, sim_types::ShapeKind::BuildingDome { footprint_w, footprint_h, .. }
                if footprint_w == footprint_h && footprint_w % 2 == 1)
                && !archetype.capabilities.is_gas_extractor
        })
        .map(|archetype| archetype.unit_type_id)
        .ok_or("no odd square structure")?;
    world.catalog.get_mut(structure)?.capabilities.creep_source = Some(name);
    let id = world.spawn_structure(structure, sim_types::PlayerId(0), 20, 20)?;
    Ok((world, id))
}

#[test]
fn the_checksum_covers_cells_sources_and_patches_but_not_derived_state() -> TestResult {
    let (mut world, id) = world_with_source()?;
    assert!(world.diagnostics().is_empty(), "{:?}", world.diagnostics());
    assert!(world.creep.source_of(id).is_some());
    let base = world.compute_checksum();
    let changed = |world: &mut crate::SimWorld, edit: &dyn Fn(&mut CreepWorld)| {
        edit(&mut world.creep);
        world.compute_checksum()
    };
    // Derived state: the support counts and the growth order.
    let support = changed(&mut world, &|creep| creep.field.support[0] = 9);
    assert_eq!(support, base);
    let order = changed(&mut world, &|creep| creep.sources[0].order.reverse());
    assert_eq!(order, base);
    // Hashed state, each edit undone by the next base check.
    let mut world_cell = world_with_source()?.0;
    let flipped = changed(&mut world_cell, &|creep| creep.field.cells[0] ^= 1);
    assert_ne!(flipped, base);
    let source_edits: [fn(&mut CreepWorld); 7] = [
        |creep| creep.sources[0].cursor -= 1,
        |creep| creep.sources[0].period_acc = SimScalar::HALF,
        |creep| creep.sources[0].phase = CreepPhase::Growing,
        |creep| creep.sources[0].anchor.0 += 1,
        |creep| creep.sources[0].rule = CreepSourceId(1),
        |creep| creep.sources[0].entity = EntityId(999),
        |creep| {
            creep.patches.push(RecessionPatch {
                cells: vec![1],
                cursor: 0,
                acc: SimScalar::ZERO,
                faction: F,
            });
        },
    ];
    for edit in source_edits {
        let mut fresh = world_with_source()?.0;
        assert_eq!(fresh.compute_checksum(), base, "worlds are reproducible");
        assert_ne!(changed(&mut fresh, &edit), base);
    }
    let mut patched = world_with_source()?.0;
    patched.creep.patches.push(RecessionPatch {
        cells: vec![1, 2],
        cursor: 0,
        acc: SimScalar::ZERO,
        faction: F,
    });
    let with_patch = patched.compute_checksum();
    let patch_edits: [fn(&mut CreepWorld); 3] = [
        |creep| creep.patches[0].cursor = 1,
        |creep| creep.patches[0].acc = SimScalar::ONE,
        |creep| creep.patches[0].cells[1] = 3,
    ];
    for edit in patch_edits {
        let mut fresh = world_with_source()?.0;
        fresh.creep.patches.push(RecessionPatch {
            cells: vec![1, 2],
            cursor: 0,
            acc: SimScalar::ZERO,
            faction: F,
        });
        assert_ne!(changed(&mut fresh, &edit), with_patch);
    }
    Ok(())
}

/// WP6: a unit's creep generation switch is hashed state, and so is a source waiting out its
/// delay (its phase tag and accumulator).
#[test]
fn the_checksum_covers_the_generation_switch_and_a_waiting_source() -> TestResult {
    let mut world = crate::test_support::world(flat(48)?, 3);
    let generator = world
        .catalog
        .archetypes()
        .find(|archetype| archetype.capabilities.creep_generation.is_some())
        .map(|archetype| archetype.unit_type_id)
        .ok_or("no row has a creep generation switch")?;
    let unit = world.spawn_unit(generator, sim_types::PlayerId(0), SimVec2::from_i32(30, 30))?;
    let base = world.compute_checksum();
    world
        .entities
        .get_mut(&unit)
        .ok_or("the unit")?
        .generating_creep = true;
    let switched = world.compute_checksum();
    assert_ne!(switched, base, "the switch is hashed");
    world.creep.wait((unit, CreepSourceId(0), (30, 30), F));
    let waiting = world.compute_checksum();
    assert_ne!(waiting, switched, "a waiting source is hashed");
    world.creep.sources[0].period_acc = SimScalar::ONE;
    assert_ne!(
        world.compute_checksum(),
        waiting,
        "its accumulator is hashed"
    );
    Ok(())
}
