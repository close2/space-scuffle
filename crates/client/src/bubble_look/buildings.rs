//! What a still bubble tells of a building: its tile, its gauge, its power and its finished work.
//!
//! # Responsibility
//! - [`BuildingCues`] is the authored data of these cues, a part of `bubble_stills.ron`.
//! - [`OwnBuilding`] is what the viewer's own view tells of its own building beyond the snapshot:
//!   whether it could work, works, morphs, recharges a warp or stands without power.
//! - [`StillTrack::observed_building`] notes the tick a job, a morph or the building itself was
//!   finished, for the one short event that says so.
//!
//! # Invariants
//! - Another player's building tells only what the snapshot shows of every building: that it is
//!   being raised and how far, and that it was finished. Its queue and its power stay unknown.
//! - The gauge's level is the record's published progress, which the uniform carries in every look,
//!   so a producing building writes its material no more often than in the video look.

use bevy::math::Vec2;
use serde::Deserialize;
use sim_types::player_view::{CommandSubject, QueuedItem};
use sim_types::{
    AnimState, BubbleRenderInstance, EntityId, PlayerView, ShapeKind, Tick, UnitTypeId,
};

use super::{check, still_sign, BubbleStillsError, LinearRgb, StillTrack};
use crate::battle_hud::catalog::CommandCatalog;

/// Ticks after its end during which a building's finished work still shows.
pub(super) const FINISH_TICKS: u32 = 16;

/// The cues of a building, alike in the three looks. Lengths are radii of its bubble.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BuildingCues {
    /// Half the tile's width and height.
    pub tile: (f32, f32),
    /// How far its corners are cut, along both sides together.
    pub corner: f32,
    /// Radius of the tile that the edge of the still's view circle reaches.
    pub fill: f32,
    /// Width of the gauge around the tile.
    pub gauge: f32,
    /// Colour of the gauge while the building morphs.
    pub morph_color: LinearRgb,
    /// Being raised: opacity of the part that does not stand yet.
    pub ghost: f32,
    /// Finished work: how far the light runs out from the tile.
    pub finish: f32,
    /// Without power: share of its light the picture loses.
    pub unpowered_dim: f32,
}

impl BuildingCues {
    /// How far `at` lies outside the tile, negative inside (`still_tile`); both in radii, `at` from
    /// the bubble's middle along the screen's axes.
    pub(super) fn tile_edge(&self, at: Vec2) -> f32 {
        let past = at.abs() - Vec2::from(self.tile);
        past.max_element()
            .max((past.x + past.y + self.corner) * std::f32::consts::FRAC_1_SQRT_2)
    }

    /// Checks every value's range.
    pub(super) fn validate(&self) -> Result<(), BubbleStillsError> {
        for (name, value, min, max) in [
            ("tile.0", self.tile.0, 0.5, 1.0),
            ("tile.1", self.tile.1, 0.5, 1.0),
            ("corner", self.corner, 0.0, 1.0),
            ("fill", self.fill, 0.4, 1.4),
            ("gauge", self.gauge, 0.0, 0.3),
            ("ghost", self.ghost, 0.0, 1.0),
            ("finish", self.finish, 0.0, 0.6),
            ("unpowered_dim", self.unpowered_dim, 0.0, 1.0),
        ] {
            check(value, min, max, || format!("cues.buildings.{name}"))?;
        }
        Ok(())
    }
}

/// What the viewer's own view tells of its own building.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct OwnBuilding {
    /// Its [`still_sign`] bits.
    pub signs: u32,
    /// Tick its front job ends at if nothing holds it up.
    pub ends: Option<Tick>,
    /// Ticks until its warp is ready again.
    pub recharges: Option<u32>,
}

impl OwnBuilding {
    /// The state of the viewer's completed building `id` of type `kind` in `view`, whose lists are
    /// sorted; `unpowered` lists its buildings without power by ID.
    #[must_use]
    pub fn of(
        view: &PlayerView,
        commands: &CommandCatalog,
        unpowered: &[EntityId],
        id: EntityId,
        kind: UnitTypeId,
    ) -> Self {
        let front = view
            .queues
            .binary_search_by_key(&id, |queue| queue.entity)
            .ok()
            .and_then(|index| view.jobs.get(view.queues[index].first_job as usize));
        let gate = view.warp_gates.iter().find(|gate| gate.entity == id);
        let recharges = gate.map(|gate| gate.charge_ticks).filter(|left| *left > 0);
        // Larva are born and turned without the hall, so a hall that breeds them never idles.
        let could_work =
            gate.is_some() || view.larva_spawner(id).is_none() && offers_work(view, commands, kind);
        let bits = [
            (still_sign::GAUGE, front.is_some() || could_work),
            (still_sign::WORKS, front.is_some()),
            (
                still_sign::MORPHS,
                front.is_some_and(|job| matches!(job.item, QueuedItem::Morph(_))),
            ),
            (still_sign::UNPOWERED, unpowered.binary_search(&id).is_ok()),
        ];
        Self {
            signs: bits
                .into_iter()
                .filter_map(|(bit, set)| set.then_some(bit))
                .sum(),
            ends: front.map(|job| Tick(view.tick.0.saturating_add(job.remaining_ticks))),
            recharges,
        }
    }
}

/// Whether a building of type `kind` could train or research something now but for its price.
fn offers_work(view: &PlayerView, commands: &CommandCatalog, kind: UnitTypeId) -> bool {
    let Some(kind) = commands.archetype(kind) else {
        return false;
    };
    let free = |subject: CommandSubject| {
        view.options
            .binary_search_by_key(&subject, |option| option.subject)
            .is_ok_and(|index| view.options[index].lock.is_none())
    };
    kind.trains
        .iter()
        .any(|unit| free(CommandSubject::Train(*unit)))
        || kind
            .researches
            .iter()
            .any(|upgrade| free(CommandSubject::Research(*upgrade)))
}

impl StillTrack {
    /// The track after `record`, a building's, is presented at `presented`: whether it was
    /// finished or finished a job, and the recharge of its warp.
    #[must_use]
    pub(super) fn observed_building(
        self,
        record: &BubbleRenderInstance,
        own: OwnBuilding,
        presented: Tick,
    ) -> Self {
        let raising = record.anim_state == AnimState::Constructing;
        let due = |end: Tick| end.0 <= presented.0.saturating_add(1);
        let delivered = self.job.is_some_and(due) && !own.ends.is_some_and(due);
        let progress = if self.raising && !raising || delivered {
            Some((presented, 1))
        } else {
            own.recharges.map_or(self.progress, |left| {
                Some(recharge(self.progress, presented, left))
            })
        };
        Self {
            raising,
            job: own.ends,
            progress,
            ..self
        }
    }
}

/// The lanes of a recharge with `left` ticks to go: `held` while its end stays, stretched or cut
/// from the same start when the recharge ran faster or stood still.
fn recharge(held: Option<(Tick, u16)>, presented: Tick, left: u32) -> (Tick, u16) {
    /// Ticks the end may drift before the lanes follow: each change writes the material.
    const DRIFT: u32 = 6;
    let end = Tick(presented.0.saturating_add(left));
    let length = |ticks: u32| u16::try_from(ticks.max(1)).unwrap_or(u16::MAX);
    match held {
        Some((old, ticks)) if ticks > 1 && old.0 > presented.0 => {
            if old.0.abs_diff(end.0) <= DRIFT {
                return (old, ticks);
            }
            let start = old.0.saturating_sub(u32::from(ticks));
            (end, length(end.0.saturating_sub(start)))
        }
        _ => (end, length(left)),
    }
}

/// Whether `record` is a building's.
pub(super) const fn is_building(record: &BubbleRenderInstance) -> bool {
    matches!(record.shape, ShapeKind::BuildingDome { .. })
}

#[cfg(test)]
#[allow(
    clippy::expect_used,
    reason = "a failed test is a panic; each message states what it relies on"
)]
mod tests {
    use super::*;
    use sim_types::player_view::{
        CommandOptionView, LarvaSpawnerView, QueuedJobView, StructureQueueView, WarpGateView,
    };

    const HALL: EntityId = EntityId(4);

    /// A type that trains, the session's commands, and a view that offers `lock`ed training of it.
    fn offered(
        lock: Option<sim_types::player_view::OptionLock>,
    ) -> (UnitTypeId, CommandCatalog, PlayerView) {
        let shipped = sim_fixtures::shipped_catalogs();
        let commands = CommandCatalog::build(&shipped.units, &shipped.upgrades, |_| None);
        let (kind, product) = shipped
            .units
            .archetypes()
            .find_map(|kind| {
                let product = *commands.archetype(kind.unit_type_id)?.trains.first()?;
                Some((kind.unit_type_id, product))
            })
            .expect("the catalog ships a producer");
        let view = PlayerView {
            tick: Tick(100),
            options: vec![CommandOptionView {
                subject: CommandSubject::Train(product),
                lock,
                minerals: 0,
                gas: 0,
                supply: sim_types::Supply::whole(0),
                count: 1,
            }],
            ..PlayerView::default()
        };
        (kind, commands, view)
    }

    fn with_job(view: PlayerView, item: QueuedItem, remaining_ticks: u32) -> PlayerView {
        PlayerView {
            queues: vec![StructureQueueView {
                entity: HALL,
                first_job: 0,
                job_count: 1,
                exit_blocked: false,
                supply_blocked: false,
            }],
            jobs: vec![QueuedJobView {
                item,
                remaining_ticks,
                total_ticks: 300,
                running: true,
            }],
            ..view
        }
    }

    #[test]
    fn only_a_building_that_could_work_now_shows_that_it_idles() {
        let (kind, commands, view) = offered(None);
        let of = |view: &PlayerView| OwnBuilding::of(view, &commands, &[], HALL, kind);
        assert_eq!(of(&view).signs, still_sign::GAUGE, "it waits for an order");
        let (_, _, locked) = offered(Some(sim_types::player_view::OptionLock::TierLocked));
        assert_eq!(of(&locked), OwnBuilding::default(), "nothing to order");
        let breeds = PlayerView {
            larva_spawners: vec![LarvaSpawnerView {
                entity: HALL,
                larva: 3,
                natural_cap: 3,
                injects: 0,
                inject_larva: 0,
                spawn_remaining_ticks: 0,
                spawn_total_ticks: 268,
                inject_remaining_ticks: 0,
                releasing: 0,
            }],
            ..view.clone()
        };
        assert_eq!(of(&breeds), OwnBuilding::default(), "its larva work");
        let dark = OwnBuilding::of(&view, &commands, &[HALL], HALL, kind);
        assert_eq!(dark.signs, still_sign::GAUGE | still_sign::UNPOWERED);

        let training = with_job(view.clone(), QueuedItem::Unit(kind), 40);
        assert_eq!(of(&training).signs, still_sign::GAUGE | still_sign::WORKS);
        assert_eq!(of(&training).ends, Some(Tick(140)));
        let morphing = with_job(view, QueuedItem::Morph(kind), 40);
        assert_ne!(of(&morphing).signs & still_sign::MORPHS, 0);
        let gate = PlayerView {
            warp_gates: vec![WarpGateView {
                entity: HALL,
                charge_ticks: 50,
                unpowered: false,
            }],
            ..locked
        };
        assert_eq!(of(&gate).signs, still_sign::GAUGE);
        assert_eq!(of(&gate).recharges, Some(50));
    }

    fn building(anim_state: AnimState) -> BubbleRenderInstance {
        BubbleRenderInstance {
            shape: ShapeKind::BuildingDome {
                footprint_w: 3,
                footprint_h: 3,
                shape: sim_types::FootprintShape::full(3, 3),
            },
            anim_state,
            ..super::super::tests::record()
        }
    }

    /// The track after each `(tick, state, end of the front job)` in turn.
    fn track(steps: &[(u32, AnimState, Option<u32>)]) -> StillTrack {
        steps
            .iter()
            .fold(StillTrack::NEW, |track, (tick, state, ends)| {
                let own = OwnBuilding {
                    ends: ends.map(Tick),
                    ..OwnBuilding::default()
                };
                track.observed_building(&building(*state), own, Tick(*tick))
            })
    }

    #[test]
    fn finished_work_shows_once_and_cancelled_or_blocked_work_never() {
        use AnimState::{Constructing, Idle};
        let finished = |tick| Some((Tick(tick), 1));
        let delivered = track(&[(10, Idle, Some(12)), (11, Idle, Some(12)), (12, Idle, None)]);
        assert_eq!(delivered.progress, finished(12));
        let next = track(&[(11, Idle, Some(12)), (12, Idle, Some(300))]);
        assert_eq!(next.progress, finished(12), "the next job hides no end");
        let cancelled = track(&[(10, Idle, Some(90)), (11, Idle, None)]);
        assert_eq!(cancelled.progress, None);
        let blocked = track(&[
            (12, Idle, Some(12)),
            (13, Idle, Some(13)),
            (14, Idle, Some(14)),
        ]);
        assert_eq!(blocked.progress, None, "it waits for a free exit");
        let raised = track(&[(20, Constructing, None), (21, Idle, None)]);
        assert_eq!(raised.progress, finished(21));
        assert_eq!(track(&[(20, Idle, None), (21, Idle, None)]).progress, None);
    }

    #[test]
    fn a_recharge_keeps_its_lanes_while_it_runs_on_time() {
        let mut held = recharge(None, Tick(100), 400);
        assert_eq!(held, (Tick(500), 400));
        for tick in 101..500 {
            held = recharge(Some(held), Tick(tick), 500 - tick);
            assert_eq!(held, (Tick(500), 400), "it writes no material");
        }
        // Hurried by 20 ticks it ends earlier from the same start.
        assert_eq!(recharge(Some(held), Tick(200), 280), (Tick(480), 380));
    }
}
