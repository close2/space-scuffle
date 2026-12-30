//! A peer that sends well-formed nonsense cannot break the simulation of the other.
//!
//! # Responsibility
//! The session bounds the size and number of a peer's commands and leaves their meaning to the
//! simulation. This test holds the simulation to that: commands with any identity, index and
//! position, for either player's units, are refused or carried out without a panic or a
//! diagnostic, either of which would end the honest player's match.

use lockstep::{decode_command, encode_command};
use rand::{Rng, SeedableRng};
use rand_chacha::ChaCha8Rng;
use sim_core::scenario::load_scenario_world;
use sim_core::{SimWorld, MAX_QUEUED_ORDERS};
use sim_types::{
    AutocastKey, EntityId, FollowKind, ModeDirection, PlayerCommand, PlayerId, RallyTarget,
    RenderSnapshot, ResourceNodeId, SimScalar, SimVec2, Tick, TickBundle, UnitOrder, UnitTypeId,
};
use std::error::Error;
use std::path::PathBuf;

type AnyError = Box<dyn Error + Send + Sync>;

/// Ticks each scenario is attacked for.
const TICKS: u32 = 600;

/// Commands a tick, about what the session lets a peer send in the long run.
const COMMANDS: usize = 4;

/// Kinds of order [`Nonsense::order`] makes.
const KINDS: u32 = 34;

struct Nonsense {
    rng: ChaCha8Rng,
    units: Vec<EntityId>,
    kinds: Vec<UnitTypeId>,
}

impl Nonsense {
    fn below(&mut self, limit: u32) -> u32 {
        self.rng.gen_range::<u32, _>(0..limit)
    }

    /// One time in eight, any number at all.
    fn wild(&mut self) -> bool {
        self.below(8) == 0
    }

    fn number(&mut self, usual: u32) -> u32 {
        if self.wild() {
            self.rng.gen::<u32>()
        } else {
            self.below(usual)
        }
    }

    fn index(&mut self) -> u8 {
        if self.wild() {
            self.rng.gen::<u8>()
        } else {
            u8::try_from(self.below(4)).unwrap_or(0)
        }
    }

    fn unit(&mut self) -> EntityId {
        if self.wild() || self.units.is_empty() {
            return EntityId(self.rng.gen::<u32>());
        }
        let index = self.below(u32::try_from(self.units.len()).unwrap_or(1));
        self.units[index as usize]
    }

    fn kind(&mut self) -> UnitTypeId {
        let index = self.below(u32::try_from(self.kinds.len()).unwrap_or(1));
        self.kinds[index as usize]
    }

    fn coordinate(&mut self) -> SimScalar {
        SimScalar::from_raw(match self.below(8) {
            0 => self.rng.gen::<i64>(),
            1 => i64::MIN,
            2 => i64::MAX,
            3 => -1,
            // Up to 128 cells, the size of the shipped maps.
            _ => self.rng.gen_range::<i64, _>(0..128 << 32),
        })
    }

    fn point(&mut self) -> SimVec2 {
        SimVec2::new(self.coordinate(), self.coordinate())
    }

    fn maybe<T>(&mut self, make: impl Fn(&mut Self) -> T) -> Option<T> {
        self.rng.gen::<bool>().then(|| make(self))
    }

    fn order(&mut self) -> UnitOrder {
        let on = self.rng.gen::<bool>();
        match self.below(KINDS) {
            0 => UnitOrder::Idle,
            1 => UnitOrder::Move {
                target: self.point(),
            },
            2 => UnitOrder::AttackMove {
                target: self.point(),
            },
            3 => UnitOrder::attack(self.unit()),
            4 => UnitOrder::HoldPosition,
            5 => UnitOrder::Stop,
            6 => UnitOrder::UseStim,
            7 => UnitOrder::Produce {
                unit_type: self.kind(),
            },
            8 => UnitOrder::Harvest {
                target: ResourceNodeId(self.number(40)),
            },
            9 => UnitOrder::ReturnCargo,
            10 => UnitOrder::Build {
                structure_type: self.kind(),
                cell_x: self.number(128),
                cell_y: self.number(128),
            },
            11 => UnitOrder::Construct {
                foundation: self.unit(),
            },
            12 => UnitOrder::CancelConstruction,
            13 => UnitOrder::Research {
                upgrade: self.number(120),
            },
            14 => UnitOrder::CancelProduction {
                job_index: self.number(5),
            },
            15 => UnitOrder::Load {
                carrier: self.unit(),
            },
            16 => UnitOrder::UnloadAll,
            17 => UnitOrder::UnloadAt {
                target: self.point(),
            },
            18 => UnitOrder::LoadAll,
            19 => UnitOrder::SetHangarAutoBuild { enabled: on },
            20 => UnitOrder::LoadUnit {
                passenger: self.unit(),
            },
            21 => UnitOrder::SetCreepGeneration { on },
            22 => UnitOrder::Morph { into: self.kind() },
            23 => UnitOrder::CancelMorph,
            24 => UnitOrder::CancelChannel,
            25 => UnitOrder::HangarBuild,
            26 => UnitOrder::HangarCancelLast,
            _ => self.compound_order(on),
        }
    }

    fn compound_order(&mut self, on: bool) -> UnitOrder {
        match self.below(8) {
            0 | 1 => UnitOrder::CastAbility {
                ability_index: self.index(),
                target_pos: self.maybe(Self::point),
                target_entity: self.maybe(Self::unit),
            },
            2 => UnitOrder::SwitchMode {
                ability_index: self.index(),
                direction: if on {
                    ModeDirection::Enter
                } else {
                    ModeDirection::Leave
                },
                target: self.maybe(Self::point),
            },
            3 => UnitOrder::SetRally {
                target: match self.below(3) {
                    0 => RallyTarget::Point(self.point()),
                    1 => RallyTarget::Unit(self.unit()),
                    _ => RallyTarget::Node(ResourceNodeId(self.number(40))),
                },
                slot: self.maybe(Self::index),
            },
            4 => UnitOrder::Follow {
                target: self.unit(),
                kind: if on {
                    FollowKind::Move
                } else {
                    FollowKind::AcquireMove
                },
            },
            5 => UnitOrder::SetAutocast {
                ability: match self.below(5) {
                    0 => AutocastKey::AttackDash,
                    1 => AutocastKey::Morph { into: self.kind() },
                    2 => AutocastKey::AcquireExcluded,
                    3 => AutocastKey::LeaveMode { mode: self.index() },
                    _ => AutocastKey::Ability {
                        holder: self.kind(),
                        index: self.index(),
                    },
                },
                on,
            },
            6 => UnitOrder::WarpIn {
                product: self.kind(),
                point: self.point(),
            },
            _ => UnitOrder::Merge {
                partner: self.maybe(Self::unit),
            },
        }
    }

    /// A command as it comes off the wire.
    fn command(&mut self, player: PlayerId) -> Result<PlayerCommand, AnyError> {
        let count = self.below(6);
        let command = PlayerCommand {
            player_id: player,
            entities: (0..count).map(|_| self.unit()).collect(),
            order: self.order(),
            queue: self.rng.gen::<bool>(),
        };
        let mut bytes = Vec::new();
        encode_command(&command, &mut bytes)?;
        let (decoded, _) = decode_command(&bytes, player)?;
        assert_eq!(decoded, command);
        Ok(decoded)
    }
}

fn attack(scenario: &str, seed: u64) -> Result<(), AnyError> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let mut world: SimWorld = load_scenario_world(&root, &PathBuf::from(scenario))?;
    let mut nonsense = Nonsense {
        rng: ChaCha8Rng::seed_from_u64(seed),
        units: Vec::new(),
        kinds: world.catalog.archetypes().map(|a| a.unit_type_id).collect(),
    };
    let mut snapshot = RenderSnapshot::default();
    for _ in 0..TICKS {
        nonsense.units.clear();
        nonsense.units.extend(world.entities.keys());
        let player = PlayerId(1);
        let commands = (0..COMMANDS)
            .map(|_| nonsense.command(player))
            .collect::<Result<Vec<_>, _>>()?;
        let bundle = TickBundle {
            tick: Tick(world.current_tick),
            commands,
            state_checksum: None,
        };
        world.step_into(&bundle, &mut snapshot);
        if let Some(diagnostic) = world.diagnostics().first() {
            let tick = world.current_tick;
            return Err(
                format!("{scenario} seed {seed} tick {tick}: {diagnostic}: {bundle:?}").into(),
            );
        }
    }
    Ok(())
}

#[test]
fn nonsense_orders_neither_panic_nor_corrupt_a_start() -> Result<(), AnyError> {
    (1..=2).try_for_each(|seed| attack("scenarios/skirmish.ron", seed))?;
    attack("scenarios/swarm_skirmish.ron", 3)?;
    attack("scenarios/enclave_skirmish.ron", 4)
}

#[test]
fn nonsense_orders_neither_panic_nor_corrupt_a_battle() -> Result<(), AnyError> {
    (1..=2).try_for_each(|seed| attack("scenarios/showcase_effects.ron", seed))?;
    attack("scenarios/showcase.ron", 3)
}

/// A command may name a unit many times, and every tick reads every queue: without a bound this
/// attacker's orders would soon take longer than a tick.
#[test]
fn a_flood_of_queued_orders_leaves_every_queue_short() -> Result<(), AnyError> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let scenario = PathBuf::from("scenarios/skirmish.ron");
    let mut world: SimWorld = load_scenario_world(&root, &scenario)?;
    let player = PlayerId(1);
    let own = world.entities.values().filter(|unit| unit.owner == player);
    let units: Vec<EntityId> = own.map(|unit| unit.id).collect();
    let mut snapshot = RenderSnapshot::default();
    for order in [
        UnitOrder::Stop,
        UnitOrder::Harvest {
            target: ResourceNodeId(1),
        },
    ] {
        for _ in 0..50 {
            let command = PlayerCommand {
                player_id: player,
                entities: units.iter().copied().cycle().take(512).collect(),
                order: order.clone(),
                queue: true,
            };
            let bundle = TickBundle {
                tick: Tick(world.current_tick),
                commands: vec![command; 2],
                state_checksum: None,
            };
            world.step_into(&bundle, &mut snapshot);
            assert_eq!(world.diagnostics().len(), 0);
        }
        let queues = world.entities.values().map(|unit| unit.order_queue.len());
        // Automatic targeting may add one of its own.
        let longest = queues.max().unwrap_or_default();
        assert!(longest <= MAX_QUEUED_ORDERS + 1, "{longest}");
    }
    Ok(())
}
