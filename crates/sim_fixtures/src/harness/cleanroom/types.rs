//! The test unit catalog of the clean-room scenes: the prototype's `TYPES` as a fixture file.
//!
//! # Responsibility
//! [`TypeTable::load`] reads `crates/sim_fixtures/fixtures/cleanroom_types.ron` at run time (plan
//! `2026-12-20-cleanroom-movement` §9.1, WP-C0): each row is one type of the prototype's `TYPES`
//! (`tools/prototypes/movement/sim.js`) with its radius, speed, acceleration, range, acquisition
//! range, damage, cooldown, life and push priority. [`TypeSpec::unit_ron`] turns a row into a
//! unit row of the simulation's catalog format, so a scene's world is built from these types and
//! no test names a shipped unit (charter §3.3).
//!
//! # How it fits
//! The scene world builder ([`super::world`]) loads the table once per scene and writes one
//! catalog row per (type, sight, life) a scene uses. The conversions are the catalog's own units:
//! speed per tick is the prototype's speed per second over 25, and the prototype's acceleration
//! 1000 ("instant") is the catalog's 3.136 per tick², the value every shipped unit of 5.0.14
//! acceleration 1000 carries (`assets/catalog/units.ron`).
//!
//! # Invariants
//! - Type names are fixture data, read at run time; the Rust code holds none of them except the
//!   scene builders' references to the prototype's names, which the fixture must define.
//! - A type with range 0 has no weapon; a range of at most 1 is a melee weapon (5.0.14 `Options
//!   Melee`, the scratch archetypes' rule [`crate::harness::corpus::is_melee_reach`]).

use crate::harness::HarnessError;
use serde::Deserialize;
use std::path::PathBuf;

/// Ticks per second of the simulation and the prototype (`DT = 1/25`).
pub const TICKS_PER_SECOND: f64 = 25.0;

/// The catalog's acceleration per tick² for one unit of the prototype's acceleration: 3.136 /
/// 1000, the ratio of every shipped row's acceleration to its 5.0.14 `Acceleration`.
pub const ACCELERATION_PER_PROTOTYPE_UNIT: f64 = 0.003_136;

/// The turn rate of every test type, degrees per tick: the shipped rate of 5.0.14's fastest
/// turning ground units (`TurningRate` 999.8438). The prototype has no turn rates (DESIGN.md §6
/// item 8); WP-C6 brings them.
pub const TURN_RATE_DEG_PER_TICK: f64 = 55.99;

/// One prototype type.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct TypeSpec {
    /// The prototype's type name (`runner`, `rifle`, ...).
    pub name: String,
    /// Collision radius, world units.
    pub radius: f64,
    /// Top speed, world units per second.
    pub speed: f64,
    /// Acceleration in the prototype's units (1000 = instant).
    pub acceleration: f64,
    /// Weapon range, world units (edge to edge); 0 = no weapon.
    pub range: f64,
    /// Acquisition range, world units.
    pub acquisition: f64,
    /// Damage per hit.
    pub damage: f64,
    /// Weapon cooldown, ticks.
    pub cooldown: u32,
    /// Life, hit points.
    pub life: f64,
    /// Push priority.
    pub priority: u8,
    /// Terrain radius below the collision radius, world units (plan Amendment 11 (b): the
    /// prototype's `tr`, the `hulk` types); `None` = the collision radius.
    #[serde(default)]
    pub terrain_radius: Option<f64>,
    /// The terrain radius of the type's catalog analogue (5.0.14 `InnerRadius`), used by the
    /// P-2 arm `trSplit` ([`Arms::terrain_split`]); `None` = unchanged.
    #[serde(default)]
    pub split_terrain_radius: Option<f64>,
    /// The locomotion of the type's catalog analogue, used by the P-3 arm `catalog`
    /// ([`Arms::locomotion`]); `None` = the arm leaves the type as it is.
    #[serde(default)]
    pub loco: Option<LocoSpec>,
    /// Whether the type flies (catalog `mover_type: Air`; plan Amendment 18, the `movers` set).
    #[serde(default)]
    pub air: bool,
    /// The type's cliff traversal (catalog capability `cliff_traversal`); `None` = none.
    #[serde(default)]
    pub cliff: Option<CliffSpec>,
    /// The type's weapon strafe `(loiter_radius, loiter_inner_radius)`, world units edge to edge
    /// (catalog weapon field `strafe`); `None` = none.
    #[serde(default)]
    pub strafe: Option<(f64, f64)>,
}

/// A test type's cliff traversal: the catalog capability's numbers (plan
/// `2026-12-10-cliff-walkers-and-jumpers` D-1), the jump in catalog units.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
pub struct CliffSpec {
    /// The largest cliff-level step crossed.
    pub step: u8,
    /// The jump of a jumper; `None` = a walker.
    #[serde(default)]
    pub jump: Option<JumpSpec>,
}

/// A jumper's jump, catalog units (world units, world units per tick, ticks).
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
pub struct JumpSpec {
    /// Initiate range up.
    pub initiate_range_up: f64,
    /// Initiate range down.
    pub initiate_range_down: f64,
    /// Largest span.
    pub max_span: f64,
    /// Land adjustment up.
    pub land_adjustment_up: f64,
    /// Land adjustment down.
    pub land_adjustment_down: f64,
    /// Flight speed, world units per tick.
    pub flight_speed: f64,
    /// Pre-launch pause, ticks.
    pub pre_launch_ticks: u32,
    /// Post-land pause, ticks.
    pub post_land_ticks: u32,
    /// Move-out, ticks.
    pub move_out_ticks: u32,
    /// Apex clearance, world units.
    pub apex_clearance: f64,
}

/// A test type's catalog locomotion (plan Amendment 12, the prototype's `type.loco`): catalog
/// units, per tick.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
pub struct LocoSpec {
    /// Hull rate, degrees per tick.
    pub turn: f64,
    /// Whether the hull faces a step before the unit takes it.
    #[serde(default)]
    pub turn_before_move: bool,
    /// Acceleration, world units per tick².
    pub acceleration: f64,
    /// Deceleration, world units per tick².
    pub deceleration: f64,
    /// Lateral rate (B-92), world units per tick²; `None` = unset.
    #[serde(default)]
    pub lateral: Option<f64>,
}

/// The measurement arms a scene's types are built under (plan Amendments 11 (b), 12).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Arms {
    /// The P-3 arm `catalog`: each type's [`LocoSpec`].
    pub locomotion: bool,
    /// The P-2 arm `trSplit`: each type's [`TypeSpec::split_terrain_radius`].
    pub terrain_split: bool,
}

/// The fixture file's document.
#[derive(Debug, Clone, Deserialize)]
struct TypeFile {
    types: Vec<TypeSpec>,
}

/// The prototype's types, in fixture order.
#[derive(Debug, Clone, PartialEq)]
pub struct TypeTable {
    types: Vec<TypeSpec>,
}

/// The fixture's path: `crates/sim_fixtures/fixtures/cleanroom_types.ron`.
#[must_use]
pub fn fixture_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures/cleanroom_types.ron")
}

impl TypeTable {
    /// Reads the fixture from disk.
    ///
    /// # Errors
    /// [`HarnessError::Io`] when the file cannot be read; [`HarnessError::World`] when it does not
    /// parse or a type is malformed ([`Self::from_ron_str`]).
    pub fn load() -> Result<Self, HarnessError> {
        let path = fixture_path();
        let text = std::fs::read_to_string(&path)
            .map_err(|e| HarnessError::Io(format!("{}: {e}", path.display())))?;
        Self::from_ron_str(&text)
    }

    /// Parses a fixture document.
    ///
    /// # Errors
    /// [`HarnessError::World`] when it does not parse, a name repeats, or a value is not finite or
    /// out of range (radius positive, the others not negative; speed 0 is a target that never
    /// moves).
    pub fn from_ron_str(text: &str) -> Result<Self, HarnessError> {
        let file: TypeFile =
            ron::from_str(text).map_err(|e| HarnessError::World(format!("types: {e}")))?;
        for (index, spec) in file.types.iter().enumerate() {
            let values = [
                spec.radius,
                spec.speed,
                spec.acceleration,
                spec.range,
                spec.acquisition,
                spec.damage,
                spec.life,
            ];
            let valid = values.iter().all(|v| v.is_finite() && *v >= 0.0)
                && spec.radius > 0.0
                && spec.life > 0.0;
            if !valid {
                return Err(HarnessError::World(format!(
                    "types: `{}` is malformed",
                    spec.name
                )));
            }
            if file.types[..index]
                .iter()
                .any(|other| other.name == spec.name)
            {
                return Err(HarnessError::World(format!(
                    "types: `{}` repeats",
                    spec.name
                )));
            }
        }
        Ok(Self { types: file.types })
    }

    /// The type named `name`.
    ///
    /// # Errors
    /// [`HarnessError::Scene`] when the fixture has no such type.
    pub fn get(&self, name: &str) -> Result<&TypeSpec, HarnessError> {
        self.types
            .iter()
            .find(|spec| spec.name == name)
            .ok_or(HarnessError::Scene(
                "a scene names a type the fixture lacks",
            ))
    }

    /// Every type, in fixture order.
    pub fn iter(&self) -> impl Iterator<Item = &TypeSpec> {
        self.types.iter()
    }

    /// The name of the first type, in fixture order, that `capable` accepts: scenes choose
    /// their flyers, walkers and jumpers by capability, never by name (plan Amendment 18 (d)
    /// item 7).
    ///
    /// # Errors
    /// [`HarnessError::Scene`] when no type has the capability.
    pub fn first_with(&self, capable: impl Fn(&TypeSpec) -> bool) -> Result<&str, HarnessError> {
        self.types
            .iter()
            .find(|spec| capable(spec))
            .map(|spec| spec.name.as_str())
            .ok_or(HarnessError::Scene(
                "the type fixture has no type with a capability a scene needs",
            ))
    }
}

impl TypeSpec {
    /// Whether the type's weapon is a melee weapon (range above 0 and at most 1).
    #[must_use]
    pub fn melee(&self) -> bool {
        self.range > 0.0 && self.range <= crate::harness::corpus::MELEE_REACH_LIMIT
    }

    /// The type as a unit row of the catalog format: `slug` and `id` name it, `faction` is a
    /// faction of the shipped faction catalog, `sight` its sight radius (world units) and `life`
    /// its hit points (the row's own unless a scene overrides it).
    #[must_use]
    pub fn unit_ron(&self, slug: &str, id: u16, faction: &str, sight: f64, life: f64) -> String {
        self.unit_ron_with(slug, id, faction, (sight, life), Arms::default())
    }

    /// [`Self::unit_ron`] under the measurement `arms`: `(sight, life)` as there.
    #[must_use]
    pub fn unit_ron_with(
        &self,
        slug: &str,
        id: u16,
        faction: &str,
        (sight, life): (f64, f64),
        arms: Arms,
    ) -> String {
        let speed = self.speed / TICKS_PER_SECOND;
        let mut acceleration = self.acceleration * ACCELERATION_PER_PROTOTYPE_UNIT;
        let mut deceleration = acceleration;
        let mut turn = TURN_RATE_DEG_PER_TICK;
        let mut extra: Vec<String> = Vec::new();
        if let Some(loco) = self.loco.filter(|_| arms.locomotion) {
            acceleration = loco.acceleration;
            deceleration = loco.deceleration;
            turn = loco.turn;
            // A unit that never moves may not turn before moving (catalog validation).
            if loco.turn_before_move && self.speed > 0.0 {
                extra.push("turn_before_move: true, ".to_owned());
            }
            if let Some(lateral) = loco.lateral {
                extra.push(format!("lateral_acceleration: Some({lateral:?}), "));
            }
        }
        let split = self.split_terrain_radius.filter(|_| arms.terrain_split);
        if let Some(terrain) = split.or(self.terrain_radius) {
            extra.push(format!("terrain_radius: Some({terrain:?}), "));
        }
        let weapon = if self.range > 0.0 {
            self.weapon_ron()
        } else {
            "None".to_owned()
        };
        let mover = if self.air { "Air" } else { "Ground" };
        if let Some(cliff) = self.cliff {
            extra.push(format!("capabilities: {}, ", cliff.capabilities_ron()));
        }
        format!(
            r#"(slug: "{slug}", unit_type_id: {id}, faction: "{faction}", display_name: "{slug}",
            lore: "Test type of the clean-room scenes.", sc2_analogue: "None",
            showcase_hero: false, showcase_order: None, shape: UnitSphere, silhouette: LightProngs,
            mover_type: {mover}, attributes: (bits: 1), max_hp: {life:?}, max_shields: 0.0,
            max_energy: 0.0, start_energy: 0.0, life_armor: 0.0, shield_armor: 0.0,
            hp_regen_per_tick: 0.0, shield_regen_per_tick: 0.0, energy_regen_per_tick: 0.0,
            max_speed: {speed:?}, acceleration: {acceleration:?}, deceleration: {deceleration:?},
            turn_rate_deg_per_tick: {turn:?}, {extra}collision_radius: {radius:?},
            separation_radius: {radius:?}, push_priority: {priority}, sight_radius: {sight:?},
            scan_range: {acquisition:?}, attack_target_priority: 20, primary_weapon: Either,
            acquire_tie_break: Closest, mineral_cost: 50, gas_cost: 0, supply_cost: 0,
            supply_provided: 0, cargo_size: 1, build_time_ticks: 100, weapon: {weapon})"#,
            radius = self.radius,
            priority = self.priority,
            acquisition = self.acquisition,
            extra = extra.concat(),
        )
    }

    /// The type's weapon: hitscan, its damage every `cooldown` ticks, no random delay, the melee
    /// flag by [`Self::melee`].
    fn weapon_ron(&self) -> String {
        format!(
            r#"Some((name: "Test Weapon", visual_kind: Hitscan, target_flags: (bits: 255),
            min_range: 0.0, max_range: {range:?}, range_slop: 1.0, firing_arc_deg: 11.25,
            acquire_arc_deg: 0.0, has_turret: false, turret_turn_rate_deg_per_tick: 0.0,
            turret_idle: Hold, base_damage: {damage:?}, attribute_bonuses: [], attacks_count: 1,
            strike_interval_ticks: 0, period_ticks: {period}, damage_point_ticks: 1,
            backswing_ticks: 0, random_delay_ticks: (0.0, 0.0), splash: None,
            projectile_speed: None, weapon_class: None, upgrade_bonus_per_level: 0.0,
            bonus_upgrade_per_level: 0.0, melee: {melee}{strafe}))"#,
            range = self.range,
            damage = self.damage,
            period = self.cooldown.max(1),
            melee = self.melee(),
            strafe = self
                .strafe
                .map_or_else(String::new, |(outer, inner)| format!(
                    ", allowed_movement: Moving, strafe: Some((loiter_radius: {outer:?}, \
                 loiter_inner_radius: {inner:?}))"
                )),
        )
    }

    /// Whether the type flies and has a ranged weapon without a strafe (the `movers` set's
    /// flyer, chosen by capability).
    #[must_use]
    pub fn is_ranged_flyer(&self) -> bool {
        self.air && self.strafe.is_none() && self.range > 0.0 && !self.melee()
    }

    /// Whether the type's weapon strafes.
    #[must_use]
    pub const fn is_strafer(&self) -> bool {
        self.strafe.is_some()
    }

    /// Whether the type walks over cliffs of `step` levels (a walker, no jump).
    #[must_use]
    pub fn is_walker_of(&self, step: u8) -> bool {
        self.cliff
            .is_some_and(|c| c.step == step && c.jump.is_none())
    }

    /// Whether the type jumps cliffs.
    #[must_use]
    pub fn is_jumper(&self) -> bool {
        self.cliff.is_some_and(|c| c.jump.is_some())
    }
}

impl CliffSpec {
    /// The archetype capabilities row carrying this traversal.
    fn capabilities_ron(self) -> String {
        let jump = self.jump.map_or_else(
            || "None".to_owned(),
            |j| {
                format!(
                    "Some((initiate_range_up: {:?}, initiate_range_down: {:?}, max_span: {:?}, \
                     land_adjustment_up: {:?}, land_adjustment_down: {:?}, flight_speed: {:?}, \
                     pre_launch_ticks: {}, post_land_ticks: {}, move_out_ticks: {}, \
                     apex_clearance: {:?}))",
                    j.initiate_range_up,
                    j.initiate_range_down,
                    j.max_span,
                    j.land_adjustment_up,
                    j.land_adjustment_down,
                    j.flight_speed,
                    j.pre_launch_ticks,
                    j.post_land_ticks,
                    j.move_out_ticks,
                    j.apex_clearance,
                )
            },
        );
        format!(
            "(overclock: None, harvester: None, is_resource_dropoff: false, \
             cliff_traversal: Some((max_level_step: {}, jump: {jump})))",
            self.step
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_fixture_holds_the_prototype_types() {
        let table = TypeTable::load().expect("invariant: the committed fixture parses");
        let names: Vec<&str> = table.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "runner", "blade", "rifle", "lancer", "brute", "dummy", "post", "slow", "hulk50",
                "hulk75", "worker", "wing", "striker", "strider", "hopper"
            ]
        );
        let runner = table.get("runner").expect("invariant: listed above");
        assert!((runner.radius - 0.375).abs() < 1e-12);
        assert!((runner.speed - 4.13).abs() < 1e-12);
        assert!(runner.melee());
        let rifle = table.get("rifle").expect("invariant: listed above");
        assert!(!rifle.melee());
        let dummy = table.get("dummy").expect("invariant: listed above");
        assert!((dummy.radius - 1.0).abs() < 1e-12 && dummy.range == 0.0);
    }

    #[test]
    fn a_malformed_or_repeated_type_is_refused() {
        let row = |name: &str, radius: f64| {
            format!(
                "(name: \"{name}\", radius: {radius:?}, speed: 1.0, acceleration: 1000.0, \
                 range: 0.0, acquisition: 0.0, damage: 0.0, cooldown: 0, life: 1.0, priority: 10)"
            )
        };
        let doc = |rows: &[String]| format!("(types: [{}])", rows.join(","));
        assert!(TypeTable::from_ron_str(&doc(&[row("a", 0.5)])).is_ok());
        assert!(TypeTable::from_ron_str(&doc(&[row("a", 0.0)])).is_err());
        assert!(TypeTable::from_ron_str(&doc(&[row("a", 0.5), row("a", 0.5)])).is_err());
        assert!(TypeTable::from_ron_str("(types: [(name: 1)])").is_err());
        assert!(TypeTable::get(&TypeTable { types: Vec::new() }, "a").is_err());
    }

    #[test]
    fn unit_rows_load_into_the_simulation_catalog() {
        let table = TypeTable::load().expect("invariant: the committed fixture parses");
        let factions = crate::shipped_factions();
        let faction = factions
            .factions()
            .next()
            .map(|f| f.slug.clone())
            .expect("invariant: the shipped catalog has a faction");
        let rows: Vec<String> = (1_u16..)
            .zip(table.iter())
            .map(|(id, spec)| spec.unit_ron(&format!("t_{id}"), id, &faction, 9.0, spec.life))
            .collect();
        let catalog = sim_core::UnitCatalog::from_ron_str(
            &factions,
            &format!("(units: [{}])", rows.join(",")),
        )
        .expect("invariant: every test type is a valid catalog row");
        let runner = catalog
            .get(sim_types::UnitTypeId(1))
            .expect("invariant: row 1 was loaded");
        let speed = crate::harness::metrics::to_f64(runner.default_locomotion().max_speed);
        assert!((speed - 4.13 / 25.0).abs() < 1e-6);
        assert!(runner.weapon.as_ref().is_some_and(|w| w.melee));
        let dummy = catalog
            .get(sim_types::UnitTypeId(6))
            .expect("invariant: row 6 was loaded");
        assert!(dummy.weapon.is_none());
    }

    /// Plan D-5′ (Amendment 6 (c)): the route classes are the exact terrain radii, so every
    /// terrain radius a moving ground body can have, in the shipped catalog (every stance) and
    /// in this fixture, is a whole number of 1/64 units (no class rounds it) and there are at
    /// most `MAX_RADIUS_CLASSES` of them.
    #[test]
    fn terrain_radii_give_exact_and_few_radius_classes() {
        use sim_map::fields::{RadiusClass, RadiusClasses, MAX_RADIUS_CLASSES};
        use sim_types::{MoverType, SimScalar};
        let moving_ground_radii = |units: &sim_core::UnitCatalog| {
            let mut radii: Vec<(String, SimScalar)> = Vec::new();
            for arch in units.archetypes() {
                let stances = std::iter::once(arch.default_locomotion())
                    .chain(arch.modes.iter().filter_map(|m| m.locomotion.as_ref()));
                for loco in stances {
                    if loco.mover_type != MoverType::Air && loco.max_speed > SimScalar::ZERO {
                        radii.push((arch.slug.clone(), loco.terrain_radius));
                    }
                }
            }
            radii
        };
        let shipped = moving_ground_radii(&crate::shipped_catalogs().units);
        let table = TypeTable::load().expect("invariant: the committed fixture parses");
        let factions = crate::shipped_factions();
        let faction = factions
            .factions()
            .next()
            .map(|f| f.slug.clone())
            .expect("invariant: the shipped catalog has a faction");
        let rows: Vec<String> = (1_u16..)
            .zip(table.iter())
            .map(|(id, spec)| spec.unit_ron(&spec.name, id, &faction, 9.0, spec.life))
            .collect();
        let fixture_units = sim_core::UnitCatalog::from_ron_str(
            &factions,
            &format!("(units: [{}])", rows.join(",")),
        )
        .expect("invariant: every test type is a valid catalog row");
        let fixture = moving_ground_radii(&fixture_units);
        // Every moving ground type (the stationary `dummy` and the flyers have no route class).
        assert_eq!(
            fixture.len(),
            table.iter().filter(|t| t.speed > 0.0 && !t.air).count()
        );
        for (source, radii) in [("shipped catalog", &shipped), ("fixture", &fixture)] {
            let rounded: Vec<&str> = radii
                .iter()
                .filter(|(_, r)| !RadiusClass::is_exact_for(*r))
                .map(|(slug, _)| slug.as_str())
                .collect();
            assert!(
                rounded.is_empty(),
                "{source}: radii that round: {rounded:?}"
            );
            let classes = RadiusClasses::from_radii(radii.iter().map(|(_, r)| *r));
            assert!(
                matches!(&classes, Ok(c) if (1..=MAX_RADIUS_CLASSES).contains(&c.as_slice().len())),
                "{source}: {classes:?}"
            );
        }
    }
}
