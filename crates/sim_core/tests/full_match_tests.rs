//! A whole match, played from shipped data to its end through player commands alone.
//!
//! # Responsibility
//! Proves the game loop closes. From the real skirmish scenario one side gathers, raises a
//! building, trains an army and destroys the other, and the match ends with a defeated player
//! and a winner. A second game plays the tech path: gas, an extractor, a prerequisite module
//! and research, ending in a stimmed unit that could not stim before. A third game puts a player of
//! the derived faction (plan `2026-12-09-nocturne-coven-faction` T-M3) at the first slot, from a
//! start loadout this test builds from that faction's rows: it mines, morphs a drone into its
//! pool, breeds zerglings from larva and destroys the other side.
//!
//! # How it fits
//! This is plan step 1.9, the exit test of Phase 5 on the simulation side. The skirmish's driver
//! is `support/full_match.rs`, shared with `asset_baker`'s `published_actions_match_tests.rs`,
//! which holds the publishable-actions rule to every state this match shows. The opponent has no
//! AI, because there is no bot: its workers stand idle and defend themselves when attacked.
//!
//! # Invariants
//! - Scenario, map, loadouts and catalogs are the shipped files, embedded at compile time.
//! - After setup the world changes only through `TickBundle` commands. The script reads the
//!   world to decide what to do next, as a player reads the screen, and writes nothing.
//! - Every command the script issues must be accepted, and no tick may raise a diagnostic.

#[path = "support/full_match.rs"]
mod full_match;

use full_match::*;
use sim_core::economy::{GameCommandError, GameCommandOutcome};
use sim_core::scenario::{build_world_with_catalogs, ScenarioManifest, StartLoadoutCatalog};
use sim_core::{SimWorld, UnitCatalog};
use sim_map::MapFile;
use sim_types::{
    EntityId, MatchResult, PlayerCommand, PlayerSlot, RenderSnapshot, ResourceKind, ResourceNodeId,
    SimScalar, SimVec2, Tick, TickBundle, UnitOrder, UnitTypeId,
};
use std::error::Error;

#[test]
fn one_side_gathers_builds_trains_and_destroys_the_other() -> Result<(), Box<dyn Error>> {
    let manifest = ScenarioManifest::from_ron_str(SCENARIO)?;
    let pairs = play_pairs(&[manifest.seed, 0xC0FF_EE00])?;
    for (first, second) in &pairs {
        assert_eq!(
            first.checksums, second.checksums,
            "same seed and commands must give the same match"
        );
        let world = &first.world;
        let MatchResult::Victory { winner, tick } = world.match_state.result else {
            return Err(format!("no victory: {:?}", world.match_state.result).into());
        };
        assert_eq!(winner, HOME);
        assert_eq!(tick.0, world.current_tick);
        assert!(world.match_state.is_defeated(AWAY));
        assert!(!world.match_state.is_defeated(HOME));

        assert_eq!(first.last.match_result, world.match_state.result);
        assert!(first.last.players[1].defeated);
        assert!(!first.last.players[0].defeated);
        assert!(!world
            .entities
            .values()
            .any(|e| e.owner == AWAY && world.map.structures().contains_key(&e.id)));
        world.validate_supply_ledger()?;
    }
    assert_ne!(
        pairs[0].0.world.last_checksum(),
        pairs[1].0.world.last_checksum(),
        "the seed is part of the state"
    );
    let (mut ended, _) = pairs.into_iter().next().ok_or("two seeds were played")?;
    refuses_commands_after_the_end(&mut ended)
}

fn refuses_commands_after_the_end(played: &mut Played) -> Result<(), Box<dyn Error>> {
    let world = &mut played.world;
    let worker = world
        .entities
        .values()
        .find(|e| e.owner == HOME && !e.is_immobile)
        .map(|e| e.id)
        .ok_or("home unit")?;
    let tick = world.current_tick;
    let result = world.match_state.result;
    world.step(&TickBundle {
        tick: Tick(tick),
        commands: vec![command(vec![worker], UnitOrder::HoldPosition)],
        state_checksum: None,
    });
    assert!(matches!(
        world.game_command_outcomes(),
        [GameCommandOutcome {
            result: Err(GameCommandError::MatchOver),
            ..
        }]
    ));
    assert_ne!(
        world.entities[&worker].order_queue.front(),
        Some(&UnitOrder::HoldPosition)
    );
    assert_eq!(world.current_tick, tick + 1, "time still passes");
    assert_eq!(world.match_state.result, result);
    Ok(())
}

#[test]
fn stim_is_locked_until_researched_through_the_whole_tech_path() -> Result<(), Box<dyn Error>> {
    let seed = ScenarioManifest::from_ron_str(SCENARIO)?.seed;
    let mut world = skirmish(seed)?;
    let mut script = Script::new(&world, true)?;
    let mut last = RenderSnapshot::default();
    let soldier = script.soldier;
    let stimmed = |world: &SimWorld| {
        world
            .entities
            .values()
            .any(|e| e.unit_type_id == soldier && !e.active_buffs.is_empty())
    };

    // Before research finishes, the same order on the same unit does nothing.
    let mut refused = false;
    while !stimmed(&world) {
        advance(&mut world, &mut script, &mut last)?;
        let trained = script.soldiers(&world);
        if !refused && !trained.is_empty() {
            refused = true;
            world.step(&TickBundle {
                tick: Tick(world.current_tick),
                commands: vec![command(trained, UnitOrder::UseStim)],
                state_checksum: None,
            });
            assert!(!stimmed(&world), "stim must be locked before research");
        }
    }
    assert!(refused, "the unit existed before the research ended");
    assert!(world.player_upgrades[PlayerSlot::ALL[0]]
        .completed_upgrade_slugs
        .contains("overclock_stim"));
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// A Coven player (plan `2026-12-09-nocturne-coven-faction` T-M3)
// ---------------------------------------------------------------------------------------------

/// The slug of the start loadout this test adds for the derived faction.
const DERIVED_START: &str = "test_derived_faction_start";
/// Zerglings the Coven player breeds before it marches.
const PACK_SIZE: usize = 8;

/// The derived faction's rows the Coven script uses, found by analogue in the one faction
/// `faction_derivations.ron` derives (`FactionCatalog::is_derived`), never by slug.
struct CovenRows {
    hall: UnitTypeId,
    drone: UnitTypeId,
    overlord: UnitTypeId,
    larva: UnitTypeId,
    pool: UnitTypeId,
    zergling: UnitTypeId,
}

impl CovenRows {
    fn of(catalog: &UnitCatalog) -> Result<Self, Box<dyn Error>> {
        let factions = catalog.factions();
        let mut derived = factions.factions().filter(|f| f.derived_from.is_some());
        let faction = derived.next().ok_or("a derived faction")?.faction_id;
        assert!(derived.next().is_none(), "one derived faction");
        let row = |name: &str| -> Result<UnitTypeId, String> {
            catalog
                .archetypes()
                .find(|arch| {
                    arch.faction == faction
                        && arch
                            .sc2_analogue()
                            .and_then(|analogue| analogue.split(" (").next())
                            == Some(name)
                })
                .map(|arch| arch.unit_type_id)
                .ok_or_else(|| format!("no derived row with the analogue {name}"))
        };
        Ok(Self {
            hall: row("Hatchery")?,
            drone: row("Drone")?,
            overlord: row("Overlord")?,
            larva: row("Larva")?,
            pool: row("Spawning Pool")?,
            zergling: row("Zergling")?,
        })
    }
}

/// The skirmish with the Coven at slot 0, from a start loadout built from its rows (a hall, six
/// drones and an overlord, as the Automaton's standard start has a hall and six workers), and
/// the scenario's second player as shipped.
fn coven_skirmish(seed: u64) -> Result<SimWorld, Box<dyn Error>> {
    let manifest = ScenarioManifest::from_ron_str(SCENARIO)?;
    let document = MapFile::from_ron_str(MAP)?.decode()?;
    let catalogs = sim_fixtures::shipped_catalogs();
    let rows = CovenRows::of(&catalogs.units)?;
    let slug = |id: UnitTypeId| catalogs.units.get(id).map(|arch| arch.slug.clone());
    let start = format!(
        "(slug: {DERIVED_START:?}, display_name: \"test\", editor_default: false, \
         town_hall: {:?}, units: [(slug: {:?}, count: 6), (slug: {:?}, count: 1)], \
         starting_resources: Some((minerals: 50, gas: 0))),\n    ],\n)",
        slug(rows.hall)?,
        slug(rows.drone)?,
        slug(rows.overlord)?,
    );
    let end = LOADOUTS.rfind("],").ok_or("the loadout list closes")?;
    let loadouts = StartLoadoutCatalog::from_ron_str(&format!("{}{start}", &LOADOUTS[..end]))?;
    let away = manifest.players.get(1).ok_or("a second player")?;
    let players = [
        sim_core::scenario::PlayerSetup {
            player_slot: 0,
            loadout_slug: DERIVED_START.to_owned(),
        },
        sim_core::scenario::PlayerSetup {
            player_slot: away.player_slot,
            loadout_slug: away.loadout_slug.clone(),
        },
    ];
    Ok(build_world_with_catalogs(
        &document,
        &loadouts,
        &players,
        seed,
        catalogs.units,
        catalogs.upgrades,
    )?)
}

/// What the Coven player has decided, in the order it plays.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CovenStage {
    OpenMining,
    RaisePool,
    Breed,
    March,
    Assault,
}

/// The Coven player's script: mine, morph a drone into the pool on its own creep, breed a pack
/// of zerglings from larva, and destroy the other side.
struct CovenScript {
    stage: CovenStage,
    rows: CovenRows,
    drones: Vec<EntityId>,
}

impl CovenScript {
    fn new(world: &SimWorld) -> Result<Self, Box<dyn Error>> {
        let rows = CovenRows::of(&world.catalog)?;
        let drones = Self::own(world, rows.drone);
        Ok(Self {
            stage: CovenStage::OpenMining,
            rows,
            drones,
        })
    }

    fn own(world: &SimWorld, kind: UnitTypeId) -> Vec<EntityId> {
        world
            .entities
            .values()
            .filter(|e| e.owner == HOME && e.unit_type_id == kind)
            .map(|e| e.id)
            .collect()
    }

    /// A site for the pool on the hall's creep, its centre as far from the home minerals as the
    /// creep allows within eight cells of the hall, so the drones' paths stay open.
    fn pool_site(&self, world: &SimWorld) -> Option<(u32, u32)> {
        let hall = Script::own_building(world, self.rows.hall)?;
        let centre = world.entities[&hall].position;
        let minerals = Script::home_nodes(world, ResourceKind::Mineral);
        let mineral = |index: &ResourceNodeId| world.map.resources()[index.0 as usize].cell;
        let (x, y) = world.map.world_to_cell(centre).ok()?;
        let near = |cx: u32, cy: u32| {
            minerals
                .iter()
                .map(mineral)
                .map(|(mx, my)| mx.abs_diff(cx) + my.abs_diff(cy))
                .min()
                .unwrap_or(u32::MAX)
        };
        (y.saturating_sub(8)..=y + 8)
            .flat_map(|cy| (x.saturating_sub(8)..=x + 8).map(move |cx| (cx, cy)))
            .filter(|&(cx, cy)| world.preview_site(HOME, self.rows.pool, cx, cy).is_ok())
            .max_by_key(|&(cx, cy)| (near(cx + 1, cy + 1), cy, cx))
    }

    fn zerglings(&self, world: &SimWorld) -> Vec<EntityId> {
        Self::own(world, self.rows.zergling)
    }

    fn breed(&mut self, world: &SimWorld) -> Vec<PlayerCommand> {
        let zerglings = self.zerglings(world).len();
        if zerglings >= PACK_SIZE {
            self.stage = CovenStage::March;
            return Vec::new();
        }
        let (Some(hall), Some(_)) = (
            Script::finished(world, self.rows.hall),
            Script::finished(world, self.rows.pool),
        ) else {
            return Vec::new();
        };
        // Eggs count as their pair: a larva morphing is an egg, no longer a larva.
        let eggs = world
            .entities
            .values()
            .filter(|e| {
                e.owner == HOME && e.morph().is_some_and(|m| m.target == self.rows.zergling)
            })
            .count();
        let bank = &world.player_resources[PlayerSlot::ALL[0]];
        let supply = world.catalog.get(self.rows.zergling).map(|a| a.supply_cost);
        // A larva yields a pair: twice the row's supply.
        let room = supply.is_ok_and(|cost| {
            cost.checked_mul(2)
                .and_then(|pair| bank.supply_used.checked_add(pair))
                .is_some_and(|after| after <= bank.supply_max)
        });
        let larva = !Self::own(world, self.rows.larva).is_empty();
        if zerglings + 2 * eggs < PACK_SIZE
            && larva
            && room
            && Script::afford(world, self.rows.zergling)
        {
            return vec![command(
                vec![hall],
                UnitOrder::Produce {
                    unit_type: self.rows.zergling,
                },
            )];
        }
        Vec::new()
    }
}

impl Plays for CovenScript {
    fn commands(&mut self, world: &SimWorld) -> Vec<PlayerCommand> {
        match self.stage {
            CovenStage::OpenMining => {
                self.stage = CovenStage::RaisePool;
                let nodes = Script::home_nodes(world, ResourceKind::Mineral);
                self.drones
                    .iter()
                    .zip(&nodes)
                    .map(|(drone, node)| {
                        command(vec![*drone], UnitOrder::Harvest { target: *node })
                    })
                    .collect()
            }
            CovenStage::RaisePool => {
                if !Script::afford(world, self.rows.pool) {
                    return Vec::new();
                }
                let Some(site) = self.pool_site(world) else {
                    return Vec::new();
                };
                self.stage = CovenStage::Breed;
                vec![command(
                    vec![self.drones[0]],
                    build_order(self.rows.pool, site),
                )]
            }
            CovenStage::Breed => self.breed(world),
            CovenStage::March => {
                self.stage = CovenStage::Assault;
                let Some((_, hall)) = Script::enemy_hall(world) else {
                    return Vec::new();
                };
                let target = SimVec2::new(hall.x - SimScalar::from_num(6), hall.y);
                vec![command(
                    self.zerglings(world),
                    UnitOrder::AttackMove { target },
                )]
            }
            CovenStage::Assault => {
                let Some((hall_id, hall)) = Script::enemy_hall(world) else {
                    return Vec::new();
                };
                let pack = self.zerglings(world);
                let near = pack
                    .iter()
                    .any(|id| world.entities[id].position.distance(hall) < SimScalar::from_num(9));
                let on_target = pack.iter().all(|id| {
                    matches!(
                        world.entities[id].order_queue.front(),
                        Some(UnitOrder::AttackTarget { target, .. }) if *target == hall_id
                    )
                });
                let defended = world
                    .entities
                    .values()
                    .any(|e| e.owner == AWAY && !e.is_immobile);
                if near && !on_target && !defended {
                    vec![command(pack, UnitOrder::attack(hall_id))]
                } else {
                    Vec::new()
                }
            }
        }
    }

    fn stage(&self) -> String {
        format!("{:?}", self.stage)
    }
}

/// T-M3: a whole match with a Coven player, start to `MatchResult`, through player commands
/// alone: it mines, morphs a drone into its pool on its own creep, breeds zerglings from larva and
/// destroys the Automaton side.
#[test]
fn a_coven_player_plays_a_whole_match() -> Result<(), Box<dyn Error>> {
    let manifest = ScenarioManifest::from_ron_str(SCENARIO)?;
    let mut world = coven_skirmish(manifest.seed)?;
    let mut script = CovenScript::new(&world)?;
    assert_eq!(script.drones.len(), 6, "the Coven start's drones");
    let mut last = RenderSnapshot::default();
    while !world.match_state.result.is_over() {
        advance(&mut world, &mut script, &mut last)?;
    }
    let MatchResult::Victory { winner, .. } = world.match_state.result else {
        return Err(format!("no victory: {:?}", world.match_state.result).into());
    };
    assert_eq!(winner, HOME, "the Coven wins");
    assert!(world.match_state.is_defeated(AWAY));
    assert!(
        Script::finished(&world, script.rows.pool).is_some(),
        "the pool stands"
    );
    world.validate_supply_ledger()?;
    Ok(())
}
