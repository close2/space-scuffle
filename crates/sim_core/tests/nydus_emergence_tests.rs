//! The Nydus Worm's summon and emergence, the set-down rally and the emergence alert (plan
//! `2026-12-09-nydus-network` §7, P-11 to P-15; WP3).
//!
//! # Responsibility
//! Proves, through `PlayerCommand` on the shipped catalogs, that the Nydus Network analogue's
//! summon lays the Worm analogue anywhere its owner sees, paying the Worm's cost and starting
//! the ability's cooldown, and lays nothing and costs nothing when refused (P-11, D-7); that the
//! Worm emerges at the row's `build_vital_start` of its life, holds its
//! `constructing_armor_bonus` while it emerges, may not be cancelled and is struck and killed as
//! any foundation (P-11, P-12, D-8); that its completion alerts its owner's enemies only, with
//! no vision (P-13, Amendment 1); that a structure exit sends each unit it sets down along its
//! rally (P-14, D-5); and that the completed Worm grows creep from its source's birth mask to
//! its grown mask (P-15).
//!
//! # How it fits
//! The shared hold itself is `nydus_tests` (WP2). Rows are found by their `sc2_inspiration`
//! analogue, never by slug (charter §3.3), and every cost, cooldown, armour, life share and mask
//! is read back from the catalog, never typed in.
//!
//! # Invariants
//! No step raises a diagnostic or breaks the supply ledger, and the summon and emergence give one
//! checksum under the movement order rotations 0, 1 and 7 (P-22).

use sim_core::economy::GameCommandError;
use sim_core::{calculate_hit_damage, SimWorld, UnitArchetype};
use sim_map::{CliffLevel, GameMap, MapCell};
use sim_types::{
    AbilityEffectSpec, AttackOrigin, EntityId, FactionId, PlayerCommand, PlayerId, PlayerSlot,
    PlayerView, RallyTarget, SimScalar, SimVec2, SiteRefusal, Tick, TickBundle, UnitOrder,
    UnitTypeId, VisibilityState,
};
use std::error::Error;

type TestResult = Result<(), Box<dyn Error>>;

const ME: PlayerId = PlayerId(0);
const FOE: PlayerId = PlayerId(1);
const SIDE: u32 = 64;
/// The Network's cell: its 3×3 footprint covers cells 10 to 12.
const NETWORK_CELL: (u32, u32) = (10, 10);
/// The cell the Worm is summoned on (its centre cell): far from the Network, seen by a scout.
const SITE: (u32, u32) = (40, 40);
/// Where the owner's scout stands: south of the site, off its footprint, within sight of it.
const SCOUT: (f64, f64) = (40.5, 35.5);
/// The enemy's own structure, far from every scene.
const FOE_CELL: (u32, u32) = (56, 56);
/// A cell nobody sees.
const FOGGED: (u32, u32) = (52, 12);
/// Updates any scenario waits for a state before it fails.
const PATIENCE: u32 = 2_000;

fn analogue(archetype: &UnitArchetype) -> &str {
    archetype
        .sc2_analogue()
        .and_then(|analogue| analogue.split(" (").next())
        .unwrap_or_default()
}

/// The point (`x`, `y`), world units.
fn at(x: f64, y: f64) -> SimVec2 {
    SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(y))
}

/// The centre of cell `(x, y)`.
fn centre((x, y): (u32, u32)) -> SimVec2 {
    at(f64::from(x) + 0.5, f64::from(y) + 0.5)
}

/// A flat world with the shipped catalogs, two rich players, the owner's completed Network and
/// a scout of the owner's that sees [`SITE`]; the enemy holds a structure far away.
struct Field {
    world: SimWorld,
    network: EntityId,
    worm_kind: UnitTypeId,
    summon: u8,
    faction: FactionId,
    scout: EntityId,
}

impl Field {
    fn new() -> Result<Self, Box<dyn Error>> {
        Self::rotated(0)
    }

    /// The field under movement order rotation `rotation` (P-22).
    fn rotated(rotation: u32) -> Result<Self, Box<dyn Error>> {
        let catalogs = sim_fixtures::shipped_catalogs();
        let map = GameMap::new(SIDE, SIDE, MapCell::default_ground(CliffLevel(0)))?;
        let mut world = SimWorld::with_catalogs(map, 0x4E_D6, catalogs.units, catalogs.upgrades)?;
        world.set_movement_order_rotation(rotation);
        for slot in PlayerSlot::ALL.into_iter().take(2) {
            let resources = &mut world.player_resources[slot];
            resources.minerals = 5_000;
            resources.gas = 5_000;
        }
        let network_kind = find(&world, |arch| analogue(arch) == "Nydus Network")?;
        let network_arch = world.catalog.get(network_kind)?;
        let faction = network_arch.faction;
        let (summon, laid) = network_arch
            .abilities
            .iter()
            .zip(0_u8..)
            .find_map(|(ability, index)| match &ability.effect {
                AbilityEffectSpec::PlaceStructure(spec) => Some((index, spec.structure.clone())),
                _ => None,
            })
            .ok_or("the Network summons a structure")?;
        let worm_kind = world
            .catalog
            .get_by_slug(&laid)
            .ok_or("the summoned row exists")?
            .unit_type_id;
        assert_eq!(
            analogue(world.catalog.get(worm_kind)?),
            "Nydus Worm",
            "the summon lays the Worm analogue"
        );
        let network = world.spawn_structure(network_kind, ME, NETWORK_CELL.0, NETWORK_CELL.1)?;
        // The enemy holds a structure far from every scene, so it is not defeated.
        world.spawn_structure(network_kind, FOE, FOE_CELL.0, FOE_CELL.1)?;
        let mut field = Self {
            world,
            network,
            worm_kind,
            summon,
            faction,
            scout: network,
        };
        let scout = field.swarm("Zergling")?;
        field.scout = field.world.spawn_unit(scout, ME, at(SCOUT.0, SCOUT.1))?;
        field.step(Vec::new())?;
        assert!(field.sees(SITE), "the scout sees the site");
        assert!(!field.sees(FOGGED), "nobody sees the fogged cell");
        Ok(field)
    }

    /// The Swarm unit with analogue `name`.
    fn swarm(&self, name: &str) -> Result<UnitTypeId, Box<dyn Error>> {
        find(&self.world, |arch| {
            analogue(arch) == name && arch.faction == self.faction
        })
    }

    fn worm_arch(&self) -> Result<&UnitArchetype, Box<dyn Error>> {
        Ok(self.world.catalog.get(self.worm_kind)?)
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

    fn idle(&mut self, updates: u32) -> TestResult {
        for _ in 0..updates {
            self.step(Vec::new())?;
        }
        Ok(())
    }

    fn command(&mut self, player: PlayerId, entities: &[EntityId], order: UnitOrder) -> TestResult {
        self.step(vec![PlayerCommand {
            player_id: player,
            entities: entities.to_vec(),
            order,
            queue: false,
        }])
    }

    /// The summon's order at the centre of `cell`.
    fn summon_at(&self, cell: (u32, u32)) -> UnitOrder {
        UnitOrder::CastAbility {
            ability_index: self.summon,
            target_pos: Some(centre(cell)),
            target_entity: None,
        }
    }

    fn accepts(&self, cell: (u32, u32)) -> bool {
        self.world
            .would_accept_cast_order(self.network, self.summon, Some(centre(cell)), None)
    }

    /// The owner's Worms, in id order.
    fn worms(&self) -> Vec<EntityId> {
        self.world
            .entities
            .values()
            .filter(|entity| entity.unit_type_id == self.worm_kind && entity.owner == ME)
            .map(|entity| entity.id)
            .collect()
    }

    /// The owner's minerals and gas.
    fn purse(&self) -> (u32, u32) {
        let resources = &self.world.player_resources[PlayerSlot::ALL[0]];
        (resources.minerals, resources.gas)
    }

    fn cooldown(&self) -> u16 {
        self.world.entities[&self.network].ability_cooldowns[usize::from(self.summon)]
    }

    /// Whether `player` sees cell `(x, y)` now.
    fn sees_as(&self, player: PlayerId, (x, y): (u32, u32)) -> bool {
        self.world
            .vision_maps
            .get(player)
            .is_some_and(|map| map.visibility_at(x, y) == VisibilityState::Visible)
    }

    fn sees(&self, cell: (u32, u32)) -> bool {
        self.sees_as(ME, cell)
    }

    /// Summons a Worm at [`SITE`] and returns it with the tick it was laid.
    fn lay(&mut self) -> Result<(EntityId, u32), Box<dyn Error>> {
        let before = self.worms().len();
        self.command(ME, &[self.network], self.summon_at(SITE))?;
        for _ in 0..PATIENCE {
            if let Some(&worm) = self.worms().get(before) {
                return Ok((worm, self.world.current_tick));
            }
            self.step(Vec::new())?;
        }
        Err("no Worm was laid".into())
    }

    /// Steps until `worm` completes; the tick it did.
    fn emerge(&mut self, worm: EntityId) -> Result<u32, Box<dyn Error>> {
        for _ in 0..PATIENCE {
            if self.world.entities[&worm].is_completed {
                return Ok(self.world.current_tick);
            }
            self.step(Vec::new())?;
        }
        Err("the Worm did not emerge".into())
    }

    fn view(&self, viewer: PlayerId) -> PlayerView {
        let mut view = PlayerView::default();
        self.world.write_player_view(viewer, &mut view);
        view
    }
}

fn find(
    world: &SimWorld,
    wanted: impl Fn(&UnitArchetype) -> bool,
) -> Result<UnitTypeId, Box<dyn Error>> {
    Ok(world
        .catalog
        .archetypes()
        .find(|arch| wanted(arch))
        .ok_or("the shipped catalog has no such row")?
        .unit_type_id)
}

/// P-11: the summon at a seen point far across the map pays the Worm's cost, starts the
/// ability's cooldown and lays a foundation at the row's share of its life, which completes
/// after the row's build time; a second summon waits out the cooldown.
#[test]
fn the_summon_lays_a_paid_worm_and_cools_down() -> TestResult {
    let mut field = Field::new()?;
    let arch = field.worm_arch()?;
    let (minerals, gas, build) = (arch.mineral_cost, arch.gas_cost, arch.build_time_ticks);
    let (max_hp, factor) = (arch.max_hp, arch.foundation.build_vital_start);
    let cooldown = field
        .world
        .catalog
        .get(field.world.entities[&field.network].unit_type_id)?
        .abilities[usize::from(field.summon)]
    .cooldown_ticks;
    assert!(field.accepts(SITE));
    let purse = field.purse();
    let (worm, laid) = field.lay()?;
    assert_eq!(
        field.purse(),
        (purse.0 - minerals, purse.1 - gas),
        "the Worm's cost"
    );
    // The cast runs in the command phase and the cooldown counts down in the same tick's upkeep.
    assert_eq!(
        field.cooldown(),
        cooldown - 1,
        "the cooldown starts at the cast"
    );
    let entity = &field.world.entities[&worm];
    assert_eq!(entity.position, centre(SITE), "laid on the target");
    assert!(!entity.is_completed);
    assert_eq!(entity.hp, factor.of(max_hp), "the row's share of its life");
    assert_eq!(entity.hp, max_hp, "the Worm emerges at full life");
    // Laid in the command phase, it raises itself in the same tick's production phase.
    assert_eq!(
        entity.construction.map(|record| record.remaining_ticks),
        Some(build - 1)
    );

    // A second summon is refused while the ability cools down, and lays nothing.
    let second = (SITE.0, SITE.1 - 10);
    assert!(!field.accepts(second), "refused while cooling down");
    field.command(ME, &[field.network], field.summon_at(second))?;
    field.idle(3)?;
    assert_eq!(field.worms().len(), 1);
    // Ordered on the first tick the cooldown allows, it casts at once.
    let mut second_laid = None;
    for _ in 0..PATIENCE {
        if field.accepts(second) {
            field.command(ME, &[field.network], field.summon_at(second))?;
            second_laid = Some(field.world.current_tick);
            break;
        }
        field.step(Vec::new())?;
    }
    let second_laid = second_laid.ok_or("the cooldown ended")?;
    assert_eq!(field.worms().len(), 2, "laid on the tick it was ordered");
    assert_eq!(
        second_laid - laid,
        u32::from(cooldown),
        "one Worm per cooldown per Network"
    );
    let completed = field.emerge(worm)?;
    assert_eq!(
        completed - laid,
        build,
        "it raises itself over its build time"
    );
    assert_eq!(field.world.entities[&worm].hp, max_hp);
    Ok(())
}

/// P-11: a fogged site, an obstructed site and an unaffordable summon lay nothing, cost nothing
/// and start no cooldown; the fogged site's refusal is typed.
#[test]
fn a_refused_summon_costs_nothing() -> TestResult {
    let mut field = Field::new()?;
    let purse = field.purse();
    assert!(
        !field.accepts(FOGGED),
        "a fogged site is refused at the order"
    );
    let corner = (FOGGED.0 - 1, FOGGED.1 - 1);
    assert_eq!(
        field
            .world
            .preview_site(ME, field.worm_kind, corner.0, corner.1),
        Err(SiteRefusal::NotVisible)
    );
    field.command(ME, &[field.network], field.summon_at(FOGGED))?;
    field.idle(5)?;
    assert_eq!(field.worms(), Vec::<EntityId>::new());
    assert_eq!((field.purse(), field.cooldown()), (purse, 0));

    // A unit of the owner's on the site: the order is admitted on the player's knowledge, the
    // cast refused on the truth.
    let ling = field.swarm("Zergling")?;
    let squatter = field.world.spawn_unit(ling, ME, centre(SITE))?;
    field.command(ME, &[field.network], field.summon_at(SITE))?;
    field.idle(5)?;
    assert_eq!(
        field.worms(),
        Vec::<EntityId>::new(),
        "an obstructed site takes no Worm"
    );
    assert_eq!((field.purse(), field.cooldown()), (purse, 0));
    field
        .world
        .entities
        .get_mut(&squatter)
        .ok_or("the squatter")?
        .hp = SimScalar::ZERO;
    field.step(Vec::new())?;

    let minerals = field.worm_arch()?.mineral_cost;
    field.world.player_resources[PlayerSlot::ALL[0]].minerals = minerals - 1;
    assert!(!field.accepts(SITE), "an unaffordable summon is refused");
    field.command(ME, &[field.network], field.summon_at(SITE))?;
    field.idle(5)?;
    assert_eq!(field.worms(), Vec::<EntityId>::new());
    assert_eq!(field.purse(), (minerals - 1, purse.1));
    assert_eq!(field.cooldown(), 0);
    Ok(())
}

/// P-11: the emerging Worm refuses `CancelConstruction` with `NotCancelable`, and stays.
#[test]
fn the_emerging_worm_cannot_be_cancelled() -> TestResult {
    let mut field = Field::new()?;
    let (worm, _) = field.lay()?;
    let purse = field.purse();
    field.command(ME, &[worm], UnitOrder::CancelConstruction)?;
    let outcome = field
        .world
        .game_command_outcomes()
        .last()
        .map(|outcome| outcome.result.clone())
        .ok_or("an outcome")?;
    assert_eq!(outcome, Err(GameCommandError::NotCancelable(worm)));
    field.step(Vec::new())?;
    assert!(field
        .world
        .entities
        .get(&worm)
        .is_some_and(sim_core::Entity::is_alive));
    assert_eq!(field.purse(), purse, "nothing refunded");
    Ok(())
}

/// The drops of `target`'s life in the updates of `updates` in which it fell, each with the
/// life it had before.
fn hits(
    field: &mut Field,
    target: EntityId,
    updates: u32,
) -> Result<Vec<SimScalar>, Box<dyn Error>> {
    let mut drops = Vec::new();
    for _ in 0..updates {
        let before = field.world.entities[&target].hp;
        field.step(Vec::new())?;
        let after = field.world.entities[&target].hp;
        if after < before {
            drops.push(before - after);
        }
    }
    Ok(drops)
}

/// Orders `attacker` of the enemy's to attack `target`, once the attacker's own sight shows it.
fn strike(field: &mut Field, attacker: EntityId, target: EntityId) -> TestResult {
    field.step(Vec::new())?;
    field.command(
        FOE,
        &[attacker],
        UnitOrder::AttackTarget {
            target,
            origin: AttackOrigin::Explicit,
        },
    )
}

/// P-11, P-12: an enemy strikes the emerging Worm through its armour and its emergence bonus,
/// and through its armour alone once it has emerged; it is not invulnerable and dies under
/// enough damage before completing. The attacker is the Swarm's ranged Hydralisk analogue; its
/// melee twin is [`a_melee_attacker_strikes_the_emerging_worm`].
#[test]
fn the_emerging_worm_is_struck_through_its_bonus_armour() -> TestResult {
    let mut field = Field::new()?;
    let (worm, _) = field.lay()?;
    let shooter = field.swarm("Hydralisk")?;
    let weapon = field
        .world
        .catalog
        .get(shooter)?
        .weapon
        .clone()
        .ok_or("the Hydralisk analogue strikes")?;
    let worm_arch = field.worm_arch()?;
    let (bonus, regen) = (
        worm_arch.foundation.constructing_armor_bonus,
        worm_arch.hp_regen_per_tick,
    );
    assert!(
        bonus > SimScalar::ZERO,
        "the row authors an emergence bonus"
    );
    let full = field.world.entities[&worm].hp;
    let plain = calculate_hit_damage(&weapon, worm_arch, SimScalar::ZERO, full).life_damage;
    let emerging = (plain - bonus).max(SimScalar::HALF);
    assert!(emerging < plain, "the bonus mitigates");

    // The owner's scout would chase the raider off; the raider's own sight serves from now on.
    field
        .world
        .entities
        .get_mut(&field.scout)
        .ok_or("scout")?
        .hp = SimScalar::ZERO;
    let raider = field.world.spawn_unit(shooter, FOE, at(40.5, 46.0))?;
    strike(&mut field, raider, worm)?;
    let drops = hits(&mut field, worm, 150)?;
    assert!(drops.len() >= 3, "the emerging Worm is struck: {drops:?}");
    assert!(
        drops.iter().all(|drop| *drop == emerging),
        "every strike is mitigated by armour and bonus: {drops:?} vs {emerging:?}"
    );

    field.emerge(worm)?;
    // Healed to half its life, so the raider's strikes through the emergence leave it standing
    // and regeneration never reaches the cap.
    field.world.entities.get_mut(&worm).ok_or("the Worm")?.hp = full / 2;
    let drops = hits(&mut field, worm, 150)?;
    assert!(drops.len() >= 3, "the emerged Worm is struck: {drops:?}");
    assert!(
        drops.iter().all(|drop| *drop == plain - regen),
        "once emerged, armour alone (less a tick's regeneration): {drops:?} vs {plain:?}"
    );

    // A second Worm, worn down to one strike, dies before it emerges.
    field.world.entities.get_mut(&raider).ok_or("raider")?.hp = SimScalar::ZERO;
    field.step(Vec::new())?;
    field.idle(u32::from(field.cooldown()))?;
    let before = field.worms().len();
    let ling = field.swarm("Zergling")?;
    let spotter = field
        .world
        .spawn_unit(ling, ME, at(SCOUT.0, SCOUT.1 - 10.0))?;
    field.step(Vec::new())?;
    field.command(ME, &[field.network], field.summon_at((SITE.0, SITE.1 - 10)))?;
    let doomed = *field.worms().get(before).ok_or("a second Worm")?;
    field.world.entities.get_mut(&spotter).ok_or("spotter")?.hp = SimScalar::ZERO;
    field.world.entities.get_mut(&doomed).ok_or("doomed")?.hp = emerging;
    let killer = field.world.spawn_unit(shooter, FOE, at(40.5, 23.0))?;
    strike(&mut field, killer, doomed)?;
    for _ in 0..200 {
        if !field
            .world
            .entities
            .get(&doomed)
            .is_some_and(sim_core::Entity::is_alive)
        {
            return Ok(());
        }
        assert!(!field.world.entities[&doomed].is_completed);
        field.step(Vec::new())?;
    }
    Err("the struck foundation did not die".into())
}

/// P-13: the completion lists one alert at the Worm's centre in the enemy's view on that tick
/// only; the owner's view lists none; the enemy is shown nothing of the Worm.
#[test]
fn the_emergence_alerts_the_enemy_only() -> TestResult {
    let mut field = Field::new()?;
    let (worm, _) = field.lay()?;
    let mut completed = None;
    for _ in 0..PATIENCE {
        field.step(Vec::new())?;
        let (mine, theirs) = (field.view(ME), field.view(FOE));
        assert!(mine.structure_alerts.is_empty(), "the owner gets no alert");
        if field.world.entities[&worm].is_completed {
            assert_eq!(theirs.structure_alerts.len(), 1, "one alert on the tick");
            let alert = theirs.structure_alerts[0];
            assert_eq!(alert.unit_type, field.worm_kind);
            assert_eq!(
                alert.position,
                field.world.entities[&worm].position.to_f32_array()
            );
            // The per-tick record a client collects (WP4) is the same alert, with its owner,
            // and the shared rule lets it reach the enemy only.
            let raised: Vec<_> = field.world.raised_structure_alerts().collect();
            assert_eq!(raised, [(ME, alert)]);
            assert!(SimWorld::structure_alert_reaches(ME, FOE));
            assert!(!SimWorld::structure_alert_reaches(ME, ME));
            completed = Some(field.world.current_tick);
            break;
        }
        assert!(
            theirs.structure_alerts.is_empty(),
            "no alert before it emerges"
        );
    }
    completed.ok_or("the Worm emerged")?;
    assert!(!field.sees_as(FOE, SITE), "the alert grants no vision");
    field.step(Vec::new())?;
    assert!(
        field.view(FOE).structure_alerts.is_empty(),
        "the alert lasts one tick"
    );
    assert_eq!(field.world.raised_structure_alerts().count(), 0);
    Ok(())
}

/// WP4 (plan D-11, the summon's placement ghost): the preview of a summon site uses the cast's
/// own site rule. A seen site is accepted and its corner is the footprint centred on the
/// target's cell, where the cast then lays the Worm; a fogged one is refused `NotVisible` (the
/// Worm's row refuses `Fogged`); and the preview judges no money, as the card shows that.
#[test]
fn the_summon_preview_judges_the_casts_own_site() -> TestResult {
    let mut field = Field::new()?;
    let network_kind = field.world.entities[&field.network].unit_type_id;
    let AbilityEffectSpec::PlaceStructure(spec) = field.world.catalog.get(network_kind)?.abilities
        [usize::from(field.summon)]
    .effect
    .clone() else {
        return Err("the summon lays a structure".into());
    };
    let (half_w, half_h) = match field.worm_arch()?.shape {
        sim_types::ShapeKind::BuildingDome {
            footprint_w,
            footprint_h,
            ..
        } => (u32::from(footprint_w) / 2, u32::from(footprint_h) / 2),
        sim_types::ShapeKind::UnitSphere => return Err("the Worm has a footprint".into()),
    };
    let corner = (SITE.0 - half_w, SITE.1 - half_h);
    assert_eq!(
        field.world.placed_site_corner(&spec, centre(SITE)),
        Some(corner)
    );
    assert_eq!(
        field.world.preview_placed_site(ME, &spec, centre(SITE)),
        Ok(())
    );
    assert_eq!(
        field.world.preview_placed_site(ME, &spec, centre(FOGGED)),
        Err(SiteRefusal::NotVisible)
    );
    assert_eq!(
        field
            .world
            .preview_placed_site(PlayerId(99), &spec, centre(SITE)),
        Err(SiteRefusal::InvalidRequest)
    );
    // Off the map there is no site to stand a ghost on.
    let outside = at(f64::from(SIDE) - 0.5, f64::from(SIDE) - 0.5);
    assert_eq!(field.world.placed_site_corner(&spec, outside), None);
    // A purse too small for the Worm leaves the site legal: the card judges the price.
    field.world.player_resources[PlayerSlot::ALL[0]].minerals = 0;
    assert_eq!(
        field.world.preview_placed_site(ME, &spec, centre(SITE)),
        Ok(())
    );
    field.world.player_resources[PlayerSlot::ALL[0]].minerals = 5_000;
    // The cast lays the Worm where the preview stood its ghost.
    let (worm, _) = field.lay()?;
    let laid = field.world.entities[&worm].position;
    assert_eq!(laid, centre(SITE));
    Ok(())
}

/// P-14: an exit with a rally sends each unit it sets down along the route, as a unit it
/// produced; an exit without one leaves it idle.
#[test]
fn a_set_down_unit_follows_the_exits_rally() -> TestResult {
    let mut field = Field::new()?;
    let ling = field.swarm("Zergling")?;
    let network = field.network;
    let lings = (0..2)
        .map(|index| {
            field
                .world
                .spawn_unit(ling, ME, at(9.5 + f64::from(index), 18.0))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let board = |field: &mut Field| -> TestResult {
        field.command(ME, &lings, UnitOrder::Load { carrier: network })?;
        for _ in 0..PATIENCE {
            if lings
                .iter()
                .all(|unit| field.world.entities[unit].transport_carrier().is_some())
            {
                return Ok(());
            }
            field.step(Vec::new())?;
        }
        Err("the units did not board".into())
    };
    let set_down = |field: &mut Field| -> TestResult {
        field.command(ME, &[network], UnitOrder::UnloadAll)?;
        for _ in 0..PATIENCE {
            if lings
                .iter()
                .all(|unit| field.world.entities[unit].transport_carrier().is_none())
            {
                return Ok(());
            }
            field.step(Vec::new())?;
        }
        Err("the units were not set down".into())
    };

    board(&mut field)?;
    set_down(&mut field)?;
    for unit in &lings {
        assert!(
            field.world.entities[unit].order_queue.is_empty(),
            "no rally: the unit stays idle"
        );
    }

    let rally = at(20.5, 30.5);
    field.command(
        ME,
        &[network],
        UnitOrder::SetRally {
            target: RallyTarget::Point(rally),
            slot: None,
        },
    )?;
    board(&mut field)?;
    set_down(&mut field)?;
    for unit in &lings {
        let front = field.world.entities[unit].order_queue.front().cloned();
        assert_eq!(
            front,
            Some(UnitOrder::Move { target: rally }),
            "the set-down unit takes the rally"
        );
    }
    Ok(())
}

/// P-15: the Worm grows no creep while it emerges; once emerged its source covers the birth
/// mask, and in time the grown mask, around its anchor cell.
#[test]
fn the_emerged_worm_grows_its_creep() -> TestResult {
    let mut field = Field::new()?;
    let (worm, _) = field.lay()?;
    let source = field
        .worm_arch()?
        .capabilities
        .creep_source
        .clone()
        .ok_or("the Worm is a creep source")?;
    let rules = field.world.catalog.creep_rules();
    let rule = rules
        .source(rules.source_id(&source).ok_or("the source's rule")?)
        .ok_or("the rule")?
        .clone();
    assert!(rule.build.is_none(), "no creep while it emerges");
    let covered = |field: &Field, mask: &sim_core::catalog::CreepMask| {
        mask.cells().iter().all(|&(dx, dy)| {
            let x = i64::from(SITE.0) + i64::from(dx);
            let y = i64::from(SITE.1) + i64::from(dy);
            match (u32::try_from(x), u32::try_from(y)) {
                (Ok(x), Ok(y)) => field.world.creep().field().has_creep(x, y),
                _ => true,
            }
        })
    };
    field.idle(10)?;
    assert!(!field.world.creep().field().has_creep(SITE.0, SITE.1));
    field.emerge(worm)?;
    field.step(Vec::new())?;
    assert_eq!(
        field
            .world
            .creep()
            .source_of(worm)
            .map(sim_core::creep::CreepSourceState::anchor),
        Some(SITE)
    );
    assert!(covered(&field, &rule.birth), "the birth mask at once");
    for _ in 0..200 {
        if covered(&field, &rule.grown) {
            return Ok(());
        }
        field.idle(50)?;
    }
    assert!(covered(&field, &rule.grown), "the grown mask in time");
    Ok(())
}

/// Plan `2026-12-11-melee-reach-to-small-structures` (B-348, WP2): the Swarm's melee Zergling
/// analogue, ordered at the emerging Worm from beyond its cells, walks to the Worm's contact
/// point and strikes it while it emerges, through its armour and its emergence bonus.
#[test]
fn a_melee_attacker_strikes_the_emerging_worm() -> TestResult {
    let mut field = Field::new()?;
    let (worm, _) = field.lay()?;
    let biter = field.swarm("Zergling")?;
    let weapon = field
        .world
        .catalog
        .get(biter)?
        .weapon
        .clone()
        .ok_or("the Zergling analogue strikes")?;
    assert!(weapon.melee, "the Zergling analogue's weapon is melee");
    let worm_arch = field.worm_arch()?;
    let bonus = worm_arch.foundation.constructing_armor_bonus;
    let full = field.world.entities[&worm].hp;
    let plain = calculate_hit_damage(&weapon, worm_arch, SimScalar::ZERO, full).life_damage;
    let emerging = (plain - bonus).max(SimScalar::HALF);
    field
        .world
        .entities
        .get_mut(&field.scout)
        .ok_or("scout")?
        .hp = SimScalar::ZERO;
    let raider = field.world.spawn_unit(biter, FOE, at(40.5, 46.0))?;
    strike(&mut field, raider, worm)?;
    let drops = hits(&mut field, worm, 150)?;
    assert!(
        !field.world.entities[&worm].is_completed,
        "struck while it emerges"
    );
    assert!(drops.len() >= 3, "the emerging Worm is bitten: {drops:?}");
    assert!(
        drops.iter().all(|drop| *drop == emerging),
        "every bite is mitigated by armour and bonus: {drops:?} vs {emerging:?}"
    );
    Ok(())
}

/// P-11, P-12 under rotation `rotation`: a Worm summoned, struck while it emerges and emerged;
/// the final checksum.
fn summoned_and_struck(rotation: u32) -> Result<u64, Box<dyn Error>> {
    let mut field = Field::rotated(rotation)?;
    let (worm, _) = field.lay()?;
    field
        .world
        .entities
        .get_mut(&field.scout)
        .ok_or("scout")?
        .hp = SimScalar::ZERO;
    let shooter = field.swarm("Hydralisk")?;
    let raider = field.world.spawn_unit(shooter, FOE, at(40.5, 46.0))?;
    strike(&mut field, raider, worm)?;
    field.emerge(worm)?;
    field.idle(20)?;
    Ok(field.world.compute_checksum())
}

/// P-22: the summon and emergence give one checksum under the movement order rotations 0, 1
/// and 7.
#[test]
fn the_summon_is_independent_of_the_movement_order() -> TestResult {
    let sums = [0, 1, 7]
        .into_iter()
        .map(summoned_and_struck)
        .collect::<Result<Vec<_>, _>>()?;
    assert!(sums.windows(2).all(|pair| pair[0] == pair[1]), "{sums:x?}");
    Ok(())
}
