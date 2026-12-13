//! WP6 of plan `2026-12-02-morphs-larva-warpin-power`: the Warp Gate and warp-in (D-11, D-13 and
//! Amendment 1).
//!
//! # Responsibility
//! Proves, on the shipped catalog loaded as the game loads it, that `StarCraft` II 5.0.14's Warp
//! Gate rules hold:
//! - Reference values (S10 to S12): the Gateway analogue's automatic morph into the Warp Gate
//!   analogue (10 Normal s, the Warp Gate Technology analogue required) and its morphing fast
//!   enabler; the Warp Gate analogue's morph back, enabler, power use and warp ability (16
//!   Normal s, ×3.2 on a fast field, vitals from a tenth, charges of 28, 32 and 45 Normal s).
//! - Researching the upgrade makes an idle Gateway morph at once and a busy one after its queue;
//!   a finished morph back switches the autocast off; an unpowered Gateway does not morph.
//! - A warp takes 286 updates on a slow field and 90 on a fast one; a level change mid-warp
//!   changes the rate from the next update.
//! - Life and shields start at a tenth and rise with progress; damage taken stays taken; an
//!   enemy may attack a warping unit, and one killed by damage refunds nothing.
//! - Losing the field kills the warping unit, refunds its cost in full, returns its supply and
//!   makes the gate's charge ready.
//! - A warping unit takes no order.
//! - Each product recharges the gate for its own time.
//! - The High and Dark Templar analogues are trained and warped only with their structure (B-297),
//!   the Stalker, Sentry and Adept analogues only with the Cybernetics Core analogue (B-301).
//! - Refusals (no power, not seen, occupied, recharging, supply, minerals, unpowered gate, no
//!   gate, a missing structure) leave the world's checksum unchanged.
//! - A ramp takes a warp.
//!
//! # How it fits
//! Rows are found by their analogue, never by slug (charter §3.3). Behaviour is reached through
//! `SimWorld::step` and `PlayerCommand`; state is read through the public entity accessors.
//!
//! # Invariants
//! - `validate_supply_ledger` holds and no diagnostic is raised after every step.
//! - Positions are world units; a structure's centre is its footprint's centre. An update is one
//!   tick; a command's tick is the first update of what it starts.

use sim_core::economy::GameCommandError;
use sim_core::production::{
    MorphAdmissionError, ProductionAdmissionError, ProductionItem, WarpInAdmissionError,
};
use sim_core::{SimWorld, UnitArchetype, UnitCatalog, UpgradeCatalog};
use sim_map::{CellFlags, CliffLevel, GameMap, MapCell, RampDir};
use sim_types::Supply;
use sim_types::{
    CliffReach, EntityId, MorphSpec, PlayerCommand, PlayerId, PlayerSlot, SimScalar, SimVec2, Tick,
    TickBundle, UnitOrder, UnitTypeId, WarpTrainSpec,
};
use std::error::Error;

type TestResult = Result<(), Box<dyn Error>>;

const ME: PlayerId = PlayerId(0);
const FOE: PlayerId = PlayerId(1);
const SIDE: u32 = 64;

/// Exact ticks of `seconds` Normal seconds (× 25 ÷ 1.4).
fn normal_seconds(seconds: f64) -> f64 {
    seconds * 25.0 / 1.4
}

/// Whether an authored exact tick count equals `seconds` Normal seconds to within 2⁻²⁰ of a
/// tick (the row writes nine decimals).
fn ticks_of(ticks: SimScalar, seconds: f64) -> bool {
    (ticks - SimScalar::from_num(normal_seconds(seconds))).abs() <= SimScalar::from_raw(1 << 12)
}

/// The analogue of a row: the text of its `sc2_analogue` before any parenthesis.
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

fn point(x: f64, y: f64) -> SimVec2 {
    SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(y))
}

/// The slow warp point: 2.55 from Pylon B's centre (45, 45), far from every fast enabler.
fn slow_point() -> SimVec2 {
    point(42.5, 45.5)
}

/// The fast warp point: 4.74 from Pylon A's centre (21, 21), whose field the gate beside it
/// lifts to level 2.
fn fast_point() -> SimVec2 {
    point(19.5, 16.5)
}

/// A world of the shipped catalogs: Pylon A at cells 20-21 with a gate beside it (cells 23-25 ×
/// 19-21, centre 3.54 from the Pylon), Pylon B at cells 44-45 far from it, and a Nexus analogue
/// far from both for supply; a rich player.
struct Field {
    world: SimWorld,
    pylon_a: EntityId,
    pylon_b: EntityId,
}

impl Field {
    /// The field with a Warp Gate analogue beside Pylon A.
    fn with_gate() -> Result<(Self, EntityId), Box<dyn Error>> {
        let mut f = Self::bare(GameMap::new(
            SIDE,
            SIDE,
            MapCell::default_ground(CliffLevel(0)),
        )?)?;
        let gate = f.structure("Warp Gate", ME, (23, 19))?;
        f.idle(1)?;
        Ok((f, gate))
    }

    fn bare(map: GameMap) -> Result<Self, Box<dyn Error>> {
        let (units, upgrades) = load()?;
        Self::with_catalogs(map, units, upgrades)
    }

    fn with_catalogs(
        map: GameMap,
        units: UnitCatalog,
        upgrades: UpgradeCatalog,
    ) -> Result<Self, Box<dyn Error>> {
        let mut world = SimWorld::with_catalogs(map, 53, units, upgrades)?;
        let resources = &mut world.player_resources[PlayerSlot::ALL[0]];
        resources.minerals = 20_000;
        resources.gas = 20_000;
        let mut f = Self {
            world,
            pylon_a: EntityId(0),
            pylon_b: EntityId(0),
        };
        f.structure("Nexus", ME, (2, 56))?;
        f.pylon_a = f.structure("Pylon", ME, (20, 20))?;
        f.pylon_b = f.structure("Pylon", ME, (44, 44))?;
        Ok(f)
    }

    fn id(&self, name: &str) -> Result<UnitTypeId, Box<dyn Error>> {
        by_analogue(&self.world.catalog, name)
    }

    fn arch(&self, name: &str) -> Result<&UnitArchetype, Box<dyn Error>> {
        Ok(self.world.catalog.get(self.id(name)?)?)
    }

    /// Spawns a completed structure of the analogue `name` for `owner` with its minimum corner
    /// at `cell`.
    fn structure(
        &mut self,
        name: &str,
        owner: PlayerId,
        cell: (u32, u32),
    ) -> Result<EntityId, Box<dyn Error>> {
        let kind = self.id(name)?;
        Ok(self.world.spawn_structure(kind, owner, cell.0, cell.1)?)
    }

    /// Spawns the Templar Archives and Dark Shrine analogues for `ME`, far from both Pylons
    /// (B-297): what the High and Dark Templar analogues require.
    fn templar_structures(&mut self) -> TestResult {
        self.structure("Templar Archives", ME, (52, 2))?;
        self.structure("Dark Shrine", ME, (57, 2))?;
        Ok(())
    }

    /// Spawns the Cybernetics Core analogue for `ME`, far from both Pylons (B-301): what the
    /// Stalker, Sentry and Adept analogues require.
    fn cybernetics_core(&mut self) -> TestResult {
        self.structure("Cybernetics Core", ME, (47, 2))?;
        Ok(())
    }

    /// Steps one tick with `commands`, checking the ledger and the diagnostics.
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

    fn idle(&mut self, updates: u32) -> TestResult {
        for _ in 0..updates {
            self.step(Vec::new())?;
        }
        Ok(())
    }

    /// Steps one tick with `order` from `ME` to `entities`, returning the order's game command
    /// result.
    fn order(
        &mut self,
        entities: &[EntityId],
        order: UnitOrder,
    ) -> Result<Result<(), GameCommandError>, Box<dyn Error>> {
        self.step(vec![PlayerCommand {
            player_id: ME,
            entities: entities.to_vec(),
            order,
            queue: false,
        }])?;
        Ok(self
            .world
            .game_command_outcomes()
            .last()
            .ok_or("a game command outcome")?
            .result
            .clone()
            .map(|_| ()))
    }

    /// Warps `product` in at `at` from `gates`, in one step, and returns the new unit.
    fn warp(
        &mut self,
        gates: &[EntityId],
        product: UnitTypeId,
        at: SimVec2,
    ) -> Result<EntityId, Box<dyn Error>> {
        let next = EntityId(self.world.next_entity_id);
        self.order(gates, UnitOrder::WarpIn { product, point: at })??;
        let unit = &self.world.entities[&next];
        assert_eq!(unit.unit_type_id, product);
        assert!(unit.is_warping() && !unit.is_completed);
        Ok(next)
    }

    /// Runs `order` through the command phase alone and asserts it was refused with `expected`
    /// and changed nothing.
    fn refused(&mut self, entities: &[EntityId], order: UnitOrder, expected: GameCommandError) {
        let before = self.world.compute_checksum();
        let minerals = self.minerals();
        self.world.process_commands(&TickBundle {
            tick: Tick(self.world.current_tick + 1),
            commands: vec![PlayerCommand {
                player_id: ME,
                entities: entities.to_vec(),
                order,
                queue: false,
            }],
            state_checksum: None,
        });
        let outcome = self.world.drain_game_command_outcomes().next_back();
        assert_eq!(outcome.map(|o| o.result), Some(Err(expected)));
        assert_eq!(
            self.world.compute_checksum(),
            before,
            "a refusal changes nothing"
        );
        assert_eq!(self.minerals(), minerals);
    }

    /// Runs a queue order for `product` at `producer` through the command phase alone, and
    /// returns its production outcome and whether the world's checksum stayed the same.
    fn produce(
        &mut self,
        producer: EntityId,
        product: UnitTypeId,
    ) -> Result<(Result<(), ProductionAdmissionError>, bool), Box<dyn Error>> {
        let before = self.world.compute_checksum();
        self.world.process_commands(&TickBundle {
            tick: Tick(self.world.current_tick + 1),
            commands: vec![PlayerCommand {
                player_id: ME,
                entities: vec![producer],
                order: UnitOrder::Produce { unit_type: product },
                queue: false,
            }],
            state_checksum: None,
        });
        let outcome = self
            .world
            .drain_production_outcomes()
            .next_back()
            .ok_or("a production outcome")?
            .result
            .map(|_| ());
        Ok((outcome, self.world.compute_checksum() == before))
    }

    fn minerals(&self) -> u32 {
        self.world.player_resources[PlayerSlot::ALL[0]].minerals
    }

    fn gas(&self) -> u32 {
        self.world.player_resources[PlayerSlot::ALL[0]].gas
    }

    fn supply_used(&self) -> Supply {
        self.world.player_resources[PlayerSlot::ALL[0]].supply_used
    }

    fn kill(&mut self, id: EntityId) -> TestResult {
        self.world.entities.get_mut(&id).ok_or("a live entity")?.hp = SimScalar::ZERO;
        Ok(())
    }

    /// Steps until `unit` completes its warp and returns the updates taken, the command's tick
    /// counted already (so `1 +` the steps here).
    fn updates_to_complete(&mut self, unit: EntityId, limit: u32) -> Result<u32, Box<dyn Error>> {
        let mut updates = 1;
        while self.world.entities[&unit].is_warping() {
            assert!(updates < limit, "the warp completes within {limit} updates");
            self.idle(1)?;
            updates += 1;
        }
        let unit = &self.world.entities[&unit];
        assert!(unit.is_completed && !unit.is_immobile && !unit.unpushable);
        Ok(updates)
    }

    /// The gate's warp ability.
    fn warp_spec(&self) -> Result<&WarpTrainSpec, Box<dyn Error>> {
        self.arch("Warp Gate")?
            .capabilities
            .warp_train
            .as_ref()
            .ok_or_else(|| "the Warp Gate analogue warps".into())
    }

    /// The Gateway analogue's morph into the Warp Gate analogue.
    fn gate_morph(&self) -> Result<MorphSpec, Box<dyn Error>> {
        let [morph] = self.arch("Gateway")?.capabilities.morphs.as_slice() else {
            return Err("the Gateway analogue has one morph".into());
        };
        Ok(morph.clone())
    }
}

/// S10–S12: the shipped Gateway analogue follows `StarCraft` II 5.0.14: its automatic morph
/// into the Warp Gate analogue and its morphing fast enabler.
#[test]
fn the_shipped_gateway_row_follows_starcraft() -> TestResult {
    let (f, _) = Field::with_gate()?;
    let catalog = &f.world.catalog;
    let gateway = f.arch("Gateway")?;
    let warp_gate = f.arch("Warp Gate")?;
    let fast = catalog
        .power_network("fast_enabler")
        .ok_or("the fast enabler network")?;
    // UpgradeToWarpGate (liberty AbilData:3255-3279): 10 Normal s, a queue job, autocast on,
    // requires the Warp Gate Technology analogue researched at the Cybernetics Core analogue.
    let morph = f.gate_morph()?;
    assert_eq!(
        catalog.get_by_slug(&morph.into).map(|a| a.unit_type_id),
        Some(warp_gate.unit_type_id)
    );
    assert!(ticks_of(morph.ticks, 10.0), "{}", morph.ticks);
    assert_eq!(morph.whole_ticks(), 179);
    assert!(morph.queue && !morph.back_morph);
    // AutoCast and AutoCastOn (balancemulti AbilData:976-977): the Gateway analogue's one
    // autocast is this morph, on at creation (plan `2026-12-07-autocast-toggle` D-1).
    let [autocast] = gateway.capabilities.autocasts.as_slice() else {
        return Err("the Gateway analogue has one autocast".into());
    };
    assert!(autocast.source.is_morph_into(&morph.into) && autocast.on_at_creation);
    assert_eq!(morph.requires_structures, Vec::<String>::new());
    let [upgrade] = morph.requires_upgrades.as_slice() else {
        return Err("the morph requires one upgrade".into());
    };
    let upgrade = f
        .world
        .upgrade_catalog
        .get_by_slug(upgrade)
        .ok_or("the required upgrade")?;
    assert_eq!(
        catalog.get_by_slug(&upgrade.researched_at).map(analogue),
        Some("Cybernetics Core")
    );
    assert_eq!((upgrade.mineral_cost, upgrade.gas_cost), (50, 50));
    // FastEnablerGatewayMorphingPowerSource (balancemulti BehaviorData:559-568).
    let [enabler] = gateway.capabilities.power_sources.as_slice() else {
        return Err("the Gateway analogue provides one field".into());
    };
    assert_eq!(
        (
            enabler.network,
            enabler.radius,
            enabler.level,
            enabler.reach
        ),
        (fast, SimScalar::from_num(6.5), 2, CliffReach::NotLower)
    );
    assert!(enabler.only_while_morphing && enabler.requires.is_none());
    Ok(())
}

/// S10–S12: the shipped Warp Gate analogue follows `StarCraft` II 5.0.14: morph-only at the
/// Gateway's totals, a power user, its morph back, its fast enabler and its warp ability.
#[test]
fn the_shipped_warp_gate_row_follows_starcraft() -> TestResult {
    let (f, _) = Field::with_gate()?;
    let catalog = &f.world.catalog;
    let gateway = f.arch("Gateway")?;
    let warp_gate = f.arch("Warp Gate")?;
    let power = catalog.power_network("power").ok_or("the power network")?;
    let fast = catalog
        .power_network("fast_enabler")
        .ok_or("the fast enabler network")?;
    assert!(warp_gate.morph_only);
    assert_eq!(warp_gate.trains_units, Vec::<String>::new());
    assert_eq!(
        (
            warp_gate.mineral_cost,
            warp_gate.gas_cost,
            warp_gate.supply_cost
        ),
        (gateway.mineral_cost, gateway.gas_cost, gateway.supply_cost),
        "the morph costs nothing"
    );
    assert_eq!(
        (
            warp_gate.max_hp,
            warp_gate.max_shields,
            warp_gate.life_armor
        ),
        (
            SimScalar::from_i32(500),
            SimScalar::from_i32(500),
            SimScalar::ONE
        )
    );
    let user = warp_gate
        .capabilities
        .power_user
        .ok_or("the Warp Gate analogue uses power")?;
    assert_eq!(
        (user.network, user.place_level, user.min_level),
        (power, 1, 1)
    );
    let [back] = warp_gate.capabilities.morphs.as_slice() else {
        return Err("the Warp Gate analogue has one morph".into());
    };
    assert_eq!(
        catalog.get_by_slug(&back.into).map(|a| a.unit_type_id),
        Some(gateway.unit_type_id)
    );
    assert_eq!(back.whole_ticks(), 179);
    assert!(back.queue && back.back_morph);
    assert_eq!(warp_gate.capabilities.autocasts, []);
    // FastEnablerPowerSource (void BehaviorData:1143-1149).
    let [enabler] = warp_gate.capabilities.power_sources.as_slice() else {
        return Err("the Warp Gate analogue provides one field".into());
    };
    assert_eq!(
        (
            enabler.network,
            enabler.radius,
            enabler.level,
            enabler.reach
        ),
        (fast, SimScalar::from_num(6.5), 2, CliffReach::NotLower)
    );
    assert!(!enabler.only_while_morphing && !enabler.while_under_construction);
    // WarpGateTrain: Time 16, ×3.2 at level 2, vitals from 0.1, the Gateway's products with
    // their charges (void AbilData:917-984).
    let spec = f.warp_spec()?;
    assert_eq!(spec.network, power);
    assert!(ticks_of(spec.ticks, 16.0), "{}", spec.ticks);
    assert_eq!(
        (spec.fast_level, spec.fast_rate),
        (2, SimScalar::from_num(3.2))
    );
    assert_eq!(spec.vital_start, SimScalar::from_num(0.1));
    let mut gateway_products: Vec<UnitTypeId> = gateway
        .trains_units
        .iter()
        .filter_map(|slug| catalog.get_by_slug(slug).map(|a| a.unit_type_id))
        .collect();
    let mut warped: Vec<UnitTypeId> = spec.products.iter().map(|p| p.unit).collect();
    gateway_products.sort_unstable();
    warped.sort_unstable();
    assert_eq!(
        warped, gateway_products,
        "the Warp Gate warps what the Gateway trains"
    );
    for (name, seconds) in [
        ("Zealot", 28.0),
        ("Stalker", 32.0),
        ("Sentry", 32.0),
        ("Adept", 28.0),
        ("High Templar", 45.0),
        ("Dark Templar", 45.0),
    ] {
        let product = spec.product(f.id(name)?).ok_or(name)?;
        assert!(ticks_of(product.charge_ticks, seconds), "{name}");
    }
    Ok(())
}

/// D-11, B-68: researching the upgrade makes an idle Gateway morph at once and a busy one after
/// its queue; the morphs take 179 updates and cost nothing.
#[test]
fn research_morphs_idle_gateways_at_once_and_busy_ones_after_their_queue() -> TestResult {
    let mut f = Field::bare(GameMap::new(
        SIDE,
        SIDE,
        MapCell::default_ground(CliffLevel(0)),
    )?)?;
    let idle_gate = f.structure("Gateway", ME, (23, 19))?;
    let busy_gate = f.structure("Gateway", ME, (16, 19))?;
    let core = f.structure("Cybernetics Core", ME, (20, 23))?;
    f.idle(1)?;
    let gateway = f.id("Gateway")?;
    let warp_gate = f.id("Warp Gate")?;
    let morph = f.gate_morph()?;
    let upgrade = f
        .world
        .upgrade_catalog
        .get_by_slug(&morph.requires_upgrades[0])
        .ok_or("the upgrade")?
        .clone();
    // Without the upgrade a Gateway neither morphs by itself nor on command.
    f.idle(5)?;
    assert!(f.world.entities[&idle_gate].production_queue.is_empty());
    f.refused(
        &[idle_gate],
        UnitOrder::Morph { into: warp_gate },
        MorphAdmissionError::MissingUpgrade(upgrade.upgrade_id).into(),
    );
    // Five Zealot analogues keep the second Gateway busy past the research.
    let zealot = f.id("Zealot")?;
    for _ in 0..5 {
        f.step(vec![PlayerCommand {
            player_id: ME,
            entities: vec![busy_gate],
            order: UnitOrder::Produce { unit_type: zealot },
            queue: false,
        }])?;
    }
    f.step(vec![PlayerCommand {
        player_id: ME,
        entities: vec![core],
        order: UnitOrder::Research {
            upgrade: upgrade.upgrade_id,
        },
        queue: false,
    }])?;
    let mut researched_at = None;
    for update in 0..upgrade.research_ticks + 2 {
        if f.world.player_upgrades[PlayerSlot::ALL[0]]
            .completed_upgrade_slugs
            .contains(&upgrade.slug)
        {
            researched_at = Some(update);
            break;
        }
        assert!(f.world.entities[&idle_gate].production_queue.is_empty());
        f.idle(1)?;
    }
    assert!(researched_at.is_some(), "the research completes");
    let (minerals, gas) = (f.minerals(), f.gas());
    // The next update the idle Gateway starts its morph by itself; the busy one does not.
    f.idle(1)?;
    assert_eq!(f.world.entities[&idle_gate].production_queue.len(), 1);
    assert!(!f.world.entities[&busy_gate].production_queue.is_empty());
    assert_eq!(
        (f.minerals(), f.gas()),
        (minerals, gas),
        "the morph is free"
    );
    f.idle(178)?;
    assert_eq!(f.world.entities[&idle_gate].unit_type_id, gateway);
    f.idle(1)?;
    assert_eq!(f.world.entities[&idle_gate].unit_type_id, warp_gate);
    assert!(f.world.entities[&idle_gate].warp_charge().is_ready());
    // The busy Gateway morphs once its last Zealot analogue has come out.
    let mut updates = 0;
    while f.world.entities[&busy_gate]
        .production_queue
        .iter()
        .any(|job| matches!(job.item, ProductionItem::Unit(_)))
    {
        assert_eq!(f.world.entities[&busy_gate].unit_type_id, gateway);
        f.idle(1)?;
        updates += 1;
        assert!(updates < 5 * 700, "the queue empties");
    }
    f.idle(181)?;
    assert_eq!(f.world.entities[&busy_gate].unit_type_id, warp_gate);
    Ok(())
}

/// D-11, S12: a morph back is refused while the charge recharges; once finished it switches the
/// Gateway's autocast off, and a manual morph still turns it into a Warp Gate with a ready
/// charge.
#[test]
fn a_morph_back_switches_the_autocast_off() -> TestResult {
    let (mut f, gate) = Field::with_gate()?;
    let upgrade = f.gate_morph()?.requires_upgrades[0].clone();
    f.world.research_upgrade(ME, &upgrade)?;
    let gateway = f.id("Gateway")?;
    let warp_gate = f.id("Warp Gate")?;
    let zealot = f.id("Zealot")?;
    f.warp(&[gate], zealot, fast_point())?;
    // MorphBackToGateway's Cost Cooldown: refused while the charge recharges.
    f.refused(
        &[gate],
        UnitOrder::Morph { into: gateway },
        MorphAdmissionError::Recharging(gate).into(),
    );
    while !f.world.entities[&gate].warp_charge().is_ready() {
        f.idle(1)?;
    }
    f.order(&[gate], UnitOrder::Morph { into: gateway })??;
    // While the morph back runs the gate warps nothing.
    f.refused(
        &[gate],
        UnitOrder::WarpIn {
            product: zealot,
            point: fast_point() + point(1.5, 0.0),
        },
        WarpInAdmissionError::Morphing(gate).into(),
    );
    f.idle(178)?;
    let entity = &f.world.entities[&gate];
    assert_eq!(entity.unit_type_id, gateway);
    let into = f.gate_morph()?.into;
    let switch = f
        .arch("Gateway")?
        .capabilities
        .autocasts
        .iter()
        .position(|autocast| autocast.source.is_morph_into(&into))
        .ok_or("the Gateway analogue's morph autocast")?;
    assert!(
        !entity.autocast().is_on(switch),
        "the finished reverse switches the autocast off"
    );
    f.idle(400)?;
    assert_eq!(f.world.entities[&gate].unit_type_id, gateway);
    assert!(f.world.entities[&gate].production_queue.is_empty());
    // A manual morph still works, and the new Warp Gate's charge is ready.
    f.order(&[gate], UnitOrder::Morph { into: warp_gate })??;
    f.idle(178)?;
    assert_eq!(f.world.entities[&gate].unit_type_id, warp_gate);
    assert!(f.world.entities[&gate].warp_charge().is_ready());
    f.warp(&[gate], zealot, fast_point() + point(1.5, 0.0))?;
    Ok(())
}

/// Plan `2026-12-13-sc2-ability-mode-and-slop-gaps` P-12 (WP5, B-307; 5.0.14
/// `UpgradeToWarpGateAutoCastDisabler`, 2 Normal s = 36 ticks): after a Warp Gate analogue
/// morphs back, the Gateway analogue does not morph by itself for 36 ticks with the research
/// done; a switch to on in that window is accepted and is off again by the tick's end (Q0218
/// U-48: every tick); one after the window holds, and the Gateway analogue morphs.
#[test]
fn a_morph_back_holds_the_automatic_morph_off_for_36_ticks() -> TestResult {
    let (mut f, gate) = Field::with_gate()?;
    let upgrade = f.gate_morph()?.requires_upgrades[0].clone();
    f.world.research_upgrade(ME, &upgrade)?;
    let gateway = f.id("Gateway")?;
    let warp_gate = f.id("Warp Gate")?;
    while !f.world.entities[&gate].warp_charge().is_ready() {
        f.idle(1)?;
    }
    f.order(&[gate], UnitOrder::Morph { into: gateway })??;
    let mut waited = 0;
    while f.world.entities[&gate].unit_type_id != gateway {
        f.idle(1)?;
        waited += 1;
        assert!(waited < 400, "the morph back completes");
    }
    let switch_on = UnitOrder::SetAutocast {
        ability: sim_types::AutocastKey::Morph { into: warp_gate },
        on: true,
    };
    let into = f.gate_morph()?.into;
    let switch = f
        .arch("Gateway")?
        .capabilities
        .autocasts
        .iter()
        .position(|autocast| autocast.source.is_morph_into(&into))
        .ok_or("the Gateway analogue's morph autocast")?;
    let held = f.world.entities[&gate].autocast_block_ticks;
    assert!(held > 0, "the disabler runs from the morph's completion");
    let mut ticks = 0;
    while f.world.entities[&gate].autocast_block_ticks > 0 {
        // Switched on in the window: accepted, off again by the tick's end, no morph queued.
        f.order(&[gate], switch_on.clone())??;
        let entity = &f.world.entities[&gate];
        assert!(!entity.autocast().is_on(switch), "held off on tick {ticks}");
        assert!(entity.production_queue.is_empty(), "no automatic morph");
        ticks += 1;
        assert!(ticks <= 36, "the window is 36 ticks");
    }
    assert_eq!(
        (held, ticks),
        (36, 36),
        "36 ticks held off from the completion"
    );
    f.order(&[gate], switch_on)??;
    let entity = &f.world.entities[&gate];
    assert!(entity.autocast().is_on(switch), "after the window it holds");
    assert!(
        !entity.production_queue.is_empty(),
        "and the automatic morph is queued in the same tick"
    );
    f.idle(180)?;
    assert_eq!(f.world.entities[&gate].unit_type_id, warp_gate);
    Ok(())
}

/// WP5's AB5-4: an unpowered Gateway neither starts its autocast nor admits the morph; once
/// powered it morphs by itself.
#[test]
fn an_unpowered_gateway_does_not_morph() -> TestResult {
    let mut f = Field::bare(GameMap::new(
        SIDE,
        SIDE,
        MapCell::default_ground(CliffLevel(0)),
    )?)?;
    // Centre (10.5, 10.5): no Pylon within 6.5.
    let gate = f.structure("Gateway", ME, (9, 9))?;
    let upgrade = f.gate_morph()?.requires_upgrades[0].clone();
    f.world.research_upgrade(ME, &upgrade)?;
    f.idle(2)?;
    assert!(f.world.is_unpowered(gate));
    f.idle(50)?;
    assert!(f.world.entities[&gate].production_queue.is_empty());
    let warp_gate = f.id("Warp Gate")?;
    f.refused(
        &[gate],
        UnitOrder::Morph { into: warp_gate },
        MorphAdmissionError::Unpowered(gate).into(),
    );
    f.structure("Pylon", ME, (12, 12))?;
    f.idle(2)?;
    assert_eq!(f.world.entities[&gate].production_queue.len(), 1);
    Ok(())
}

/// D-13: a warp takes 286 updates (285.714) on a slow field and 90 (285.714 ÷ 3.2 = 89.3) on a
/// fast one.
#[test]
fn a_warp_takes_286_updates_slow_and_90_fast() -> TestResult {
    let (mut f, gate) = Field::with_gate()?;
    let network = f.warp_spec()?.network;
    assert_eq!(f.world.power_level_at(ME, network, slow_point()), 1);
    assert_eq!(f.world.power_level_at(ME, network, fast_point()), 2);
    let zealot = f.id("Zealot")?;
    let slow = f.warp(&[gate], zealot, slow_point())?;
    assert_eq!(f.updates_to_complete(slow, 400)?, 286);
    let (mut f, gate) = Field::with_gate()?;
    let fast = f.warp(&[gate], zealot, fast_point())?;
    assert_eq!(f.updates_to_complete(fast, 400)?, 90);
    Ok(())
}

/// D-13: a fast enabler arriving mid-warp lifts the rate from the next update: 50 updates at 1,
/// then ⌈235.714 ÷ 3.2⌉ = 74 at 3.2.
#[test]
fn a_level_change_mid_warp_changes_the_rate() -> TestResult {
    let (mut f, gate) = Field::with_gate()?;
    let zealot = f.id("Zealot")?;
    let unit = f.warp(&[gate], zealot, slow_point())?;
    f.idle(49)?;
    let progress = f.world.entities[&unit].warp().ok_or("warping")?.progress;
    assert_eq!(progress, SimScalar::from_i32(50));
    // A Nexus analogue centred 5.15 from Pylon B enables its fast field.
    f.structure("Nexus", ME, (47, 40))?;
    let network = f.warp_spec()?.network;
    let remaining = f.updates_to_complete(unit, 400)? - 1;
    assert_eq!(f.world.power_level_at(ME, network, slow_point()), 2);
    assert_eq!(remaining, 74);
    Ok(())
}

/// V5: life and shields start at a tenth and rise with progress to their maxima; damage taken
/// during the warp stays taken.
#[test]
fn vitals_rise_with_progress_and_damage_stays_taken() -> TestResult {
    let (mut f, gate) = Field::with_gate()?;
    f.cybernetics_core()?;
    let stalker = f.id("Stalker")?;
    let (max_hp, max_shields) = {
        let arch = f.arch("Stalker")?;
        (arch.max_hp, arch.max_shields)
    };
    let unit = f.warp(&[gate], stalker, slow_point())?;
    let total = f.warp_spec()?.ticks;
    let tenth = SimScalar::from_num(0.1);
    let at = |share: SimScalar, max: SimScalar| max * tenth + (max - max * tenth) * share;
    let entity = &f.world.entities[&unit];
    let share = SimScalar::ONE / total;
    assert_eq!(
        entity.hp,
        at(share, max_hp),
        "a tenth plus the first update's gain"
    );
    assert_eq!(entity.shields, at(share, max_shields));
    f.idle(99)?;
    let entity = &f.world.entities[&unit];
    let share = SimScalar::from_i32(100) / total;
    let expected_hp = at(share, max_hp);
    let close = |a: SimScalar, b: SimScalar| (a - b).abs() <= SimScalar::from_raw(1 << 8);
    assert!(
        close(entity.hp, expected_hp),
        "{} vs {}",
        entity.hp,
        expected_hp
    );
    assert!(close(entity.shields, at(share, max_shields)));
    // Twenty damage to life mid-warp stays taken.
    f.world.entities.get_mut(&unit).ok_or("unit")?.hp -= SimScalar::from_i32(20);
    f.updates_to_complete(unit, 400)?;
    let entity = &f.world.entities[&unit];
    assert_eq!(entity.hp, max_hp - SimScalar::from_i32(20));
    assert_eq!(entity.shields, max_shields);
    Ok(())
}

/// D-13, Amendment 1: an enemy may attack a warping unit, and one killed by damage refunds
/// nothing and leaves the gate recharging.
#[test]
fn an_enemy_can_kill_a_warping_unit_for_no_refund() -> TestResult {
    let (mut f, gate) = Field::with_gate()?;
    let zealot = f.id("Zealot")?;
    let unit = f.warp(&[gate], zealot, slow_point())?;
    let minerals = f.minerals();
    // Three Stalker analogues out-damage the warp's rising vitals.
    let stalker = f.id("Stalker")?;
    let mut enemies = Vec::new();
    for x in [40.5, 42.5, 44.5] {
        enemies.push(f.world.spawn_unit(stalker, FOE, point(x, 40.5))?);
    }
    f.step(vec![PlayerCommand {
        player_id: FOE,
        entities: enemies,
        order: UnitOrder::attack(unit),
        queue: false,
    }])?;
    let mut died_at = None;
    for update in 0..100 {
        f.idle(1)?;
        if !f.world.entities.contains_key(&unit) {
            died_at = Some(update);
            break;
        }
    }
    assert!(died_at.is_some(), "the warping unit was attacked and died");
    assert_eq!(
        f.minerals(),
        minerals,
        "a warp killed by damage refunds nothing"
    );
    assert!(!f.world.entities[&gate].warp_charge().is_ready());
    Ok(())
}

/// D-13, Amendment 1 (V5 addition): losing the field kills the warping unit, refunds its cost
/// in full, returns its supply and makes the gate's charge ready.
#[test]
fn losing_the_field_kills_refunds_and_readies_the_charge() -> TestResult {
    let (mut f, gate) = Field::with_gate()?;
    f.cybernetics_core()?;
    let stalker = f.id("Stalker")?;
    let (minerals, gas, supply) = (f.minerals(), f.gas(), f.supply_used());
    let unit = f.warp(&[gate], stalker, slow_point())?;
    let arch = f.arch("Stalker")?;
    let (cost_m, cost_g, food) = (arch.mineral_cost, arch.gas_cost, arch.supply_cost);
    assert_eq!(
        (f.minerals(), f.gas(), f.supply_used()),
        (
            minerals - cost_m,
            gas - cost_g,
            supply.checked_add(food).ok_or("supply")?
        )
    );
    f.idle(100)?;
    assert!(!f.world.entities[&gate].warp_charge().is_ready());
    let pylon_b = f.pylon_b;
    f.kill(pylon_b)?;
    f.idle(1)?;
    assert!(
        !f.world.entities.contains_key(&unit),
        "the warp died with its field"
    );
    assert_eq!(
        (f.minerals(), f.gas(), f.supply_used()),
        (minerals, gas, supply)
    );
    assert!(f.world.entities[&gate].warp_charge().is_ready());
    Ok(())
}

/// D-13: a warping unit takes no order.
#[test]
fn a_warping_unit_takes_no_order() -> TestResult {
    let (mut f, gate) = Field::with_gate()?;
    let zealot = f.id("Zealot")?;
    let unit = f.warp(&[gate], zealot, slow_point())?;
    let position = f.world.entities[&unit].position;
    f.refused(
        &[unit],
        UnitOrder::Move {
            target: point(30.5, 30.5),
        },
        GameCommandError::WarpingRecipient(unit),
    );
    f.idle(20)?;
    assert_eq!(f.world.entities[&unit].position, position);
    assert!(f.world.entities[&unit].order_queue.is_empty());
    Ok(())
}

/// D-13, S11: each product recharges the gate for its own charge time, in whole updates.
#[test]
fn charges_recharge_per_product() -> TestResult {
    for (name, updates) in [
        ("Zealot", 500),
        ("Stalker", 572),
        ("High Templar", 804),
        ("Dark Templar", 804),
    ] {
        let (mut f, gate) = Field::with_gate()?;
        f.templar_structures()?;
        f.cybernetics_core()?;
        let product = f.id(name)?;
        f.warp(&[gate], product, fast_point())?;
        let mut taken = 1;
        while !f.world.entities[&gate].warp_charge().is_ready() {
            f.refused(
                &[gate],
                UnitOrder::WarpIn {
                    product,
                    point: slow_point(),
                },
                WarpInAdmissionError::Recharging(gate).into(),
            );
            f.idle(1)?;
            taken += 1;
        }
        assert_eq!(taken, updates, "{name}");
        f.warp(&[gate], product, slow_point())?;
    }
    Ok(())
}

/// B-297: the Gateway analogue trains the High and Dark Templar analogues and the Warp Gate
/// analogue warps them in (liberty AbilData:2000-2007 `GatewayTrain` Train4 and Train5;
/// AbilData:2962-2969 `WarpGateTrain`), each only once its owner has a completed Templar Archives
/// or Dark Shrine analogue (`HaveTemplarArchives`, `HaveDarkShrine`); a refusal changes nothing.
#[test]
fn templar_analogues_need_their_structure_at_the_gateway_and_the_warp_gate() -> TestResult {
    for (name, required) in [
        ("High Templar", "Templar Archives"),
        ("Dark Templar", "Dark Shrine"),
    ] {
        let mut f = Field::bare(GameMap::new(
            SIDE,
            SIDE,
            MapCell::default_ground(CliffLevel(0)),
        )?)?;
        let gateway = f.structure("Gateway", ME, (23, 19))?;
        let warp_gate = f.structure("Warp Gate", ME, (40, 47))?;
        f.idle(1)?;
        let (product, structure) = (f.id(name)?, f.id(required)?);
        assert!(
            f.arch("Gateway")?.trains_units.iter().any(|slug| f
                .world
                .catalog
                .get_by_slug(slug)
                .map(|a| a.unit_type_id)
                == Some(product)),
            "the Gateway analogue trains the {name} analogue"
        );
        // 5.0.14 Train time 55 Normal s (liberty AbilData:2000-2007) = 982 updates.
        assert_eq!(f.arch(name)?.build_time_ticks, 982, "{name}");
        assert_eq!(
            f.produce(gateway, product)?,
            (
                Err(ProductionAdmissionError::MissingPrerequisite(structure)),
                true
            ),
            "{name}"
        );
        f.refused(
            &[warp_gate],
            UnitOrder::WarpIn {
                product,
                point: slow_point(),
            },
            WarpInAdmissionError::MissingPrerequisite(structure).into(),
        );
        // The other Templar's structure does not meet it.
        let other = if required == "Dark Shrine" {
            "Templar Archives"
        } else {
            "Dark Shrine"
        };
        f.structure(other, ME, (52, 2))?;
        f.idle(1)?;
        assert_eq!(
            f.produce(gateway, product)?,
            (
                Err(ProductionAdmissionError::MissingPrerequisite(structure)),
                true
            ),
            "{name}"
        );
        f.structure(required, ME, (57, 2))?;
        f.idle(1)?;
        assert_eq!(f.produce(gateway, product)?.0, Ok(()), "{name}");
        let queue = &f.world.entities[&gateway].production_queue;
        assert!(
            matches!(
                queue.front().map(|job| &job.item),
                Some(ProductionItem::Unit(unit)) if *unit == product
            ),
            "the Gateway analogue trains the {name} analogue"
        );
        f.warp(&[warp_gate], product, slow_point())?;
        assert!(!f.world.entities[&warp_gate].warp_charge().is_ready());
    }
    Ok(())
}

/// B-301: the Gateway analogue trains and the Warp Gate analogue warps the Stalker, Sentry and
/// Adept analogues only once their owner has a completed Cybernetics Core analogue
/// (`HaveCyberneticsCore`: `GatewayTrain` Train2 and Train6, liberty AbilData:1996-1999 and
/// 2008-2011, Train7, void AbilData:1806-1809; `WarpGateTrain` Train2 and Train6, liberty
/// AbilData:2958-2961 and 2970-2973, Train7, void AbilData:975-986); a refusal changes nothing.
#[test]
fn gateway_units_need_the_cybernetics_core_at_the_gateway_and_the_warp_gate() -> TestResult {
    for name in ["Stalker", "Sentry", "Adept"] {
        let mut f = Field::bare(GameMap::new(
            SIDE,
            SIDE,
            MapCell::default_ground(CliffLevel(0)),
        )?)?;
        let gateway = f.structure("Gateway", ME, (23, 19))?;
        let warp_gate = f.structure("Warp Gate", ME, (40, 47))?;
        f.idle(1)?;
        let (product, core) = (f.id(name)?, f.id("Cybernetics Core")?);
        assert_eq!(
            f.produce(gateway, product)?,
            (
                Err(ProductionAdmissionError::MissingPrerequisite(core)),
                true
            ),
            "{name}"
        );
        f.refused(
            &[warp_gate],
            UnitOrder::WarpIn {
                product,
                point: slow_point(),
            },
            WarpInAdmissionError::MissingPrerequisite(core).into(),
        );
        f.cybernetics_core()?;
        f.idle(1)?;
        assert_eq!(f.produce(gateway, product)?.0, Ok(()), "{name}");
        let queue = &f.world.entities[&gateway].production_queue;
        assert!(
            matches!(
                queue.front().map(|job| &job.item),
                Some(ProductionItem::Unit(unit)) if *unit == product
            ),
            "the Gateway analogue trains the {name} analogue"
        );
        f.warp(&[warp_gate], product, slow_point())?;
        assert!(!f.world.entities[&warp_gate].warp_charge().is_ready());
    }
    Ok(())
}

/// D-13: of two selected gates the lowest-id ready one warps; each refusal leaves the world's
/// checksum unchanged.
#[test]
fn refusals_leave_the_world_unchanged() -> TestResult {
    let (mut f, gate) = Field::with_gate()?;
    let zealot = f.id("Zealot")?;
    let warp = |product, at| UnitOrder::WarpIn { product, point: at };
    // No power: 30 from both Pylons.
    f.refused(
        &[gate],
        warp(zealot, point(32.5, 2.5)),
        WarpInAdmissionError::NoPower.into(),
    );
    // Occupied: on a structure's footprint, and on a unit.
    f.refused(
        &[gate],
        warp(zealot, point(24.5, 20.5)),
        WarpInAdmissionError::Occupied.into(),
    );
    let stalker = f.id("Stalker")?;
    f.world.spawn_unit(stalker, ME, point(43.0, 46.0))?;
    f.idle(1)?;
    f.refused(
        &[gate],
        warp(zealot, slow_point()),
        WarpInAdmissionError::Occupied.into(),
    );
    // Not a gate's product; nothing selected warps.
    let probe = f.id("Probe")?;
    f.refused(
        &[gate],
        warp(probe, fast_point()),
        WarpInAdmissionError::NoEligibleGate.into(),
    );
    f.refused(
        &[f.pylon_a],
        warp(zealot, fast_point()),
        WarpInAdmissionError::NoEligibleGate.into(),
    );
    // Minerals.
    f.world.player_resources[PlayerSlot::ALL[0]].minerals = 99;
    f.refused(
        &[gate],
        warp(zealot, fast_point()),
        WarpInAdmissionError::Minerals {
            required: 100,
            available: 99,
        }
        .into(),
    );
    f.world.player_resources[PlayerSlot::ALL[0]].minerals = 20_000;
    // Supply: fill the capacity to one below a Zealot analogue's two.
    let capacity = f.world.player_resources[PlayerSlot::ALL[0]].supply_max;
    let mut x = 30.5;
    while f.supply_used().checked_add(Supply::ONE).ok_or("supply")? < capacity {
        f.world.spawn_unit(probe, ME, point(x, 60.5))?;
        x += 1.0;
    }
    f.idle(1)?;
    f.refused(
        &[gate],
        warp(zealot, fast_point()),
        WarpInAdmissionError::Supply {
            used: capacity.saturating_sub(Supply::ONE),
            required: Supply::whole(2),
            capacity,
        }
        .into(),
    );
    // Recharging; an unpowered gate.
    let (mut f, gate) = Field::with_gate()?;
    f.warp(&[gate], zealot, fast_point())?;
    f.refused(
        &[gate],
        warp(zealot, slow_point()),
        WarpInAdmissionError::Recharging(gate).into(),
    );
    let far_gate = f.structure("Warp Gate", ME, (8, 30))?;
    f.idle(1)?;
    f.refused(
        &[far_gate],
        warp(zealot, slow_point()),
        WarpInAdmissionError::Unpowered(far_gate).into(),
    );
    // The lowest-id free gate warps: the recharging one is passed over for a ready one.
    let second = f.structure("Warp Gate", ME, (40, 47))?;
    f.idle(1)?;
    f.warp(&[gate, second], zealot, slow_point())?;
    assert!(!f.world.entities[&second].warp_charge().is_ready());
    Ok(())
}

/// D-13: a point the owner does not see is refused, and the world equals one that never asked:
/// a Pylon placed between two ticks powers at once (the power phase runs first) but is seen
/// only from the vision phase of the tick it first stands in.
#[test]
fn an_unseen_point_is_refused() -> TestResult {
    let mut checksums = Vec::new();
    for asks in [false, true] {
        let (mut f, gate) = Field::with_gate()?;
        let product = f.id("Zealot")?;
        f.structure("Pylon", ME, (54, 10))?;
        let target = point(55.0, 14.5);
        let commands = if asks {
            vec![PlayerCommand {
                player_id: ME,
                entities: vec![gate],
                order: UnitOrder::WarpIn {
                    product,
                    point: target,
                },
                queue: false,
            }]
        } else {
            Vec::new()
        };
        let minerals = f.minerals();
        f.step(commands)?;
        checksums.push(f.world.last_checksum());
        assert_eq!(f.minerals(), minerals);
        if asks {
            let outcome = f.world.game_command_outcomes().last().ok_or("an outcome")?;
            assert_eq!(outcome.result, Err(WarpInAdmissionError::NotVisible.into()));
            // One tick later the Pylon has seen the point.
            f.warp(&[gate], product, target)?;
        }
    }
    assert_eq!(checksums[0], checksums[1], "the refusal changed nothing");
    Ok(())
}

/// D-13 (5.0.14 `IgnoreRampTest`): a ramp's cell takes a warp.
#[test]
fn a_ramp_takes_a_warp() -> TestResult {
    let mut cells = vec![MapCell::default_ground(CliffLevel(0)); (SIDE * SIDE) as usize];
    for y in 0..SIDE {
        for x in 48..SIDE {
            cells[(y * SIDE + x) as usize] = MapCell::default_ground(CliffLevel(1));
        }
    }
    for y in 40..=50 {
        let cell = &mut cells[(y * SIDE + 47) as usize];
        cell.ramp = Some(RampDir::East);
        cell.flags = CellFlags::GROUND_PATHABLE | CellFlags::RAMP;
    }
    let map = GameMap::from_cells(SIDE, SIDE, cells, Vec::new(), Vec::new())?;
    let mut f = Field::bare(map)?;
    let gate = f.structure("Warp Gate", ME, (23, 19))?;
    f.idle(1)?;
    let ramp = point(47.5, 45.5);
    let zealot = f.id("Zealot")?;
    let unit = f.warp(&[gate], zealot, ramp)?;
    assert_eq!(f.world.entities[&unit].position, ramp);
    f.updates_to_complete(unit, 400)?;
    Ok(())
}
