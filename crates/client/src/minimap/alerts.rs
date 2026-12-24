//! Attack alerts, minimap pings and the struck flash (plan `2026-12-01-minimap` D-13).
//!
//! # Responsibility
//! [`AlertLog`] keeps three bounded, retained lists:
//! - **alerts**: "under attack" alerts, newest last, each a [`AlertKind`] (a structure struck,
//!   5.0.14's `AttackTown`, or a unit, `AttackUnit`; `core` `AlertData:93–115`), the struck
//!   position and the presented tick it was raised on, pruned after `life_ticks`; and the
//!   completion of an enemy structure that alerts its owner's enemies (5.0.14's `NydusDetect`;
//!   plan `2026-12-09-nydus-network` D-11, Amendment 1), which plays no ping, joins no overlap
//!   count and lives its own `completion.life_ticks`;
//! - **pings**: rings on the minimap, an alert's red one or the player's own, pruned after their
//!   `ping_ticks`;
//! - **struck**: each of the viewer's units struck within `flash_ticks`, sorted by entity, so its
//!   square flashes `attacked_color` (`GameUIData:654 UnitDamageFlashDuration`).
//!
//! # The overlap rule
//! 5.0.14's `Attack` alert (`core` `AlertData:22–35`) is not raised again while, among the
//! alerts raised within `overlap_ticks`, at least `overlap_global` exist anywhere, or at least
//! `overlap_local` lie within `overlap_radius` world units of the new strike. The test is
//! O(live alerts), and at most `overlap_global` alerts are raised per window, so the lists stay a
//! handful long.
//!
//! # Time
//! Everything runs on the **presented simulation tick**, not on wall time: a paused game holds its
//! pings, the speed controls scale them, and tests are deterministic. A strike is the damage
//! itself, not its visual event (plan `2026-12-02-small-fixes-round` N-3, B-248): the snapshot's
//! struck list names each entity damaged on a tick, the timeline queues it with that tick, and it
//! is judged on that tick once the presentation reaches it. So a projectile alerts on arrival,
//! not at launch, damage over time alerts on each damaging tick, and at a high game speed the
//! ticks a frame presents keep their own ticks. A ping's ring starts on the presented tick that
//! first shows it, so it is always drawn from the start of its animation.
//!
//! # Invariants
//! - Every list keeps its capacity: a steady state allocates nothing.
//! - Only strikes on the viewer's own units raise "under attack" alerts; another player's
//!   structure raises a completion alert only when the simulation's own rule says it reaches
//!   the viewer (`SimWorld::structure_alert_reaches`), so nothing hidden is learned here.

use bevy::prelude::*;
use sim_types::EntityId;

use super::style::{AlertStyle, MinimapStyle};

/// Which "under attack" alert a strike raised.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AlertKind {
    /// One of the viewer's structures was struck (5.0.14's `AttackTown`).
    Town,
    /// One of the viewer's units was struck (5.0.14's `AttackUnit`).
    Unit,
    /// An enemy's structure that alerts on completion completed (5.0.14's `NydusDetect`; plan
    /// `2026-12-09-nydus-network` D-11, Amendment 1). It plays no ping.
    Completion,
    /// A building order of the viewer's ended without a building.
    DroppedBuild,
    /// Structures of the viewer's lost power.
    PowerLost,
    /// A unit of the viewer's could not get to its task and stands idle.
    TaskGivenUp,
}

impl AlertKind {
    /// Whether the alert is an "under attack" one, which the overlap rule counts.
    const fn is_attack(self) -> bool {
        matches!(self, Self::Town | Self::Unit)
    }

    /// How many presented ticks an alert of this kind stays in the list (`Life`).
    const fn life_ticks(self, style: &AlertStyle) -> u32 {
        match self {
            Self::Town | Self::Unit => style.attack.life_ticks,
            Self::Completion | Self::DroppedBuild | Self::PowerLost | Self::TaskGivenUp => {
                style.completion.life_ticks
            }
        }
    }
}

/// One live alert.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Alert {
    /// Structure or unit.
    pub kind: AlertKind,
    /// Where the struck unit stood, map point in world units.
    pub at: Vec2,
    /// Presented tick the alert was raised on.
    pub tick: u32,
}

/// One ring on the minimap.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ping {
    /// Its centre, map point in world units.
    pub at: Vec2,
    /// Presented tick it started on.
    pub tick: u32,
    /// How many ticks it plays.
    pub ticks: u32,
    /// Linear RGBA.
    pub color: [f32; 4],
}

/// The viewer's alerts, pings and struck units (see the module docs).
///
// PERFORMANCE RATIONALE:
// Why: Strikes arrive every tick of a fight, and the charter forbids steady-state allocation.
// What: Three retained vectors, pruned in place; the struck list is sorted by entity so an upsert
// and a lookup are binary searches.
// Trade-off: `struck` holds at most the viewer's units, a few hundred pairs of 8 bytes.
#[derive(Resource, Debug, Default)]
pub struct AlertLog {
    alerts: Vec<Alert>,
    pings: Vec<Ping>,
    struck: Vec<(EntityId, u32)>,
    /// The alert Space jumps to next, counted back from the newest.
    cursor: Option<usize>,
    /// Armed by the ping key: the next minimap left press pings.
    ping_armed: bool,
    /// Bumped whenever a list changed, so the marks rebuild.
    generation: u64,
}

impl AlertLog {
    /// The live alerts, oldest first.
    #[must_use]
    pub fn alerts(&self) -> &[Alert] {
        &self.alerts
    }

    /// The live pings, oldest first.
    #[must_use]
    pub fn pings(&self) -> &[Ping] {
        &self.pings
    }

    /// Bumped whenever an alert, a ping or a struck unit was added or pruned.
    #[must_use]
    pub const fn generation(&self) -> u64 {
        self.generation
    }

    /// Whether the ping key armed a ping for the next minimap press.
    #[must_use]
    pub const fn ping_armed(&self) -> bool {
        self.ping_armed
    }

    /// Arms (or disarms) a ping for the next minimap press.
    pub fn arm_ping(&mut self, armed: bool) {
        self.ping_armed = armed;
    }

    /// Whether `id` was struck within `flash_ticks` before `tick`.
    #[must_use]
    pub fn flashes(&self, id: EntityId, tick: u32, flash_ticks: u32) -> bool {
        self.struck
            .binary_search_by_key(&id, |(entity, _)| *entity)
            .ok()
            .and_then(|index| self.struck.get(index))
            .is_some_and(|(_, struck)| tick.saturating_sub(*struck) < flash_ticks)
    }

    /// Forgets everything, for a new session.
    pub fn clear(&mut self) {
        self.alerts.clear();
        self.pings.clear();
        self.struck.clear();
        self.cursor = None;
        self.ping_armed = false;
        self.generation += 1;
    }

    /// Records a strike on the viewer's unit `id` at `at` on simulation tick `tick` (the tick the
    /// damage landed), and raises an alert of `kind` with its ping unless the overlap rule holds
    /// it back. The ping starts on `shown`, the presented tick that first shows it, at least
    /// `tick`, so its ring is always drawn from its first frame (a frame may present a later tick
    /// than the damage's). Returns whether an alert was raised.
    pub fn record_strike(
        &mut self,
        style: &AlertStyle,
        id: EntityId,
        kind: AlertKind,
        at: Vec2,
        (tick, shown): (u32, u32),
    ) -> bool {
        match self.struck.binary_search_by_key(&id, |(entity, _)| *entity) {
            Ok(index) => self.struck[index].1 = tick,
            Err(index) => self.struck.insert(index, (id, tick)),
        }
        self.generation += 1;
        let attack = &style.attack;
        let window = self.alerts.iter().filter(|alert| {
            alert.kind.is_attack() && tick.saturating_sub(alert.tick) < attack.overlap_ticks
        });
        let (mut global, mut local) = (0_u32, 0_u32);
        for alert in window {
            global += 1;
            local += u32::from(alert.at.distance(at) <= attack.overlap_radius);
        }
        if global >= attack.overlap_global || local >= attack.overlap_local {
            return false;
        }
        self.alerts.push(Alert { kind, at, tick });
        self.pings.push(Ping {
            at,
            tick: shown.max(tick),
            ticks: attack.ping_ticks,
            color: attack.color.linear,
        });
        self.cursor = None;
        true
    }

    /// Records the completion of an enemy structure that alerts on completion, standing at `at`,
    /// on presented tick `tick` (plan `2026-12-09-nydus-network` D-11, Amendment 1): an alert
    /// Space can jump to, and no ping, as 5.0.14's `NydusDetect` sets no `Flags Ping`. The
    /// attack alerts' overlap rule does not hold it back (`NydusDetect` has none of its own).
    pub fn record_completion(&mut self, at: Vec2, tick: u32) {
        self.alerts.push(Alert {
            kind: AlertKind::Completion,
            at,
            tick,
        });
        self.cursor = None;
        self.generation += 1;
    }

    /// Records that a building order of the viewer's for the site at `at` ended without a
    /// building, on tick `tick`: an alert Space can jump to, and a ping that looks as the
    /// player's own does. The same site on the same tick is recorded once.
    pub fn record_dropped_build(&mut self, style: &AlertStyle, at: Vec2, tick: u32) {
        let known = self.alerts.iter().any(|alert| {
            alert.kind == AlertKind::DroppedBuild && alert.at == at && alert.tick == tick
        });
        if known {
            return;
        }
        self.alerts.push(Alert {
            kind: AlertKind::DroppedBuild,
            at,
            tick,
        });
        self.cursor = None;
        self.ping(style, at, tick);
    }

    /// Records that the viewer's structure at `at` lost power on tick `tick`: an alert Space
    /// can jump to, and a ping that looks as the player's own does.
    pub fn record_power_loss(&mut self, style: &AlertStyle, at: Vec2, tick: u32) {
        self.alerts.push(Alert {
            kind: AlertKind::PowerLost,
            at,
            tick,
        });
        self.cursor = None;
        self.ping(style, at, tick);
    }

    /// Records that a unit of the viewer's standing at `at` gave up its task on tick `tick`, because
    /// it could not get there: an alert Space can jump to, and a ping that looks as the player's
    /// own does. A crowd held up at one spot is one alert: none is raised within the attack alert's
    /// `overlap_radius` of a live one.
    pub fn record_task_given_up(&mut self, style: &AlertStyle, at: Vec2, tick: u32) {
        let near = style.attack.overlap_radius;
        let known = self.alerts.iter().any(|alert| {
            alert.kind == AlertKind::TaskGivenUp && alert.at.distance_squared(at) <= near * near
        });
        if known {
            return;
        }
        self.alerts.push(Alert {
            kind: AlertKind::TaskGivenUp,
            at,
            tick,
        });
        self.cursor = None;
        self.ping(style, at, tick);
    }

    /// Adds the player's own ping at `at` on tick `tick`.
    pub fn ping(&mut self, style: &AlertStyle, at: Vec2, tick: u32) {
        self.pings.push(Ping {
            at,
            tick,
            ticks: style.ping.ping_ticks,
            color: style.ping.color.linear,
        });
        self.generation += 1;
    }

    /// Drops what ended by presented tick `tick`: alerts older than their kind's `life_ticks`,
    /// finished pings and struck units past `flash_ticks`.
    pub fn prune(&mut self, style: &MinimapStyle, tick: u32) {
        let (before_alerts, before_pings, before_struck) =
            (self.alerts.len(), self.pings.len(), self.struck.len());
        let alerts = &style.alerts;
        self.alerts
            .retain(|alert| tick.saturating_sub(alert.tick) < alert.kind.life_ticks(alerts));
        self.pings
            .retain(|ping| tick.saturating_sub(ping.tick) < ping.ticks);
        let flash = style.flash_ticks;
        self.struck
            .retain(|(_, struck)| tick.saturating_sub(*struck) < flash);
        if (self.alerts.len(), self.pings.len(), self.struck.len())
            != (before_alerts, before_pings, before_struck)
        {
            self.generation += 1;
            if self
                .cursor
                .is_some_and(|cursor| cursor >= self.alerts.len())
            {
                self.cursor = None;
            }
        }
    }

    /// Where Space jumps: the newest live alert, then each older one on further presses,
    /// wrapping (S10). `None` when no alert lives.
    pub fn next_jump(&mut self) -> Option<Vec2> {
        let count = self.alerts.len();
        if count == 0 {
            return None;
        }
        let step = self.cursor.map_or(0, |cursor| (cursor + 1) % count);
        self.cursor = Some(step);
        self.alerts.get(count - 1 - step).map(|alert| alert.at)
    }

    /// Every growable buffer, as `(name, address, capacity in elements)`, for the steady-state
    /// tests. Not part of the log's interface.
    #[doc(hidden)]
    pub fn retained_buffers(&self) -> impl Iterator<Item = (&'static str, usize, usize)> + '_ {
        [
            (
                "alerts.alerts",
                self.alerts.as_ptr().addr(),
                self.alerts.capacity(),
            ),
            (
                "alerts.pings",
                self.pings.as_ptr().addr(),
                self.pings.capacity(),
            ),
            (
                "alerts.struck",
                self.struck.as_ptr().addr(),
                self.struck.capacity(),
            ),
        ]
        .into_iter()
    }
}

#[cfg(test)]
#[allow(
    clippy::expect_used,
    clippy::panic,
    reason = "a failed test is a panic"
)]
mod tests {
    use super::*;
    use crate::minimap::style::MINIMAP_STYLE_PATH;

    fn style() -> MinimapStyle {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets")
            .join(MINIMAP_STYLE_PATH);
        let text = std::fs::read_to_string(&path).expect("the shipped style");
        MinimapStyle::from_text(&path, &text).expect("the shipped style is valid")
    }

    #[test]
    fn the_overlap_rule_holds_local_and_global_repeats() {
        let style = style();
        let alerts = &style.alerts;
        let mut log = AlertLog::default();
        let here = Vec2::new(10.0, 10.0);
        assert!(log.record_strike(alerts, EntityId(1), AlertKind::Unit, here, (100, 100)));
        let near = here + Vec2::new(alerts.attack.overlap_radius - 1.0, 0.0);
        assert!(!log.record_strike(alerts, EntityId(2), AlertKind::Unit, near, (110, 110)));
        let far = here + Vec2::new(alerts.attack.overlap_radius * 3.0, 0.0);
        assert!(log.record_strike(alerts, EntityId(3), AlertKind::Town, far, (120, 120)));
        let elsewhere = here + Vec2::new(0.0, alerts.attack.overlap_radius * 3.0);
        assert!(!log.record_strike(alerts, EntityId(4), AlertKind::Unit, elsewhere, (130, 130)));
        let later = 100 + alerts.attack.overlap_ticks;
        assert!(log.record_strike(
            alerts,
            EntityId(4),
            AlertKind::Unit,
            elsewhere,
            (later, later)
        ));
        assert_eq!(log.alerts().len(), 3);
    }

    #[test]
    fn space_cycles_newest_to_oldest_and_wraps() {
        let style = style();
        let mut log = AlertLog::default();
        let (a, b) = (Vec2::new(1.0, 1.0), Vec2::new(60.0, 60.0));
        log.record_strike(&style.alerts, EntityId(1), AlertKind::Unit, a, (0, 0));
        log.record_strike(&style.alerts, EntityId(2), AlertKind::Unit, b, (1, 1));
        assert_eq!(log.next_jump(), Some(b));
        assert_eq!(log.next_jump(), Some(a));
        assert_eq!(log.next_jump(), Some(b));
    }

    /// B-248: a frame that presents a later tick than the damage's starts the ping's ring on the
    /// presented tick, while the alert and the flash keep the damage tick.
    #[test]
    fn a_late_presented_strike_starts_its_ring_when_shown() {
        let style = style();
        let mut log = AlertLog::default();
        assert!(log.record_strike(
            &style.alerts,
            EntityId(7),
            AlertKind::Unit,
            Vec2::ZERO,
            (40, 42),
        ));
        assert_eq!(log.alerts()[0].tick, 40);
        assert_eq!(log.pings()[0].tick, 42);
        assert!(log.flashes(EntityId(7), 40, 1));
    }

    /// Plan `2026-12-09-nydus-network` Amendment 1 (A1.3): an enemy structure's completion is an
    /// alert Space jumps to, with no ping (5.0.14 `NydusDetect` sets no `Flags Ping`); it joins
    /// no overlap count, and it ends after its own life.
    #[test]
    fn a_completion_alert_plays_no_ping_and_lives_its_own_life() {
        let style = style();
        let mut log = AlertLog::default();
        let here = Vec2::new(30.0, 30.0);
        log.record_completion(here, 10);
        log.record_completion(here, 11);
        assert_eq!(log.pings(), [], "no ring on the minimap");
        assert_eq!(log.alerts().len(), 2);
        assert!(log
            .alerts()
            .iter()
            .all(|alert| alert.kind == AlertKind::Completion && alert.at == here));
        assert_eq!(log.next_jump(), Some(here));
        // Two completions nearby do not hold back a strike there.
        assert!(log.record_strike(&style.alerts, EntityId(1), AlertKind::Unit, here, (12, 12)));
        let life = style.alerts.completion.life_ticks;
        log.prune(&style, 11 + life - 1);
        assert_eq!(
            log.alerts()
                .iter()
                .filter(|alert| alert.kind == AlertKind::Completion)
                .count(),
            1
        );
        log.prune(&style, 11 + life);
        assert!(log
            .alerts()
            .iter()
            .all(|alert| alert.kind != AlertKind::Completion));
    }

    #[test]
    fn pings_alerts_and_flashes_end_on_their_ticks() {
        let style = style();
        let mut log = AlertLog::default();
        log.record_strike(
            &style.alerts,
            EntityId(5),
            AlertKind::Unit,
            Vec2::ZERO,
            (10, 10),
        );
        assert!(log.flashes(EntityId(5), 10 + style.flash_ticks - 1, style.flash_ticks));
        assert!(!log.flashes(EntityId(5), 10 + style.flash_ticks, style.flash_ticks));
        log.prune(&style, 10 + style.alerts.attack.ping_ticks - 1);
        assert_eq!(log.pings().len(), 1);
        log.prune(&style, 10 + style.alerts.attack.ping_ticks);
        assert_eq!(log.pings(), []);
        assert_eq!(log.alerts().len(), 1);
        log.prune(&style, 10 + style.alerts.attack.life_ticks);
        assert_eq!(log.alerts(), []);
    }
}
