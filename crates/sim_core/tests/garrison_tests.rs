//! Garrisons: passengers that fire out of a structure carrier, the Bunker analogue (plan
//! `2026-12-09-bunker-garrison`, §7 P-1, P-3, P-4, P-6, P-7, P-9 to P-12; B-309 F-A1, B-335).
//!
//! # Responsibility
//! Proves, through `PlayerCommand` and the public transport API on the shipped catalogs, that a
//! structure whose transport spec carries a [`sim_types::GarrisonSpec`] behaves as 5.0.14's
//! `BunkerTransport` with `BunkerWeaponRangeBonus`:
//! - it admits its owner's biological units of its faction, up to its slots, and Neosteel
//!   Armor's analogue adds two (P-1); the card's Load on a passenger sends it walking in, and it
//!   boards at `Range 0` (D-7, S-B3);
//! - a passenger aboard reaches a target whose edge lies within its weapon's range plus the
//!   bonus of the Bunker's edge, and not one fixed-point step beyond (P-3, Amendment 1 A1.1);
//! - it fires from the Bunker's centre as the same unit holding there would (P-4);
//! - it never moves and drops an automatic attack it cannot reach (P-6);
//! - a melee weapon does not fire from inside (P-7);
//! - death and Unload All set every passenger down at once, caches cleared, with a swing in
//!   wind-up ended (P-9);
//! - a struck unit answers the Bunker, not the hidden passenger (P-10);
//! - a burst's follow-up bound grows by the bonus (P-11);
//! - a passenger set down by a Bunker with a rally walks to the rally, and one set down by a
//!   Bunker without one stays (plan `2026-12-12-sc2-mechanic-gaps` P-5, D-2, B-337).
//!
//! # How it fits
//! `structure_transport_tests` covers the Command Center analogue's transport, `garrison` unit
//! tests in `transport/tests.rs` the cache invariant (P-13). Rows are found by their
//! `sc2_inspiration` / `sc2_analogue`, never by slug (charter §3.3); every count and range is
//! read back from the catalog.
//!
//! # Invariants
//! No step raises a diagnostic, and every scenario that steps gives one checksum under the
//! movement order rotations 0, 1 and 7 (P-12).

use sim_core::economy::{GameCommandError, GameCommandReceipt};
use sim_core::entity::WeaponPhase;
use sim_core::{SimWorld, UnitArchetype};
use sim_map::{CliffLevel, GameMap, MapCell};
use sim_types::{
    AttackOrigin, EntityId, PlayerCommand, PlayerId, PlayerSlot, RallyTarget, SimScalar, SimVec2,
    Tick, TickBundle, TransportSpec, UnitOrder, UnitTypeId,
};
use std::error::Error;

type TestResult = Result<(), Box<dyn Error>>;
type Outcome = Result<GameCommandReceipt, GameCommandError>;

const ME: PlayerId = PlayerId(0);
const FOE: PlayerId = PlayerId(1);
const SIDE: u32 = 64;
/// The Bunker's cell: its 3×3 footprint covers cells 30 to 32, centre (31.5, 31.5).
const BUNKER_CELL: u32 = 30;
/// The Bunker's centre, world units.
const CENTRE: f64 = 31.5;
/// The movement order rotations every stepping scenario is replayed under (P-12).
const ROTATIONS: [u32; 3] = [0, 1, 7];

/// The analogue's short name: the `sc2_analogue` up to its parenthesis.
fn analogue(archetype: &UnitArchetype) -> &str {
    archetype
        .sc2_analogue()
        .and_then(|analogue| analogue.split(" (").next())
        .unwrap_or_default()
}

fn at(x: f64, y: f64) -> SimVec2 {
    SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(y))
}

/// A flat world with the shipped catalogs, two rich players and the owner's completed Bunker.
struct Post {
    world: SimWorld,
    bunker: EntityId,
}

impl Post {
    fn new(rotation: u32) -> Result<Self, Box<dyn Error>> {
        Self::on(
            GameMap::new(SIDE, SIDE, MapCell::default_ground(CliffLevel(0)))?,
            rotation,
        )
    }

    /// The post on `map`, which must leave the Bunker's footprint buildable.
    fn on(map: GameMap, rotation: u32) -> Result<Self, Box<dyn Error>> {
        let catalogs = sim_fixtures::shipped_catalogs();
        let mut world = SimWorld::with_catalogs(map, 43, catalogs.units, catalogs.upgrades)?;
        world.set_movement_order_rotation(rotation);
        for slot in PlayerSlot::ALL.into_iter().take(2) {
            let resources = &mut world.player_resources[slot];
            resources.minerals = 5_000;
            resources.gas = 5_000;
        }
        let kind = Self::id_in(&world, "Bunker")?;
        let bunker = world.spawn_structure(kind, ME, BUNKER_CELL, BUNKER_CELL)?;
        Ok(Self { world, bunker })
    }

    fn id_in(world: &SimWorld, name: &str) -> Result<UnitTypeId, Box<dyn Error>> {
        Ok(world
            .catalog
            .archetypes()
            .find(|archetype| analogue(archetype) == name)
            .ok_or_else(|| format!("an archetype with the analogue {name}"))?
            .unit_type_id)
    }

    fn id(&self, name: &str) -> Result<UnitTypeId, Box<dyn Error>> {
        Self::id_in(&self.world, name)
    }

    fn arch(&self, name: &str) -> Result<&UnitArchetype, Box<dyn Error>> {
        Ok(self.world.catalog.get(self.id(name)?)?)
    }

    /// The Bunker's spec, as the catalog authors it.
    fn spec(&self) -> Result<TransportSpec, Box<dyn Error>> {
        let kind = self.world.entities[&self.bunker].unit_type_id;
        Ok(self
            .world
            .catalog
            .get(kind)?
            .capabilities
            .transport
            .clone()
            .ok_or("the Bunker carries")?)
    }

    /// The Bunker's capacity in its owner's view (`CarrierView::capacity`), as its owner's
    /// upgrades make it.
    fn capacity(&self) -> Option<u32> {
        let mut view = sim_types::PlayerView::default();
        self.world.write_player_view(ME, &mut view);
        view.carriers
            .iter()
            .find(|seen| seen.entity == self.bunker)
            .map(|seen| seen.capacity)
    }

    fn unit(
        &mut self,
        name: &str,
        owner: PlayerId,
        x: f64,
        y: f64,
    ) -> Result<EntityId, Box<dyn Error>> {
        let kind = self.id(name)?;
        Ok(self.world.spawn_unit(kind, owner, at(x, y))?)
    }

    /// A unit of `name` loaded straight into the Bunker through the transport API.
    fn garrisoned(&mut self, name: &str) -> Result<EntityId, Box<dyn Error>> {
        let unit = self.unit(name, ME, CENTRE, CENTRE - 4.0)?;
        self.world
            .try_load_unit_into_transport(unit, self.bunker)
            .map_err(|error| format!("{name} boards: {error}"))?;
        Ok(unit)
    }

    fn step(&mut self, commands: Vec<PlayerCommand>) -> Result<Option<Outcome>, Box<dyn Error>> {
        self.world.step(&TickBundle {
            tick: Tick(self.world.current_tick + 1),
            commands,
            state_checksum: None,
        });
        self.world.validate_transport_links()?;
        assert_eq!(self.world.diagnostics(), [], "no diagnostic");
        Ok(self
            .world
            .game_command_outcomes()
            .last()
            .map(|outcome| outcome.result.clone()))
    }

    fn idle(&mut self, updates: u32) -> TestResult {
        for _ in 0..updates {
            self.step(Vec::new())?;
        }
        Ok(())
    }

    fn order(
        &mut self,
        player: PlayerId,
        entities: &[EntityId],
        order: UnitOrder,
    ) -> Result<Outcome, Box<dyn Error>> {
        self.step(vec![PlayerCommand {
            player_id: player,
            entities: entities.to_vec(),
            order,
            queue: false,
        }])?
        .ok_or_else(|| "an outcome".into())
    }

    fn aboard(&self) -> Vec<EntityId> {
        self.world
            .entities
            .values()
            .filter(|entity| entity.transport_carrier() == Some(self.bunker))
            .map(|entity| entity.id)
            .collect()
    }

    fn front(&self, id: EntityId) -> Option<UnitOrder> {
        self.world.entities[&id].order_queue.front().cloned()
    }

    /// The reach of a garrisoned `name` against a target of `target`, centre to centre: its
    /// ground weapon's range, the garrison's bonus, the Bunker's radius and the target's
    /// (Amendment 1, A1.1).
    fn garrison_reach(&self, name: &str, target: &str) -> Result<SimScalar, Box<dyn Error>> {
        let weapon = self
            .arch(name)?
            .weapon_against(sim_types::MoverType::Ground, None)
            .ok_or("a ground weapon")?;
        let bonus = self
            .spec()?
            .garrison
            .ok_or("a garrison")?
            .weapon_range_bonus;
        let bunker_kind = self.world.entities[&self.bunker].unit_type_id;
        Ok(weapon.max_range
            + bonus
            + self.world.catalog.get(bunker_kind)?.collision_radius
            + self.arch(target)?.collision_radius)
    }
}

/// Runs `scenario` under every rotation and checks it gives one checksum (P-12).
fn under_rotations(scenario: impl Fn(u32) -> Result<u64, Box<dyn Error>>) -> TestResult {
    let sums = ROTATIONS
        .iter()
        .map(|&rotation| scenario(rotation))
        .collect::<Result<Vec<_>, _>>()?;
    assert!(
        sums.windows(2).all(|pair| pair[0] == pair[1]),
        "one checksum under rotations {ROTATIONS:?}: {sums:x?}"
    );
    Ok(())
}

/// P-15 (in part) and D-1: the Bunker's spec is 5.0.14's `BunkerTransport` (G1, G3, G5).
#[test]
fn the_bunker_row_is_the_bunker_transport() -> TestResult {
    let post = Post::new(0)?;
    let spec = post.spec()?;
    assert_eq!(
        (spec.cargo_space, spec.max_cargo_count, spec.max_cargo_size),
        (4, 4, 2),
        "G1"
    );
    assert_eq!(spec.load_range, SimScalar::ZERO, "Range 0");
    assert_eq!(spec.unload_period_ticks, 0, "no UnloadPeriod");
    assert!(!spec.cargo_death && spec.smart_load && spec.load_all_radius.is_none());
    assert!(spec.passenger_types.is_empty());
    let bunker = &post.world.entities[&post.bunker];
    let faction = post.world.catalog.get(bunker.unit_type_id)?.faction;
    assert_eq!(&*spec.passenger_factions, [faction], "RequiresTerran");
    assert_eq!(
        spec.passenger_attributes,
        sim_types::AttributeFlags::BIOLOGICAL
    );
    let garrison = spec.garrison.ok_or("a garrison")?;
    assert_eq!(
        garrison.weapon_range_bonus,
        SimScalar::ONE,
        "G3 WeaponRange 1"
    );
    assert!(!garrison.melee_weapons_fire, "G3 WeaponDisableArray");
    assert!(garrison.redirect_attack && garrison.redirect_stop && garrison.redirect_stim);
    Ok(())
}

/// P-1: the five analogues of rule 1 board; a mechanical unit, another faction's, an enemy's
/// and an incomplete Bunker are refused with their typed errors; a fifth slot is refused
/// `CarrierFull`; Neosteel Armor's analogue gives six slots and six places.
#[test]
fn admission_follows_faction_attributes_and_room() -> TestResult {
    let mut post = Post::new(0)?;
    let bunker = post.bunker;
    for name in ["SCV", "Marine", "Marauder", "Reaper", "Ghost"] {
        let mut fresh = Post::new(0)?;
        let unit = fresh.unit(name, ME, CENTRE, CENTRE - 4.0)?;
        let carrier = fresh.bunker;
        assert_eq!(
            fresh.order(ME, &[unit], UnitOrder::Load { carrier })?,
            Ok(GameCommandReceipt::Accepted { recipients: 1 }),
            "{name} admitted"
        );
    }
    let mechanical = post.unit("Hellion", ME, CENTRE, CENTRE - 4.0)?;
    let alien = post.unit("Zealot", ME, CENTRE - 4.0, CENTRE)?;
    let enemy = post.unit("Marine", FOE, CENTRE + 4.0, CENTRE)?;
    for unit in [mechanical, alien] {
        assert_eq!(
            post.order(ME, &[unit], UnitOrder::Load { carrier: bunker })?,
            Err(GameCommandError::PassengerNotAccepted {
                carrier: bunker,
                passenger: unit,
            })
        );
    }
    assert!(post
        .order(FOE, &[enemy], UnitOrder::Load { carrier: bunker })?
        .is_err());
    // Four slots: a Marauder and a Ghost analogue (two each) fill it; a Marine is refused.
    for name in ["Marauder", "Ghost"] {
        post.garrisoned(name)?;
    }
    let marine = post.unit("Marine", ME, CENTRE, CENTRE + 4.0)?;
    assert_eq!(
        post.order(ME, &[marine], UnitOrder::Load { carrier: bunker })?,
        Err(GameCommandError::CarrierFull {
            carrier: bunker,
            free: 0,
            needed: 1,
        })
    );
    // An incomplete Bunker admits nobody.
    let mut site = Post::new(0)?;
    site.world
        .entities
        .get_mut(&site.bunker)
        .ok_or("the Bunker")?
        .is_completed = false;
    let unit = site.unit("Marine", ME, CENTRE, CENTRE - 4.0)?;
    let carrier = site.bunker;
    assert!(site
        .order(ME, &[unit], UnitOrder::Load { carrier })?
        .is_err());
    // Neosteel Armor: six slots and six places for its owner (G11).
    let mut armoured = Post::new(0)?;
    assert_eq!(armoured.capacity(), Some(4));
    let slug = armoured
        .world
        .upgrade_catalog
        .upgrades()
        .find(|upgrade| upgrade.display_name == "Neosteel Armor")
        .ok_or("the Neosteel Armor analogue")?
        .slug
        .clone();
    armoured.world.research_upgrade(ME, &slug)?;
    assert_eq!(armoured.capacity(), Some(6), "G11");
    let marines: Vec<EntityId> = (0..6)
        .map(|index| armoured.unit("Marine", ME, CENTRE - 2.5 + f64::from(index), CENTRE - 4.0))
        .collect::<Result<_, _>>()?;
    let carrier = armoured.bunker;
    assert_eq!(
        armoured.order(ME, &marines, UnitOrder::Load { carrier })?,
        Ok(GameCommandReceipt::Accepted { recipients: 6 })
    );
    armoured.idle(300)?;
    assert_eq!(armoured.aboard().len(), 6, "six aboard");
    Ok(())
}

/// D-7, B-335 and S-B3: the Bunker's targeted Load on its owner's unit sends the unit walking
/// in, and it boards by touching the chamfered footprint at `Range 0`.
#[test]
fn the_cards_load_sends_the_passenger_walking_in() -> TestResult {
    under_rotations(|rotation| {
        let mut post = Post::new(rotation)?;
        let marine = post.unit("Marine", ME, CENTRE + 6.0, CENTRE + 6.0)?;
        let bunker = post.bunker;
        assert_eq!(
            post.order(ME, &[bunker], UnitOrder::LoadUnit { passenger: marine })?,
            Ok(GameCommandReceipt::Accepted { recipients: 1 })
        );
        assert_eq!(
            post.front(marine),
            Some(UnitOrder::Load { carrier: bunker })
        );
        assert_eq!(post.front(bunker), None, "the Bunker does not move");
        for _ in 0..200 {
            if !post.aboard().is_empty() {
                break;
            }
            post.step(Vec::new())?;
        }
        assert_eq!(post.aboard(), [marine], "walked in and boarded at Range 0");
        let entity = &post.world.entities[&marine];
        assert_eq!(
            entity.position,
            at(CENTRE, CENTRE),
            "set at the centre (D-3)"
        );
        assert!(entity.fires_from_cargo());
        Ok(post.world.compute_checksum())
    })
}

/// P-3 (Amendment 1 A1.1): a garrisoned Marine analogue engages a held enemy whose centre lies
/// exactly its range + 1 + the Bunker's radius + the enemy's from the Bunker's centre, and not
/// one fixed-point step beyond; the same unit outside, at the same centre, does not reach the
/// first.
#[test]
fn reach_is_measured_from_the_bunkers_edge() -> TestResult {
    under_rotations(|rotation| {
        let reach = Post::new(rotation)?.garrison_reach("Marine", "Zergling")?;
        let mut sums = 0u64;
        for (beyond, engaged) in [(SimScalar::ZERO, true), (SimScalar::EPSILON, false)] {
            let mut post = Post::new(rotation)?;
            let marine = post.garrisoned("Marine")?;
            let kind = post.id("Zergling")?;
            let x = SimScalar::from_num(CENTRE) + reach + beyond;
            let foe =
                post.world
                    .spawn_unit(kind, FOE, SimVec2::new(x, SimScalar::from_num(CENTRE)))?;
            post.world
                .entities
                .get_mut(&foe)
                .ok_or("the foe")?
                .order_queue
                .push_back(UnitOrder::HoldPosition);
            post.step(Vec::new())?;
            let attacking = post.front(marine)
                == Some(UnitOrder::AttackTarget {
                    target: foe,
                    origin: AttackOrigin::Acquired,
                });
            assert_eq!(attacking, engaged, "beyond by {beyond}");
            sums = sums.wrapping_add(post.world.compute_checksum());
        }
        Ok(sums)
    })?;
    // Outside, on its own feet at the Bunker's centre (no Bunker), the edge target is beyond
    // its plain reach by the bonus and the radii's difference.
    let mut open = Post::new(0)?;
    let reach = open.garrison_reach("Marine", "Zergling")?;
    let bunker = open.bunker;
    open.world.entities.get_mut(&bunker).ok_or("the Bunker")?.hp = SimScalar::ZERO;
    open.step(Vec::new())?;
    let marine = open.unit("Marine", ME, CENTRE, CENTRE)?;
    let kind = open.id("Zergling")?;
    let x = SimScalar::from_num(CENTRE) + reach;
    let foe = open
        .world
        .spawn_unit(kind, FOE, SimVec2::new(x, SimScalar::from_num(CENTRE)))?;
    for id in [marine, foe] {
        open.world
            .entities
            .get_mut(&id)
            .ok_or("a unit")?
            .order_queue
            .push_back(UnitOrder::HoldPosition);
    }
    open.step(Vec::new())?;
    assert_ne!(
        open.world.entities[&marine].current_target,
        Some(foe),
        "the plain unit does not reach the edge target"
    );
    Ok(())
}

/// Damage dealt to an enemy Supply Depot analogue two cells east of the Bunker over 200 ticks by
/// one Marine analogue: garrisoned, or (`garrison` false) holding at the Bunker's centre with no
/// Bunker.
fn depot_damage(garrison: bool, rotation: u32) -> Result<(SimScalar, u64), Box<dyn Error>> {
    let mut post = Post::new(rotation)?;
    let marine = if garrison {
        post.garrisoned("Marine")?
    } else {
        let bunker = post.bunker;
        post.world.entities.get_mut(&bunker).ok_or("the Bunker")?.hp = SimScalar::ZERO;
        post.step(Vec::new())?;
        let marine = post.unit("Marine", ME, CENTRE, CENTRE)?;
        post.world
            .entities
            .get_mut(&marine)
            .ok_or("the Marine")?
            .order_queue
            .push_back(UnitOrder::HoldPosition);
        marine
    };
    let depot_kind = post.id("Supply Depot")?;
    // Its 2×2 footprint at cells 35–36: centre (36, 32), 4.5 from the Bunker's centre.
    let depot = post.world.spawn_structure(depot_kind, FOE, 35, 31)?;
    let start = post.world.entities[&depot].hp + post.world.entities[&depot].shields;
    post.idle(200)?;
    let end = post.world.entities[&depot].hp + post.world.entities[&depot].shields;
    assert_eq!(
        post.world.entities[&marine].position,
        at(CENTRE, CENTRE),
        "never moved"
    );
    Ok((start - end, post.world.compute_checksum()))
}

/// P-4 and P-6 (position): a garrisoned passenger deals, from its first swing (the facing turn
/// included), exactly the damage the same unit holding at the Bunker's centre deals, and never
/// leaves the centre.
#[test]
fn a_garrisoned_passenger_fires_as_it_would_holding_at_the_centre() -> TestResult {
    under_rotations(|rotation| {
        let (inside, sum) = depot_damage(true, rotation)?;
        let (outside, _) = depot_damage(false, rotation)?;
        assert!(inside > SimScalar::ZERO, "it fires out");
        assert_eq!(inside, outside, "the same swings");
        Ok(sum)
    })
}

/// P-6: an automatic attack on an enemy that leaves reach is dropped at the next acquisition;
/// the passenger stays at the centre.
#[test]
fn an_unreachable_automatic_attack_is_dropped() -> TestResult {
    under_rotations(|rotation| {
        let mut post = Post::new(rotation)?;
        let marine = post.garrisoned("Marine")?;
        let foe = post.unit("Zergling", FOE, CENTRE + 5.0, CENTRE)?;
        post.world
            .entities
            .get_mut(&foe)
            .ok_or("the foe")?
            .order_queue
            .push_back(UnitOrder::HoldPosition);
        post.step(Vec::new())?;
        assert_eq!(
            post.front(marine),
            Some(UnitOrder::AttackTarget {
                target: foe,
                origin: AttackOrigin::Acquired,
            })
        );
        // The enemy is carried out of reach (still seen: the Bunker's sight is 10).
        post.world.entities.get_mut(&foe).ok_or("the foe")?.position = at(CENTRE + 9.5, CENTRE);
        post.step(Vec::new())?;
        assert_eq!(post.front(marine), None, "dropped, not chased");
        assert_eq!(post.world.entities[&marine].position, at(CENTRE, CENTRE));
        Ok(post.world.compute_checksum())
    })
}

/// P-7: the SCV analogue aboard never swings, with an enemy touching the Bunker.
#[test]
fn a_melee_weapon_does_not_fire_from_inside() -> TestResult {
    under_rotations(|rotation| {
        let mut post = Post::new(rotation)?;
        let worker = post.garrisoned("SCV")?;
        let foe = post.unit("Zergling", FOE, CENTRE + 2.3, CENTRE)?;
        let start = post.world.entities[&foe].hp;
        for _ in 0..100 {
            post.step(Vec::new())?;
            let entity = &post.world.entities[&worker];
            assert!(entity.current_target.is_none(), "no target");
            assert!(
                matches!(entity.weapon_phase, WeaponPhase::Ready),
                "no swing"
            );
        }
        assert_eq!(post.world.entities[&foe].hp, start, "unharmed");
        Ok(post.world.compute_checksum())
    })
}

/// P-9: a Bunker killed with four passengers sets all four down alive in its death tick,
/// caches cleared; Unload All sets all down in one tick and ends a swing in wind-up with no
/// cooldown charged, keeping a running cooldown.
#[test]
fn death_and_unload_set_every_passenger_down() -> TestResult {
    under_rotations(|rotation| {
        let mut post = Post::new(rotation)?;
        let four: Vec<_> = (0..4)
            .map(|_| post.garrisoned("Marine"))
            .collect::<Result<_, _>>()?;
        let bunker = post.bunker;
        post.world.entities.get_mut(&bunker).ok_or("the Bunker")?.hp = SimScalar::ZERO;
        post.step(Vec::new())?;
        for id in &four {
            let entity = &post.world.entities[id];
            assert!(
                entity.is_alive() && !entity.is_loaded_in_transport(),
                "{id:?} out"
            );
            assert_eq!(entity.garrison(), None, "{id:?} cache cleared");
            assert!(!entity.fires_from_cargo());
        }
        Ok(post.world.compute_checksum())
    })?;
    under_rotations(|rotation| {
        let mut post = Post::new(rotation)?;
        let swinging = post.garrisoned("Marine")?;
        let cooling = post.garrisoned("Marine")?;
        let foe = post.unit("Zergling", FOE, CENTRE + 9.0, CENTRE + 9.0)?;
        {
            let entity = post.world.entities.get_mut(&swinging).ok_or("a Marine")?;
            entity.weapon_phase = WeaponPhase::Windup {
                target_id: foe,
                remaining_ticks: 5,
            };
            entity.weapon_cooldown_remaining = 0;
        }
        post.world
            .entities
            .get_mut(&cooling)
            .ok_or("a Marine")?
            .weapon_cooldown_remaining = 9;
        let bunker = post.bunker;
        assert_eq!(
            post.order(ME, &[bunker], UnitOrder::UnloadAll)?,
            Ok(GameCommandReceipt::Accepted { recipients: 1 })
        );
        assert_eq!(post.aboard(), [], "everyone down on the order's tick");
        let swung = &post.world.entities[&swinging];
        assert!(
            matches!(swung.weapon_phase, WeaponPhase::Ready),
            "swing ended"
        );
        assert_eq!(swung.weapon_cooldown_remaining, 0, "no cooldown charged");
        assert!(
            post.world.entities[&cooling].weapon_cooldown_remaining > 0,
            "a running cooldown is kept"
        );
        for id in [swinging, cooling] {
            assert_eq!(post.world.entities[&id].garrison(), None);
        }
        Ok(post.world.compute_checksum())
    })
}

/// P-10: an enemy struck by a garrisoned passenger answers the Bunker: it attacks the Bunker,
/// never the hidden passenger.
#[test]
fn a_struck_enemy_answers_the_bunker() -> TestResult {
    under_rotations(|rotation| {
        let mut post = Post::new(rotation)?;
        let marine = post.garrisoned("Marine")?;
        let foe = post.unit("Zergling", FOE, CENTRE + 6.0, CENTRE)?;
        let start = post.world.entities[&foe].hp;
        for _ in 0..60 {
            post.step(Vec::new())?;
            if post.world.entities[&foe].hp < start {
                break;
            }
        }
        assert!(post.world.entities[&foe].hp < start, "struck");
        let bunker = post.bunker;
        let answer = post.world.entities[&foe].current_target;
        assert_eq!(answer, Some(bunker), "answers the Bunker");
        assert_ne!(answer, Some(marine));
        Ok(post.world.compute_checksum())
    })
}

/// Whether the Reaper analogue's second strike lands on a target carried to centre distance
/// 7.5 after the first: garrisoned, or (`garrison` false) holding at the centre with no Bunker.
fn second_strike_lands(garrison: bool) -> Result<bool, Box<dyn Error>> {
    let mut post = Post::new(0)?;
    let reaper = if garrison {
        post.garrisoned("Reaper")?
    } else {
        let bunker = post.bunker;
        post.world.entities.get_mut(&bunker).ok_or("the Bunker")?.hp = SimScalar::ZERO;
        post.step(Vec::new())?;
        let reaper = post.unit("Reaper", ME, CENTRE, CENTRE)?;
        post.world
            .entities
            .get_mut(&reaper)
            .ok_or("the Reaper")?
            .order_queue
            .push_back(UnitOrder::HoldPosition);
        reaper
    };
    let foe = post.unit("Zergling", FOE, CENTRE + 4.0, CENTRE)?;
    post.world
        .entities
        .get_mut(&foe)
        .ok_or("the foe")?
        .order_queue
        .push_back(UnitOrder::HoldPosition);
    for _ in 0..80 {
        post.step(Vec::new())?;
        if post.world.entities[&reaper].pending_strikes.is_some() {
            break;
        }
    }
    assert!(
        post.world.entities[&reaper].pending_strikes.is_some(),
        "the first strike landed"
    );
    post.world.entities.get_mut(&foe).ok_or("the foe")?.position = at(CENTRE + 7.5, CENTRE);
    let before = post.world.entities[&foe].hp;
    for _ in 0..4 {
        post.step(Vec::new())?;
    }
    Ok(post.world.entities[&foe].hp < before)
}

/// P-11 (G12): the Reaper analogue's follow-up bound, 7 outside, is 8 while garrisoned.
#[test]
fn the_follow_up_bound_grows_by_the_bonus() -> TestResult {
    assert!(second_strike_lands(true)?, "lands at 7.5 while garrisoned");
    assert!(!second_strike_lands(false)?, "lost at 7.5 outside");
    Ok(())
}

impl Post {
    /// Completes, for the Bunker's owner, the upgrade whose display name is `name`.
    fn research(&mut self, name: &str) -> TestResult {
        let slug = self
            .world
            .upgrade_catalog
            .upgrades()
            .find(|upgrade| upgrade.display_name == name)
            .ok_or_else(|| format!("the upgrade {name}"))?
            .slug
            .clone();
        self.world.research_upgrade(ME, &slug)?;
        Ok(())
    }

    /// A unit of `name` for `owner` at `(x, y)`, holding position.
    fn held(
        &mut self,
        name: &str,
        owner: PlayerId,
        x: f64,
        y: f64,
    ) -> Result<EntityId, Box<dyn Error>> {
        let unit = self.unit(name, owner, x, y)?;
        self.world
            .entities
            .get_mut(&unit)
            .ok_or("the unit")?
            .issue_order(UnitOrder::HoldPosition, false)?;
        Ok(unit)
    }

    /// Whether `id`'s front order is an explicit attack on `target`.
    fn attacks_explicitly(&self, id: EntityId, target: EntityId) -> bool {
        self.front(id)
            == Some(UnitOrder::AttackTarget {
                target,
                origin: AttackOrigin::Explicit,
            })
    }
}

fn attack(target: EntityId) -> UnitOrder {
    UnitOrder::AttackTarget {
        target,
        origin: AttackOrigin::Explicit,
    }
}

/// P-8 and D-6: Attack on the Bunker gives each armed passenger an explicit attack on the
/// target and leaves the SCV analogue, whose only weapon the garrison silences, alone; an
/// attack-move and an attack on the Bunker itself reach no passenger; Stop clears every
/// passenger's attack; an empty Bunker refuses with `NoCapablePassenger`.
#[test]
fn attack_and_stop_on_the_bunker_reach_its_passengers() -> TestResult {
    under_rotations(|rotation| {
        let mut post = Post::new(rotation)?;
        let bunker = post.bunker;
        post.held("Zergling", FOE, CENTRE + 5.0, CENTRE)?;
        let far_side = post.held("Zergling", FOE, CENTRE - 5.0, CENTRE)?;
        assert_eq!(
            post.order(ME, &[bunker], attack(far_side))?,
            Err(GameCommandError::NoCapablePassenger(bunker)),
            "nobody aboard"
        );
        let marines = [post.garrisoned("Marine")?, post.garrisoned("Marine")?];
        let worker = post.garrisoned("SCV")?;
        post.step(Vec::new())?;
        assert_eq!(
            post.order(ME, &[bunker], attack(far_side))?,
            Ok(GameCommandReceipt::Accepted { recipients: 2 })
        );
        for marine in marines {
            assert!(post.attacks_explicitly(marine, far_side), "{marine:?}");
        }
        assert!(
            !post.attacks_explicitly(worker, far_side),
            "the SCV takes none"
        );
        // An attack-move is no redirect: the Bunker takes it as any unarmed structure does.
        post.step(vec![PlayerCommand {
            player_id: ME,
            entities: vec![bunker],
            order: UnitOrder::AttackMove {
                target: at(CENTRE + 10.0, CENTRE),
            },
            queue: false,
        }])?;
        assert_eq!(
            post.order(ME, &[bunker], attack(bunker))?,
            Err(GameCommandError::NoCapablePassenger(bunker)),
            "the Bunker is no target of its own cargo"
        );
        for marine in marines {
            assert!(
                post.attacks_explicitly(marine, far_side),
                "kept: {marine:?}"
            );
        }
        assert_eq!(
            post.order(ME, &[bunker], UnitOrder::Stop)?,
            Ok(GameCommandReceipt::Accepted { recipients: 3 })
        );
        for marine in marines {
            assert!(
                !post.attacks_explicitly(marine, far_side),
                "stopped: {marine:?}"
            );
            assert_eq!(post.world.entities[&marine].position, at(CENTRE, CENTRE));
        }
        Ok(post.world.compute_checksum())
    })
}

/// P-6 (redirect): an attack the Bunker passes on a target out of the passengers' reach is
/// dropped at the next acquisition, and the passengers acquire for themselves (Q0201 U-13).
#[test]
fn a_redirected_attack_out_of_reach_is_dropped() -> TestResult {
    under_rotations(|rotation| {
        let mut post = Post::new(rotation)?;
        let bunker = post.bunker;
        let marine = post.garrisoned("Marine")?;
        let far = post.held("Zergling", FOE, CENTRE + 9.5, CENTRE)?;
        let near = post.held("Zergling", FOE, CENTRE, CENTRE + 5.0)?;
        assert_eq!(
            post.order(ME, &[bunker], attack(far))?,
            Ok(GameCommandReceipt::Accepted { recipients: 1 })
        );
        assert!(!post.attacks_explicitly(marine, far), "dropped");
        post.step(Vec::new())?;
        assert_eq!(
            post.front(marine),
            Some(UnitOrder::AttackTarget {
                target: near,
                origin: AttackOrigin::Acquired,
            })
        );
        assert_eq!(post.world.entities[&marine].position, at(CENTRE, CENTRE));
        Ok(post.world.compute_checksum())
    })
}

/// P-8 and Amendment 2, A2.3: Stim on the Bunker stims every passenger that has the researched
/// ability and costs each its life; it reaches none without the research, and none of the
/// passengers without the ability.
#[test]
fn stim_on_the_bunker_stims_its_passengers() -> TestResult {
    under_rotations(|rotation| {
        let mut post = Post::new(rotation)?;
        let bunker = post.bunker;
        let marine = post.garrisoned("Marine")?;
        let marauder = post.garrisoned("Marauder")?;
        let worker = post.garrisoned("SCV")?;
        assert_eq!(
            post.order(ME, &[bunker], UnitOrder::UseStim)?,
            Err(GameCommandError::NoCapablePassenger(bunker)),
            "no research"
        );
        post.research("Overclock Combat Stim")?;
        let life = |post: &Post, id: EntityId| post.world.entities[&id].hp;
        let before = [
            life(&post, marine),
            life(&post, marauder),
            life(&post, worker),
        ];
        assert_eq!(
            post.order(ME, &[bunker], UnitOrder::UseStim)?,
            Ok(GameCommandReceipt::Accepted { recipients: 2 })
        );
        for (index, id) in [marine, marauder].into_iter().enumerate() {
            let kind = post.world.entities[&id].unit_type_id;
            let cost = post
                .world
                .catalog
                .get(kind)?
                .overclock
                .ok_or("an overclock")?
                .hp_cost;
            assert_eq!(life(&post, id), before[index] - cost, "{id:?} paid");
            assert_eq!(post.world.entities[&id].active_buffs.len(), 1, "{id:?}");
        }
        assert_eq!(life(&post, worker), before[2], "the SCV has no stim");
        assert_eq!(
            post.world.entities[&worker].active_buffs.len(),
            0,
            "no buff"
        );
        Ok(post.world.compute_checksum())
    })
}

/// Amendment 1, A1.2 and A1.3: an enemy holding position between two of the owner's Bunkers,
/// the empty one nearer, picks the loaded one when its cargo can fire on it (a threat outranks
/// an unarmed structure of the same priority, the empty Bunker), and the nearer one when the
/// other is empty or holds only the SCV analogue, whose weapon the garrison silences.
#[test]
fn a_loaded_bunker_ranks_as_a_threat() -> TestResult {
    let chosen = |cargo: Option<&str>, rotation| -> Result<(bool, u64), Box<dyn Error>> {
        let mut post = Post::new(rotation)?;
        let kind = post.id("Bunker")?;
        let empty = post
            .world
            .spawn_structure(kind, ME, BUNKER_CELL + 6, BUNKER_CELL)?;
        if let Some(name) = cargo {
            post.garrisoned(name)?;
        }
        let foe = post.held("Marine", FOE, CENTRE + 4.0, CENTRE + 5.0)?;
        post.step(Vec::new())?;
        let target = post.world.entities[&foe].current_target;
        assert!(
            target == Some(post.bunker) || target == Some(empty),
            "{cargo:?}: a Bunker, {target:?}"
        );
        Ok((target == Some(post.bunker), post.world.compute_checksum()))
    };
    for (cargo, loaded_chosen) in [(Some("Marine"), true), (None, false), (Some("SCV"), false)] {
        under_rotations(|rotation| {
            let (picked, sum) = chosen(cargo, rotation)?;
            assert_eq!(picked, loaded_chosen, "{cargo:?}");
            Ok(sum)
        })?;
    }
    Ok(())
}

/// P-5: an enemy in range of a loaded Bunker never targets or strikes a passenger, and a
/// splash on the Bunker damages only the Bunker (the Baneling analogue bursting on it).
#[test]
fn passengers_are_neither_targeted_nor_splashed() -> TestResult {
    under_rotations(|rotation| {
        let mut post = Post::new(rotation)?;
        let marine = post.garrisoned("Marine")?;
        let shooter = post.held("Marine", FOE, CENTRE + 5.5, CENTRE)?;
        let life = post.world.entities[&marine].hp;
        for _ in 0..100 {
            post.step(Vec::new())?;
            let Some(foe) = post.world.entities.get(&shooter) else {
                break;
            };
            assert_ne!(foe.current_target, Some(marine));
            assert_ne!(foe.weapon_target, Some(marine));
        }
        assert_eq!(post.world.entities[&marine].hp, life, "never struck");
        Ok(post.world.compute_checksum())
    })?;
    under_rotations(|rotation| {
        let mut post = Post::new(rotation)?;
        let bunker = post.bunker;
        let worker = post.garrisoned("SCV")?;
        let burster = post.unit("Baneling", FOE, CENTRE + 4.0, CENTRE)?;
        let shell = post.world.entities[&bunker].hp;
        let life = post.world.entities[&worker].hp;
        post.step(vec![PlayerCommand {
            player_id: FOE,
            entities: vec![burster],
            order: attack(bunker),
            queue: false,
        }])?;
        for _ in 0..200 {
            if !post.world.entities.contains_key(&burster) {
                break;
            }
            post.step(Vec::new())?;
        }
        assert!(!post.world.entities.contains_key(&burster), "it burst");
        assert!(
            post.world.entities[&bunker].hp < shell,
            "the Bunker is struck"
        );
        assert_eq!(
            post.world.entities[&worker].hp, life,
            "the passenger is not"
        );
        Ok(post.world.compute_checksum())
    })
}

/// P-5 and D-8 (B-334): a Blinding Cloud over the Bunker gives every passenger the cloud's
/// status, through `EnumPassengers`; their ranged weapons fall to the floor and come back once
/// it expires.
#[test]
fn blinding_cloud_reaches_the_passengers() -> TestResult {
    under_rotations(|rotation| {
        let mut post = Post::new(rotation)?;
        let marines = [post.garrisoned("Marine")?, post.garrisoned("Marine")?];
        let caster = post.unit("Viper", FOE, CENTRE - 6.0, CENTRE - 6.0)?;
        post.world
            .entities
            .get_mut(&caster)
            .ok_or("the caster")?
            .energy = SimScalar::from_num(200);
        let index = post
            .world
            .catalog
            .get(post.id("Viper")?)?
            .abilities
            .iter()
            .position(|ability| ability.name == "Blinding Cloud")
            .ok_or("Blinding Cloud")?;
        let cast = post.world.execute_ability(
            caster,
            u8::try_from(index)?,
            Some(at(CENTRE, CENTRE)),
            None,
        );
        assert!(cast, "cast");
        let status = post
            .world
            .catalog
            .spells()
            .status_id("blinding_cloud")
            .ok_or("the cloud's unit status")?;
        let weapon = post
            .arch("Marine")?
            .weapon_against(sim_types::MoverType::Ground, None)
            .ok_or("a weapon")?
            .clone();
        let slug = post.arch("Marine")?.slug.clone();
        let bonus = post
            .spec()?
            .garrison
            .ok_or("a garrison")?
            .weapon_range_bonus;
        post.step(Vec::new())?;
        for marine in marines {
            assert!(
                post.world.effects().has_status(marine, status),
                "{marine:?}"
            );
            let range =
                post.world
                    .entity_weapon_range(&post.world.entities[&marine], &weapon, &slug);
            assert_eq!(
                range,
                SimScalar::ONE.saturating_div(SimScalar::from_num(10)),
                "floor"
            );
        }
        post.idle(200)?;
        for marine in marines {
            assert!(!post.world.effects().has_status(marine, status), "expired");
            let range =
                post.world
                    .entity_weapon_range(&post.world.entities[&marine], &weapon, &slug);
            assert_eq!(range, weapon.max_range + bonus, "restored");
        }
        Ok(post.world.compute_checksum())
    })
}

/// D-11 and P-16 (simulation side): a garrisoned passenger's shot starts on the Bunker's drawn
/// rim towards its target and names the Bunker as its attacker; its source stays the
/// passenger's weapon.
#[test]
fn a_garrison_shot_leaves_the_domes_rim() -> TestResult {
    let mut post = Post::new(0)?;
    let bunker = post.bunker;
    let marine = post.garrisoned("Marine")?;
    let foe = post.held("Zergling", FOE, CENTRE + 5.0, CENTRE)?;
    let drawn = post
        .world
        .catalog
        .get(post.world.entities[&bunker].unit_type_id)?
        .drawn_radius()
        .to_f32();
    let marine_type = post.world.entities[&marine].unit_type_id;
    for _ in 0..60 {
        let snapshot = post.world.step(&TickBundle {
            tick: Tick(post.world.current_tick + 1),
            commands: Vec::new(),
            state_checksum: None,
        });
        assert_eq!(post.world.diagnostics(), [], "no diagnostic");
        let tracer = snapshot.combat_events.iter().find_map(|event| match event {
            sim_types::snapshot::CombatEventVisual::HitscanTracer {
                from, ends, source, ..
            } => Some((*from, *ends, *source)),
            _ => None,
        });
        let Some((from, ends, source)) = tracer else {
            continue;
        };
        let ends = ends.ok_or("strike ends")?;
        assert_eq!(
            (ends.attacker, ends.target),
            (bunker, foe),
            "names the Bunker"
        );
        let centre = at(CENTRE, CENTRE).x.to_f32();
        assert!((from[0] - (centre + drawn)).abs() < 1e-3, "rim x: {from:?}");
        assert!((from[1] - centre).abs() < 1e-3, "rim y: {from:?}");
        assert_eq!(source.unit_type, marine_type, "the passenger's looks");
        return Ok(());
    }
    Err("no shot in 60 ticks".into())
}

/// D-11: a player struck from a Bunker it does not see keeps a snapshot of the Bunker, never of
/// the hidden passenger (the Bunker on high ground, the victim below the cliff).
#[test]
fn a_struck_player_sees_the_bunker_in_its_snapshot() -> TestResult {
    let mut map = GameMap::new(SIDE, SIDE, MapCell::default_ground(CliffLevel(0)))?;
    for y in 0..SIDE {
        for x in 28..SIDE {
            map.cell_mut(x, y)?.cliff_level = CliffLevel(1);
        }
    }
    let mut post = Post::on(map, 0)?;
    let bunker = post.bunker;
    let marine = post.garrisoned("Marine")?;
    let foe = post.held("Zergling", FOE, CENTRE - 6.5, CENTRE)?;
    let start = post.world.entities[&foe].hp;
    for _ in 0..60 {
        post.step(Vec::new())?;
        if post.world.entities[&foe].hp < start {
            let mut view = sim_types::PlayerView::default();
            post.world.write_player_view(FOE, &mut view);
            let images: Vec<_> = view.attack_snapshots.iter().map(|s| s.entity).collect();
            assert_eq!(images, [bunker], "the Bunker's image");
            assert!(!images.contains(&marine));
            return Ok(());
        }
    }
    Err("never struck".into())
}

/// P-5 (plan `2026-12-12-sc2-mechanic-gaps` D-2, B-337; 5.0.14 `Rally,Rally1` on the Bunker's
/// card): a passenger the Bunker sets down with no rally stays where it is set down; once the
/// Bunker has a rally, a passenger it sets down takes the rally as a produced unit does (plan
/// `2026-12-09-nydus-network` D-5).
#[test]
fn bunker_rally_sends_set_down_units() -> TestResult {
    under_rotations(|rotation| {
        let mut post = Post::new(rotation)?;
        let bunker = post.bunker;
        assert!(
            post.world
                .catalog
                .get(post.world.entities[&bunker].unit_type_id)?
                .rally
                .is_some(),
            "the Bunker row has a rally"
        );
        let first = post.garrisoned("Marine")?;
        assert_eq!(
            post.order(ME, &[bunker], UnitOrder::UnloadAll)?,
            Ok(GameCommandReceipt::Accepted { recipients: 1 })
        );
        assert_eq!(post.front(first), None, "no rally: the unit stays idle");

        let rally = at(12.5, 40.5);
        assert!(post
            .order(
                ME,
                &[bunker],
                UnitOrder::SetRally {
                    target: RallyTarget::Point(rally),
                    slot: None,
                },
            )?
            .is_ok());
        let second = post.garrisoned("Marine")?;
        assert_eq!(
            post.order(ME, &[bunker], UnitOrder::UnloadAll)?,
            Ok(GameCommandReceipt::Accepted { recipients: 1 })
        );
        assert_eq!(
            post.front(second),
            Some(UnitOrder::Move { target: rally }),
            "the set-down unit takes the rally"
        );
        let start = post.world.entities[&second].position;
        post.idle(40)?;
        let end = post.world.entities[&second].position;
        assert!(
            end.distance(rally) < start.distance(rally),
            "it walks towards the rally"
        );
        Ok(post.world.compute_checksum())
    })
}

/// A group too big for the Bunker fills it: the nearest walk in, ties by ascending id, and the
/// others keep the order they had.
#[test]
fn a_group_too_big_sends_the_nearest_and_leaves_the_rest() -> TestResult {
    under_rotations(|rotation| {
        let mut post = Post::new(rotation)?;
        let bunker = post.bunker;
        // Spawned farthest first, so ids run against distance. The first two stand at the same
        // distance, mirrored about the Bunker, behind three nearer ones: only the lower id fits.
        let mut far = Vec::new();
        for index in 0..10 {
            let x = CENTRE - 4.5 + f64::from(index);
            far.push(post.unit("Marine", ME, x, CENTRE - 12.0)?);
        }
        let mirrored = [
            post.unit("Marine", ME, CENTRE - 6.0, CENTRE)?,
            post.unit("Marine", ME, CENTRE + 6.0, CENTRE)?,
        ];
        let mut near = Vec::new();
        for y in [3.0, 4.0, 5.0] {
            near.push(post.unit("Marine", ME, CENTRE, CENTRE - y)?);
        }
        let group: Vec<EntityId> = [far.clone(), mirrored.to_vec(), near.clone()].concat();
        // A movement order reports no outcome, so it goes in by a plain step.
        post.step(vec![PlayerCommand {
            player_id: ME,
            entities: group.clone(),
            order: UnitOrder::HoldPosition,
            queue: false,
        }])?;
        assert_eq!(
            post.order(ME, &group, UnitOrder::Load { carrier: bunker })?,
            Ok(GameCommandReceipt::Accepted { recipients: 4 })
        );
        let mut taken = near.clone();
        taken.push(mirrored[0]);
        taken.sort_unstable();
        for &id in &group {
            let expected = if taken.contains(&id) {
                UnitOrder::Load { carrier: bunker }
            } else {
                UnitOrder::HoldPosition
            };
            assert_eq!(post.front(id), Some(expected), "{id:?}");
        }
        post.idle(200)?;
        assert_eq!(post.aboard(), taken);
        assert_eq!(post.front(mirrored[1]), Some(UnitOrder::HoldPosition));
        // Full: not one fits.
        assert_eq!(
            post.order(ME, &far, UnitOrder::Load { carrier: bunker })?,
            Err(GameCommandError::CarrierFull {
                carrier: bunker,
                free: 0,
                needed: 10,
            })
        );
        Ok(post.world.compute_checksum())
    })
}

/// A passenger too big for the room left is passed over for a smaller one farther off; a group
/// of which not one fits is refused with the room all of it needs.
#[test]
fn a_big_passenger_does_not_stop_a_smaller_one_behind_it() -> TestResult {
    let mut post = Post::new(0)?;
    let bunker = post.bunker;
    let first = post.unit("Marine", ME, CENTRE, CENTRE - 3.0)?;
    let second = post.unit("Marauder", ME, CENTRE, CENTRE - 4.0)?;
    let too_big = post.unit("Marauder", ME, CENTRE, CENTRE - 5.0)?;
    let behind = post.unit("Marine", ME, CENTRE, CENTRE - 6.0)?;
    assert_eq!(
        post.order(
            ME,
            &[first, second, too_big, behind],
            UnitOrder::Load { carrier: bunker }
        )?,
        Ok(GameCommandReceipt::Accepted { recipients: 3 })
    );
    assert_eq!(post.front(too_big), None);
    post.idle(200)?;
    assert_eq!(post.aboard(), [first, second, behind]);

    let mut post = Post::new(0)?;
    let carrier = post.bunker;
    for name in ["Marauder", "Marine"] {
        post.garrisoned(name)?;
    }
    let big = [
        post.unit("Marauder", ME, CENTRE, CENTRE - 4.0)?,
        post.unit("Ghost", ME, CENTRE, CENTRE - 5.0)?,
    ];
    assert_eq!(
        post.order(ME, &big, UnitOrder::Load { carrier })?,
        Err(GameCommandError::CarrierFull {
            carrier,
            free: 1,
            needed: 4,
        })
    );
    Ok(())
}

/// A second group sent while the first still walks is taken too, since only those aboard hold
/// room; whoever finds the Bunker full at the door has its order ended and stands free.
#[test]
fn a_group_sent_while_another_walks_ends_its_order_at_the_full_door() -> TestResult {
    let mut post = Post::new(0)?;
    let bunker = post.bunker;
    let mut groups = [Vec::new(), Vec::new()];
    for (group, y) in groups.iter_mut().zip([6.0, 9.0]) {
        for index in 0..3 {
            let x = CENTRE - 1.0 + f64::from(index);
            group.push(post.unit("Marine", ME, x, CENTRE - y)?);
        }
    }
    for group in &groups {
        assert_eq!(
            post.order(ME, group, UnitOrder::Load { carrier: bunker })?,
            Ok(GameCommandReceipt::Accepted { recipients: 3 })
        );
    }
    post.idle(300)?;
    assert_eq!(post.aboard().len(), 4);
    for &id in groups.iter().flatten() {
        assert_eq!(post.front(id), None, "{id:?} is left with no order");
    }
    Ok(())
}
