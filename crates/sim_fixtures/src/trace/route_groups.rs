//! Group-routing measures of the route trace (plan `2026-11-10-group-routing`, WP4 and D-8).
//!
//! **Responsibility.** Watches a battle tick by tick and records each route group with its member
//! count and, per unit, the x where it first crosses a horizontal lane line. The measures are
//! derived from the public world state only.
//!
//! **Place in the system.** [`super::route`] owns the run loop and calls
//! [`GroupMeter::observe`] after every tick; this module formats `groups.md` and `lanes.csv`.
//!
//! **Invariants.** Groups are listed in id order; a unit has at most one lane crossing, its first.

use sim_core::SimWorld;
use std::collections::BTreeMap;

/// What the trace knows of one route group.
#[derive(Debug, Clone, PartialEq)]
pub struct GroupRecord {
    /// Group id.
    pub id: u32,
    /// Owner slot of the command that formed it.
    pub player: u8,
    /// Members when the group was first seen.
    pub members: usize,
}

/// One unit's first crossing of the lane line.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LaneCrossing {
    /// Raw entity id.
    pub entity: u32,
    /// Owner slot.
    pub owner: u8,
    /// Tick of the first sample past the line.
    pub tick: u32,
    /// x of the crossing, world units, interpolated between the two samples.
    pub x: f64,
}

/// Accumulates the group measures of one run.
#[derive(Debug, Clone, Default)]
pub struct GroupMeter {
    groups: BTreeMap<u32, GroupRecord>,
    lane_line: Option<f64>,
    last: BTreeMap<u32, (u8, f64, f64)>,
    crossings: BTreeMap<u32, LaneCrossing>,
}

impl GroupMeter {
    /// A meter that also records crossings of the horizontal line `y = lane_line`, world units.
    #[must_use]
    pub fn new(lane_line: Option<f64>) -> Self {
        Self {
            lane_line,
            ..Self::default()
        }
    }

    /// Records the groups and the lane-line crossings of `world` after the tick `tick` has been
    /// stepped.
    pub fn observe(&mut self, world: &SimWorld, tick: u32) {
        for group in world.route_groups() {
            self.groups
                .entry(group.id.0)
                .or_insert_with(|| GroupRecord {
                    id: group.id.0,
                    player: group.player.0,
                    members: group.members.len(),
                });
        }
        if let Some(line) = self.lane_line {
            self.observe_crossings(world, tick, line);
        }
    }

    fn observe_crossings(&mut self, world: &SimWorld, tick: u32, line: f64) {
        for (id, entity) in &world.entities {
            if entity.is_immobile {
                continue;
            }
            let (x, y) = (
                f64::from(entity.position.x.to_f32()),
                f64::from(entity.position.y.to_f32()),
            );
            if let Some(&(owner, px, py)) = self.last.get(&id.0) {
                let crossed = (py - line) * (y - line) <= 0.0 && (py - y).abs() > f64::EPSILON;
                if crossed && !self.crossings.contains_key(&id.0) {
                    let t = (line - py) / (y - py);
                    self.crossings.insert(
                        id.0,
                        LaneCrossing {
                            entity: id.0,
                            owner,
                            tick,
                            x: px + (x - px) * t,
                        },
                    );
                }
            }
            self.last.insert(id.0, (entity.owner.0, x, y));
        }
    }

    /// Whether this meter records lane-line crossings.
    #[must_use]
    pub const fn has_lane_line(&self) -> bool {
        self.lane_line.is_some()
    }

    /// The groups seen, in id order.
    #[must_use]
    pub fn groups(&self) -> Vec<GroupRecord> {
        self.groups.values().cloned().collect()
    }

    /// Each unit's first lane-line crossing, in entity order.
    #[must_use]
    pub fn crossings(&self) -> Vec<LaneCrossing> {
        self.crossings.values().copied().collect()
    }
}

/// `groups.md`: per group, its owner and members.
#[must_use]
pub fn groups_markdown(groups: &[GroupRecord]) -> String {
    let mut out = vec!["| Group | Player | Members |\n|---:|---:|---:|\n".to_owned()];
    for group in groups {
        out.push(format!(
            "| {} | {} | {} |\n",
            group.id, group.player, group.members
        ));
    }
    out.concat()
}

/// `lanes.csv`: each unit's first crossing of the lane line.
#[must_use]
pub fn lanes_csv(crossings: &[LaneCrossing]) -> String {
    let mut out = vec!["entity,owner,tick,x\n".to_owned()];
    for c in crossings {
        out.push(format!("{},{},{},{:.4}\n", c.entity, c.owner, c.tick, c.x));
    }
    out.concat()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_outputs_list_groups_and_crossings() {
        let groups = [GroupRecord {
            id: 3,
            player: 1,
            members: 10,
        }];
        assert!(groups_markdown(&groups).ends_with("| 3 | 1 | 10 |\n"));
        assert_eq!(lanes_csv(&[]), "entity,owner,tick,x\n");
    }
}
