//! CR-7 of plan `2026-12-02-creep` (WP6): a unit's creep generation switch (5.0.14's Overlord
//! `GenerateCreep`), through the public tick API.
//!
//! # Responsibility
//! Proves the switch end to end on the shipped data:
//! - Admission: turning it on without a completed required structure (the Lair or Hive
//!   analogue) is refused with the typed `MissingStructure`, naming the first of them; with one
//!   it is accepted; turning it off needs nothing; a selection with no switch is refused.
//! - Timing: a still unit with its switch on waits its rule's delay (1.5 Normal s = 26.786
//!   ticks) with no creep, then takes its 2×2 birth mask, then claims one cell each period
//!   (11.25 ticks), the n-th at exactly `⌈delay + n · period⌉` ticks after the command, until
//!   its 69-cell grown mask is full.
//! - Stopping: moving the unit, or turning the switch off, stops the source; its cells recede
//!   one per decay step (18.75 ticks), and a unit that comes to rest again with its switch on
//!   starts over at its new cell after a fresh delay.
//! - Ground: over a cell that is not ground-pathable no creep is made.
//! - The view: the owner's view lists the unit with its switch and the lock.
//!
//! # How it fits
//! Rows are chosen by their data (the one archetype with a generation switch, its required
//! structures by slug from that switch), never named (charter §3.3). The required structures
//! are town halls that spread creep of their own, so each world places them far from the unit
//! and measures the unit's own source and cells.
//!
//! # Invariants
//! - Behaviour is reached through `step` and `PlayerCommand`; setup may spawn or edit the map,
//!   never while a test measures.
//! - Every step must leave no diagnostic.

use sim_core::creep::{CreepGenerationRejection, CreepPhase};
use sim_core::economy::{GameCommandError, GameCommandReceipt};
use sim_core::SimWorld;
use sim_map::{CellFlags, CliffLevel, GameMap, MapCell};
use sim_types::{
    EntityId, OptionLock, PlayerCommand, PlayerId, PlayerView, SimScalar, SimVec2, Tick,
    TickBundle, UnitOrder, UnitTypeId,
};
use std::error::Error;

type TestResult = Result<(), Box<dyn Error>>;
type Outcome = Result<GameCommandReceipt, GameCommandError>;

const ME: PlayerId = PlayerId(0);
const SIDE: u32 = 96;
/// Where the required structure stands: its creep reaches at most 14 cells from here.
const HALL_SITE: (u32, u32) = (6, 6);
/// The unit's spot, the centre of cell (60, 60): far from the hall's creep.
const SPOT: (i32, i32) = (60, 60);

struct Field {
    world: SimWorld,
    generator: UnitTypeId,
}

impl Field {
    /// A flat `SIDE`-cell world on the shipped catalogs; `void` cells lose ground pathing.
    fn new(void: &[(u32, u32)]) -> Result<Self, Box<dyn Error>> {
        let mut cells = vec![MapCell::default_ground(CliffLevel(0)); (SIDE * SIDE) as usize];
        for &(x, y) in void {
            if let Some(cell) = cells.get_mut((y * SIDE + x) as usize) {
                cell.flags
                    .remove(CellFlags::GROUND_PATHABLE | CellFlags::BUILDABLE);
            }
        }
        let map = GameMap::from_cells(SIDE, SIDE, cells, Vec::new(), Vec::new())?;
        let world = sim_fixtures::try_world(map, 31)?;
        let generator = world
            .catalog
            .archetypes()
            .find(|arch| arch.capabilities.creep_generation.is_some())
            .ok_or("no row has a creep generation switch")?
            .unit_type_id;
        Ok(Self { world, generator })
    }

    /// The structures the switch requires, in their authored order.
    fn required(&self) -> Result<Vec<UnitTypeId>, Box<dyn Error>> {
        let spec = self
            .world
            .catalog
            .get(self.generator)?
            .capabilities
            .creep_generation
            .clone()
            .ok_or("no switch")?;
        spec.requires_any_structure
            .iter()
            .map(|slug| {
                self.world
                    .catalog
                    .get_by_slug(slug)
                    .map(|arch| arch.unit_type_id)
                    .ok_or_else(|| format!("unknown {slug}").into())
            })
            .collect()
    }

    /// Spawns the `index`-th required structure, complete, at [`HALL_SITE`].
    fn raise_required(&mut self, index: usize) -> Result<EntityId, Box<dyn Error>> {
        let kind = *self.required()?.get(index).ok_or("no such requirement")?;
        Ok(self
            .world
            .spawn_structure(kind, ME, HALL_SITE.0, HALL_SITE.1)?)
    }

    /// Spawns a generator at the centre of cell `(x, y)`.
    fn generator_at(&mut self, (x, y): (i32, i32)) -> Result<EntityId, Box<dyn Error>> {
        let centre = SimVec2::from_i32(x, y) + SimVec2::new(SimScalar::HALF, SimScalar::HALF);
        Ok(self.world.spawn_unit(self.generator, ME, centre)?)
    }

    /// Steps once with `commands` and returns their outcomes.
    fn step(&mut self, commands: Vec<PlayerCommand>) -> Vec<Outcome> {
        let bundle = TickBundle {
            tick: Tick(self.world.current_tick),
            commands,
            state_checksum: None,
        };
        self.world.step(&bundle);
        assert_eq!(self.world.diagnostics(), []);
        self.world
            .game_command_outcomes()
            .iter()
            .map(|outcome| outcome.result.clone())
            .collect()
    }

    fn steps(&mut self, n: u32) {
        for _ in 0..n {
            self.step(Vec::new());
        }
    }

    /// Issues `order` to `entities` in one step and returns its outcome.
    fn order(&mut self, entities: Vec<EntityId>, order: UnitOrder) -> Outcome {
        let mut outcomes = self.step(vec![PlayerCommand {
            player_id: ME,
            entities,
            order,
            queue: false,
        }]);
        assert_eq!(outcomes.len(), 1, "one outcome per command");
        outcomes.remove(0)
    }

    fn switch(&mut self, unit: EntityId, on: bool) -> Outcome {
        self.order(vec![unit], UnitOrder::SetCreepGeneration { on })
    }

    /// The number of cells `unit`'s source supports now; `None` without a source.
    fn claimed(&self, unit: EntityId) -> Option<u32> {
        self.world
            .creep()
            .source_of(unit)
            .map(sim_core::creep::CreepSourceState::cursor)
    }

    /// The cells with creep within `reach` cells of cell `centre`.
    fn creep_near(&self, centre: (i32, i32), reach: i32) -> u32 {
        let field = self.world.creep().field();
        let mut count = 0;
        for y in centre.1 - reach..=centre.1 + reach {
            for x in centre.0 - reach..=centre.0 + reach {
                if let (Ok(x), Ok(y)) = (u32::try_from(x), u32::try_from(y)) {
                    count += u32::from(field.has_creep(x, y));
                }
            }
        }
        count
    }

    fn view(&self) -> PlayerView {
        let mut view = PlayerView::default();
        self.world.write_player_view(ME, &mut view);
        view
    }
}

#[allow(
    clippy::unnecessary_wraps,
    reason = "compared with a command's outcome, which is a `Result`"
)]
fn accepted(recipients: usize) -> Outcome {
    Ok(GameCommandReceipt::Accepted { recipients })
}

fn refused(reason: CreepGenerationRejection) -> Outcome {
    Err(GameCommandError::CreepGeneration(reason))
}

/// `⌈value⌉` of an exact fixed-point value, ticks.
fn ceil_ticks(value: SimScalar) -> u32 {
    let raw = value.raw();
    let whole = raw >> 32;
    let ceil = if raw.trailing_zeros() >= 32 {
        whole
    } else {
        whole + 1
    };
    u32::try_from(ceil).unwrap_or(u32::MAX)
}

/// The generator's rule: its delay and period, ticks, and the cell counts of its birth and
/// grown masks.
fn rule_of(field: &Field) -> Result<(SimScalar, SimScalar, u32, u32), Box<dyn Error>> {
    let catalog = &field.world.catalog;
    let name = catalog
        .get(field.generator)?
        .capabilities
        .creep_generation
        .clone()
        .ok_or("no switch")?
        .source;
    let rules = catalog.creep_rules();
    let rule = rules
        .source_id(&name)
        .and_then(|id| rules.source(id))
        .ok_or("the switch's rule")?;
    Ok((
        rule.delay_ticks,
        rule.period_ticks,
        u32::try_from(rule.birth.cells().len())?,
        u32::try_from(rule.grown.len())?,
    ))
}

/// CR-7: without a completed required structure the switch is refused with the first of them
/// and nothing happens; turning it off is always accepted; a selection without a switch is
/// refused; the view shows the lock until a required structure exists.
#[test]
fn the_switch_needs_a_required_structure_to_turn_on() -> TestResult {
    let mut field = Field::new(&[])?;
    let required = field.required()?;
    assert_eq!(required.len(), 2, "a Lair or a Hive analogue");
    let unit = field.generator_at(SPOT)?;
    let view = field.view();
    let [entry] = view.creep_generation.as_slice() else {
        return Err("the view lists the generator".into());
    };
    assert_eq!(entry.entity, unit);
    assert!(!entry.on);
    assert_eq!(entry.lock, Some(OptionLock::MissingStructure(required[0])));

    assert_eq!(
        field.switch(unit, true),
        refused(CreepGenerationRejection::MissingStructure(required[0]))
    );
    assert!(!field.world.entities[&unit].generating_creep());
    assert_eq!(field.switch(unit, false), accepted(1));
    field.steps(100);
    assert_eq!(field.claimed(unit), None);
    assert_eq!(field.creep_near(SPOT, 8), 0);

    // A selection with no switch: the required structure itself, once raised.
    let hall = field.raise_required(1)?;
    assert_eq!(
        field.switch(hall, true),
        refused(CreepGenerationRejection::NoSwitch)
    );
    // Either required structure will do; the second is raised.
    assert_eq!(field.switch(unit, true), accepted(1));
    assert_eq!(
        field.order(vec![hall, unit], UnitOrder::SetCreepGeneration { on: true }),
        accepted(1),
        "only the unit with a switch takes it"
    );
    let view = field.view();
    let [entry] = view.creep_generation.as_slice() else {
        return Err("the view lists the generator".into());
    };
    assert!(entry.on);
    assert_eq!(entry.lock, None);
    Ok(())
}

/// CR-7: a still unit with its switch on waits the rule's delay with no creep, takes its birth
/// mask on tick `⌈delay⌉`, then claims its n-th cell on tick `⌈delay + n · period⌉` after the
/// command (the waiting carried into the first period), until its grown mask is full.
#[test]
fn a_still_generator_waits_its_delay_then_grows_each_period() -> TestResult {
    let mut field = Field::new(&[])?;
    let (delay, period, birth, grown) = rule_of(&field)?;
    assert_eq!(
        (birth, grown),
        (4, 69),
        "5.0.14's 2×2 start and 69-cell grown footprints"
    );
    field.raise_required(0)?;
    let unit = field.generator_at(SPOT)?;
    field.steps(3);
    assert_eq!(field.switch(unit, true), accepted(1));
    let on = field.world.current_tick;
    assert!(field.world.entities[&unit].generating_creep());
    let phase = |field: &Field| {
        field
            .world
            .creep()
            .source_of(unit)
            .map(sim_core::creep::CreepSourceState::phase)
    };
    assert_eq!(phase(&field), Some(CreepPhase::Delay));

    let mut expected = Vec::new();
    expected.push((ceil_ticks(delay), birth));
    for n in 1..=grown - birth {
        let at = ceil_ticks(delay + period * SimScalar::from_num(n));
        expected.push((at, birth + n));
    }
    let full_at = expected.last().map_or(0, |&(at, _)| at);
    let mut seen = Vec::new();
    let mut last = 0;
    while field.world.current_tick - on < full_at + 30 {
        field.step(Vec::new());
        let claimed = field.claimed(unit).ok_or("the source lives")?;
        let elapsed = field.world.current_tick - on;
        if claimed != last {
            seen.push((elapsed, claimed));
            last = claimed;
        }
        if elapsed < ceil_ticks(delay) {
            assert_eq!(phase(&field), Some(CreepPhase::Delay), "tick {elapsed}");
            assert_eq!(field.creep_near(SPOT, 8), 0, "no creep while waiting");
        }
        assert_eq!(field.creep_near(SPOT, 8), claimed, "tick {elapsed}");
    }
    assert_eq!(seen, expected);
    assert_eq!(phase(&field), Some(CreepPhase::Grown));
    Ok(())
}

/// CR-7: moving stops the source and its cells recede, one per decay step, all gone after
/// `⌈cells · step⌉` ticks; the switch stays on, and once the unit rests in another cell it
/// waits a fresh delay there and makes creep again.
#[test]
fn moving_stops_the_source_and_its_creep_recedes() -> TestResult {
    let mut field = Field::new(&[])?;
    let (delay, period, _, grown) = rule_of(&field)?;
    field.raise_required(0)?;
    let unit = field.generator_at(SPOT)?;
    field.switch(unit, true)?;
    let to_full = ceil_ticks(delay + period * SimScalar::from_num(grown)) + 1;
    field.steps(to_full);
    assert_eq!(field.creep_near(SPOT, 8), grown);

    let away = (SPOT.0 + 20, SPOT.1);
    let target = SimVec2::from_i32(away.0, away.1) + SimVec2::new(SimScalar::HALF, SimScalar::HALF);
    // A move is no game command, so it leaves no outcome.
    let outcomes = field.step(vec![PlayerCommand {
        player_id: ME,
        entities: vec![unit],
        order: UnitOrder::Move { target },
        queue: false,
    }]);
    assert_eq!(outcomes, []);
    let mut stopped = None;
    for _ in 0..10 {
        field.step(Vec::new());
        if field.claimed(unit).is_none() {
            stopped = Some(field.world.current_tick);
            break;
        }
    }
    let stopped = stopped.ok_or("the source stops once the unit moves")?;
    assert_eq!(field.world.creep().patches().len(), 1);
    assert!(
        field.world.entities[&unit].generating_creep(),
        "the switch stays on"
    );

    let decay = field
        .world
        .catalog
        .creep_rules()
        .decay()
        .ok_or("a decay rule")?;
    let gone_after = ceil_ticks(decay.step_ticks * SimScalar::from_num(grown));
    let mut previous = grown;
    // The tick the unit's new source appeared, and whether its birth mask was checked.
    let mut restarted: Option<u32> = None;
    let mut reborn = false;
    while field.world.current_tick - stopped < gone_after.max(1_500) {
        field.step(Vec::new());
        let elapsed = field.world.current_tick - stopped;
        let now = field.creep_near(SPOT, 8);
        assert!(now == previous || now + 1 == previous, "one cell per step");
        previous = now;
        if elapsed < gone_after {
            assert!(now > 0, "not gone before {gone_after} ticks");
        } else {
            assert_eq!(now, 0, "gone after {gone_after} ticks");
        }
        match (restarted, field.world.creep().source_of(unit)) {
            (None, Some(state)) => {
                let position = field.world.entities[&unit].position;
                let cell = (
                    position.x.saturating_to_u32(),
                    position.y.saturating_to_u32(),
                );
                assert_eq!(
                    state.anchor(),
                    cell,
                    "the new source is the unit's new cell"
                );
                assert!(
                    cell.0 >= u32::try_from(away.0 - 1)?,
                    "it rests near its target"
                );
                assert_eq!(state.cursor(), 0, "waiting again");
                restarted = Some(field.world.current_tick);
            }
            (Some(at), Some(state)) if !reborn => {
                if field.world.current_tick - at < ceil_ticks(delay) {
                    assert_eq!(state.cursor(), 0, "waiting a fresh delay");
                } else {
                    assert_eq!(field.world.current_tick - at, ceil_ticks(delay));
                    assert_eq!(state.cursor(), 4, "the birth mask at the new cell");
                    reborn = true;
                }
            }
            (Some(_), None) => return Err("the unit's new source stopped at rest".into()),
            _ => {}
        }
    }
    assert_eq!(field.world.creep().patches(), []);
    assert!(reborn, "the unit made creep again at rest");
    Ok(())
}

/// CR-7: turning the switch off stops the source on the same tick; its creep recedes.
#[test]
fn turning_the_switch_off_stops_the_source() -> TestResult {
    let mut field = Field::new(&[])?;
    let (delay, period, _, _) = rule_of(&field)?;
    field.raise_required(0)?;
    let unit = field.generator_at(SPOT)?;
    field.switch(unit, true)?;
    field.steps(ceil_ticks(delay + period * SimScalar::from_num(10)));
    let made = field.creep_near(SPOT, 8);
    assert_eq!(made, 14, "the birth mask and ten claims");
    assert_eq!(field.switch(unit, false), accepted(1));
    assert_eq!(field.claimed(unit), None);
    assert!(!field.world.entities[&unit].generating_creep());
    assert_eq!(field.world.creep().patches().len(), 1);
    field.steps(10_000);
    assert_eq!(field.creep_near(SPOT, 8), 0);
    // Turning it off again while off is accepted and changes nothing.
    assert_eq!(field.switch(unit, false), accepted(1));
    Ok(())
}

/// CR-7: over a cell that is not ground-pathable (5.0.14's `Pathable` validator) the unit makes
/// no creep while its switch is on.
#[test]
fn no_creep_over_ground_that_is_not_pathable() -> TestResult {
    let void = (u32::try_from(SPOT.0)?, u32::try_from(SPOT.1)?);
    let mut field = Field::new(&[void])?;
    field.raise_required(0)?;
    let unit = field.generator_at(SPOT)?;
    assert_eq!(field.switch(unit, true), accepted(1));
    field.steps(400);
    assert_eq!(field.claimed(unit), None);
    assert_eq!(field.creep_near(SPOT, 8), 0);
    Ok(())
}
