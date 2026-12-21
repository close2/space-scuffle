//! The tick story of a scenario battle: when the first blow lands and when each entity falls.
//!
//! # Responsibility
//! [`StoryMeter`] watches a scenario world after every tick and records the first tick on which
//! any entity lost life or shields, and every entity that leaves the world or dies, with its
//! tick, owner, archetype slug and kind ([`Kind`]: an army unit, a worker, a structure).
//! [`StoryMeter::finish`] gives the [`Story`], which renders as `story.md` ([`Story::markdown`],
//! per owner the first and last army death, every worker death and every structure death) and
//! `deaths.csv` ([`Story::deaths_csv`]).
//!
//! # How it fits
//! Part of `route_trace` ([`super::route`]). Plan `2026-12-20-cleanroom-movement` Amendment 24
//! (c) restates the showcase under both asset arms: its winner, the lane fight's start, end and
//! last death, the worker deaths and the hall's fall. Those ticks were read by hand from earlier
//! traces for each storyboard re-timing (`assets/captures/showcase.ron`'s comment block); this
//! meter prints them, so both arms are read the same way. It names no unit: a worker is an
//! archetype with the harvesting capability, a structure an immobile entity (charter §3.3).
//!
//! # Invariants
//! - The meter only reads the world.
//! - An entity is reported once, on the first tick it is gone from the world or no longer alive.
//!   An entity that leaves the world alive (boarding a transport) is reported the same way; the
//!   showcase has none, and its `hp` column shows the life it last had.
//! - The first damage tick is the first tick on which any entity present on the previous tick has
//!   less life plus shields than it had then.

use sim_core::SimWorld;
use sim_types::{EntityId, SimScalar};
use std::collections::BTreeMap;
use std::fmt::Write as _;

/// What kind of entity fell.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    /// A mobile unit without the harvesting capability.
    Army,
    /// A mobile unit with the harvesting capability.
    Worker,
    /// An immobile entity (a structure).
    Structure,
}

impl Kind {
    /// The label used in the reports.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Army => "army",
            Self::Worker => "worker",
            Self::Structure => "structure",
        }
    }
}

/// One entity that fell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Death {
    /// The tick (counted from 1) after which it was first seen gone or dead.
    pub tick: u32,
    /// The entity.
    pub entity: EntityId,
    /// Its owner slot.
    pub owner: u8,
    /// Its archetype slug.
    pub unit: String,
    /// Its kind.
    pub kind: Kind,
    /// Its life when last seen alive, hit points.
    pub last_hp: SimScalar,
}

/// What the meter knows of a living entity.
#[derive(Debug, Clone)]
struct Seen {
    owner: u8,
    unit: String,
    kind: Kind,
    hp: SimScalar,
    vitals: SimScalar,
}

/// Watches a world tick by tick; see the module documentation.
#[derive(Debug, Clone, Default)]
pub struct StoryMeter {
    living: BTreeMap<EntityId, Seen>,
    first_damage: Option<u32>,
    deaths: Vec<Death>,
    ticks: u32,
}

/// The story of a played battle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Story {
    /// Ticks observed.
    pub ticks: u32,
    /// The first tick on which any entity lost life or shields.
    pub first_damage: Option<u32>,
    /// Every entity that fell, in tick order, then entity order.
    pub deaths: Vec<Death>,
}

impl StoryMeter {
    /// A meter that has seen nothing.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Reads `world` after a tick.
    pub fn observe(&mut self, world: &SimWorld) {
        self.ticks += 1;
        let mut now = BTreeMap::new();
        for (&id, entity) in &world.entities {
            if !entity.is_alive() {
                continue;
            }
            let vitals = entity.hp + entity.shields;
            let before = self.living.get(&id);
            if self.first_damage.is_none() && before.is_some_and(|seen| vitals < seen.vitals) {
                self.first_damage = Some(self.ticks);
            }
            let seen = before.cloned().unwrap_or_else(|| {
                let archetype = world.catalog.get(entity.unit_type_id).ok();
                let kind = if entity.is_immobile {
                    Kind::Structure
                } else if archetype.is_some_and(|a| a.harvester.is_some()) {
                    Kind::Worker
                } else {
                    Kind::Army
                };
                Seen {
                    owner: entity.owner.0,
                    unit: archetype.map_or_else(|| "unknown".to_owned(), |a| a.slug.clone()),
                    kind,
                    hp: entity.hp,
                    vitals,
                }
            });
            now.insert(
                id,
                Seen {
                    hp: entity.hp,
                    vitals,
                    ..seen
                },
            );
        }
        for (id, seen) in &self.living {
            if !now.contains_key(id) {
                self.deaths.push(Death {
                    tick: self.ticks,
                    entity: *id,
                    owner: seen.owner,
                    unit: seen.unit.clone(),
                    kind: seen.kind,
                    last_hp: seen.hp,
                });
            }
        }
        self.living = now;
    }

    /// The story so far.
    #[must_use]
    pub fn finish(self) -> Story {
        Story {
            ticks: self.ticks,
            first_damage: self.first_damage,
            deaths: self.deaths,
        }
    }
}

/// Ticks as a comma-separated list, `—` when empty.
fn tick_list(ticks: &[u32]) -> String {
    if ticks.is_empty() {
        "—".to_owned()
    } else {
        ticks
            .iter()
            .map(u32::to_string)
            .collect::<Vec<_>>()
            .join(", ")
    }
}

impl Story {
    /// The ticks on which `owner`'s entities of `kind` fell, in order.
    #[must_use]
    pub fn ticks_of(&self, owner: u8, kind: Kind) -> Vec<u32> {
        self.deaths
            .iter()
            .filter(|death| death.owner == owner && death.kind == kind)
            .map(|death| death.tick)
            .collect()
    }

    /// `deaths.csv`: header `tick,entity,owner,unit,kind,last_hp`, one row per fallen entity.
    #[must_use]
    pub fn deaths_csv(&self) -> String {
        let mut text = String::from("tick,entity,owner,unit,kind,last_hp\n");
        for death in &self.deaths {
            let _ = writeln!(
                text,
                "{},{},{},{},{},{:.2}",
                death.tick,
                death.entity.0,
                death.owner,
                death.unit,
                death.kind.label(),
                death.last_hp.to_f32()
            );
        }
        text
    }

    /// `story.md`: the first damage tick, then per owner the army deaths (count, first, last),
    /// every worker death and every structure death, then `result` (the match result line).
    #[must_use]
    pub fn markdown(&self, result: &str) -> String {
        let mut owners: Vec<u8> = self.deaths.iter().map(|death| death.owner).collect();
        owners.sort_unstable();
        owners.dedup();
        let mut text = format!(
            "# Battle story\n\nTicks played: {}. First damage: tick {}. Result: {result}.\n\n\
             | Owner | Army deaths | First / last army death | Worker deaths | Structure deaths |\n\
             |---:|---:|---|---|---|\n",
            self.ticks,
            self.first_damage
                .map_or_else(|| "none".to_owned(), |tick| tick.to_string()),
        );
        for owner in owners {
            let army = self.ticks_of(owner, Kind::Army);
            let span = match (army.first(), army.last()) {
                (Some(first), Some(last)) => format!("{first} / {last}"),
                _ => "—".to_owned(),
            };
            let _ = writeln!(
                text,
                "| {owner} | {} | {span} | {} | {} |",
                army.len(),
                tick_list(&self.ticks_of(owner, Kind::Worker)),
                tick_list(&self.ticks_of(owner, Kind::Structure)),
            );
        }
        let army: Vec<u32> = self
            .deaths
            .iter()
            .filter(|death| death.kind == Kind::Army)
            .map(|death| death.tick)
            .collect();
        let _ = writeln!(
            text,
            "\nArmy deaths, both sides, in order: {}.",
            tick_list(&army)
        );
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim_map::{CliffLevel, GameMap, MapCell};
    use sim_types::{MoverType, PlayerId, SimVec2};

    #[test]
    fn deaths_and_the_first_damage_are_recorded_once() -> Result<(), Box<dyn std::error::Error>> {
        let map = GameMap::new(16, 16, MapCell::default_ground(CliffLevel(0)))?;
        let mut world = crate::world(map, 3);
        let kind = world
            .catalog
            .archetypes()
            .find(|a| {
                a.default_locomotion.mover_type == MoverType::Ground
                    && a.default_locomotion.max_speed > SimScalar::ZERO
                    && a.harvester.is_none()
            })
            .map(|a| a.unit_type_id)
            .ok_or("an army unit")?;
        let a = world.spawn_unit(kind, PlayerId(0), SimVec2::from_i32(4, 4))?;
        let b = world.spawn_unit(kind, PlayerId(1), SimVec2::from_i32(10, 10))?;
        let mut meter = StoryMeter::new();
        meter.observe(&world);
        meter.observe(&world);
        world.entities.get_mut(&b).ok_or("b")?.hp = SimScalar::ONE;
        world.entities.get_mut(&b).ok_or("b")?.shields = SimScalar::ZERO;
        meter.observe(&world);
        world.entities.remove(&a);
        meter.observe(&world);
        meter.observe(&world);
        let story = meter.finish();
        assert_eq!(story.ticks, 5);
        assert_eq!(story.first_damage, Some(3));
        assert_eq!(story.deaths.len(), 1);
        assert_eq!(story.deaths[0].tick, 4);
        assert_eq!(story.deaths[0].entity, a);
        assert_eq!(story.deaths[0].kind, Kind::Army);
        assert_eq!(story.ticks_of(0, Kind::Army), vec![4]);
        let csv = story.deaths_csv();
        assert!(csv.starts_with("tick,entity,owner,unit,kind,last_hp\n4,"));
        let text = story.markdown("player 1 wins at tick 4");
        assert!(text.contains("First damage: tick 3. Result: player 1 wins at tick 4."));
        assert!(text.contains("| 0 | 1 | 4 / 4 | — | — |"));
        assert!(text.contains("in order: 4."));
        Ok(())
    }

    #[test]
    fn an_untouched_world_has_no_story() {
        let story = StoryMeter::new().finish();
        assert_eq!(story.first_damage, None);
        assert!(story.markdown("none").contains("First damage: tick none."));
        assert_eq!(story.deaths_csv().lines().count(), 1);
    }
}
