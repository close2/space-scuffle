//! The middle column of the command panel: what the selected structures are making.
//!
//! # Responsibility
//! Owns [`QueuePanel`] and [`derive_queue`], the pure rule from the HUD's facts to rows of a queue,
//! a foundation's progress, a salvage's countdown (plan `2026-12-12-sc2-mechanic-gaps` D-11), or
//! a summary of several structures. Drawing belongs to
//! [`panels`](super::panels), and cancelling to [`actions`](super::actions).
//!
//! # How it fits
//! Production progress appears here and nowhere else (D-11), so the world view cannot show an
//! enemy's queue, and everything here comes from the viewer's own
//! [`PlayerView`](sim_types::PlayerView). The panel is refreshed with the card, on a change of the
//! model.
//!
//! # Invariants
//! - A row's `job_index` is its position in the structure's queue, as `CancelProduction` means it.
//! - Jobs beyond [`QueuePanel::listed`] are counted in `overflow`, never dropped silently.
//! - Refreshing allocates nothing once warm: text is rewritten only when its numbers change.

use std::fmt::Write;

use bevy::prelude::*;
use sim_types::{EntityId, QueuedItem, QueuedJobView};

use super::model::{HudModel, SelectedFact};

/// Most jobs the panel lists for one structure.
pub const QUEUE_ROWS: usize = 8;

/// Jobs the panel lists for a structure with one production line; one with more lists
/// [`QUEUE_ROWS`] (5.0.14's queue of 5, and of 8 with a Reactor).
pub const SINGLE_LINE_ROWS: usize = 5;

/// One job on show.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct QueueRow {
    /// What the job delivers.
    pub item: QueuedItem,
    /// Its position in the structure's queue.
    pub job_index: u32,
    /// Share done, from 0.0 to 1.0.
    pub progress: f32,
    /// Whether the job stands still: it waits for its turn, its supply, an exit or power.
    pub stands: bool,
}

/// One line of the summary of several structures.
#[derive(Debug, Default)]
pub struct StructureLine {
    entity: Option<EntityId>,
    jobs: u32,
    unpowered: bool,
    /// Cached display text.
    pub text: String,
}

/// The queue column, as of the latest change of the model.
#[derive(Resource, Debug, Default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "four independent facts of the queue column, each drawn on its own"
)]
pub struct QueuePanel {
    /// The one structure whose queue is listed, if any.
    pub structure: Option<EntityId>,
    /// Its jobs, front first.
    pub rows: [Option<QueueRow>; QUEUE_ROWS],
    /// Jobs listed at most: [`SINGLE_LINE_ROWS`], or all of `rows` beside a module.
    pub listed: usize,
    /// Units the structure trains at the same time: 1, and what the module beside it adds.
    pub training: usize,
    /// Cached names of what is being made, each once; the front job's while nothing runs.
    pub working: String,
    /// Whether a finished job is waiting for a free exit.
    pub exit_blocked: bool,
    /// Whether a job that could run now is waiting for supply, its countdown not started (plan
    /// `2026-11-23-production-queue` D-10).
    pub supply_blocked: bool,
    /// Whether the listed structure stands without power, so that its queue stands still.
    pub unpowered: bool,
    /// Cached "+N more" text, empty when every job is listed.
    pub overflow: String,
    /// The single selected foundation's share done, from 0.0 to 1.0.
    pub foundation: Option<f32>,
    /// Whether that foundation waits for a worker ([`SelectedFact::paused`]).
    pub foundation_paused: bool,
    /// The single selected salvaging structure's share of its salvage left, from 1.0 down to 0.0
    /// (plan `2026-12-12-sc2-mechanic-gaps` D-11).
    pub salvage: Option<f32>,
    overflow_count: usize,
    /// Retained lines, of which the first `line_count` are live.
    lines: Vec<StructureLine>,
    line_count: usize,
    seen_refills: u64,
}

impl QueuePanel {
    /// One line per selected structure with a queue, when more than one unit is selected.
    #[must_use]
    pub fn lines(&self) -> &[StructureLine] {
        &self.lines[..self.line_count]
    }

    /// Every growable buffer this panel retains, as `(name, address, capacity in elements)`.
    ///
    /// Evidence for the steady-state tests that a refresh reuses storage. Not part of the HUD's
    /// interface.
    #[doc(hidden)]
    pub fn retained_buffers(&self) -> impl Iterator<Item = (&'static str, usize, usize)> + '_ {
        [
            (
                "queue.overflow",
                self.overflow.as_ptr().addr(),
                self.overflow.capacity(),
            ),
            (
                "queue.working",
                self.working.as_ptr().addr(),
                self.working.capacity(),
            ),
            (
                "queue.lines",
                self.lines.as_ptr().addr(),
                self.lines.capacity(),
            ),
        ]
        .into_iter()
        .chain(self.lines.iter().map(|line| {
            (
                "queue.lines.text",
                line.text.as_ptr().addr(),
                line.text.capacity(),
            )
        }))
    }

    fn clear_rows(&mut self) {
        self.structure = None;
        self.rows = [None; QUEUE_ROWS];
        self.listed = SINGLE_LINE_ROWS;
        self.training = 1;
        self.working.clear();
        self.exit_blocked = false;
        self.supply_blocked = false;
        self.unpowered = false;
        self.overflow_count = 0;
        self.overflow.clear();
    }

    fn list_queue(&mut self, model: &HudModel, structure: EntityId) {
        let view = &model.view;
        let Some(queue) = view.queue_of(structure) else {
            return;
        };
        let jobs = view.jobs_of(queue);
        self.structure = Some(structure);
        self.exit_blocked = queue.exit_blocked;
        self.supply_blocked = queue.supply_blocked;
        self.unpowered = model.is_unpowered(structure);
        if let Some(module) = view.module_serving(structure) {
            self.listed = QUEUE_ROWS;
            self.training += usize::from(module.extra_lines);
        }
        let rows = self.rows.iter_mut().take(self.listed);
        for ((row, job), job_index) in rows.zip(jobs).zip(0_u32..) {
            let waits_for_exit = queue.exit_blocked && job.remaining_ticks == 0;
            *row = Some(QueueRow {
                item: job.item,
                job_index,
                progress: progress(job),
                stands: self.unpowered || !job.running || waits_for_exit,
            });
        }
        let at_work = jobs.iter().take_while(|job| job.running).count().max(1);
        for (position, job) in jobs.iter().take(at_work).enumerate() {
            if !jobs[..position].iter().any(|named| named.item == job.item) {
                if position > 0 {
                    self.working.push_str(", ");
                }
                self.working.push_str(item_label(model, job.item));
            }
        }
        let hidden = jobs.len().saturating_sub(self.listed);
        if hidden != self.overflow_count {
            self.overflow_count = hidden;
            self.overflow.clear();
            if hidden > 0 {
                let _ = write!(self.overflow, "+{hidden} more");
            }
        }
    }

    fn summarize(&mut self, model: &HudModel, facts: &[SelectedFact]) {
        self.line_count = 0;
        for fact in facts {
            let Some(queue) = model.view.queue_of(fact.id) else {
                continue;
            };
            if self.line_count == self.lines.len() {
                self.lines.push(StructureLine::default());
            }
            let line = &mut self.lines[self.line_count];
            let unpowered = model.is_unpowered(fact.id);
            if line.entity != Some(fact.id)
                || line.jobs != queue.job_count
                || line.unpowered != unpowered
            {
                line.entity = Some(fact.id);
                line.jobs = queue.job_count;
                line.unpowered = unpowered;
                line.text.clear();
                let _ = write!(
                    line.text,
                    "{}: {} queued",
                    model.catalog.label(fact.unit_type),
                    queue.job_count
                );
                if unpowered {
                    line.text.push_str(", no power");
                }
            }
            self.line_count += 1;
        }
    }
}

/// The share of `job` that is done, from 0.0 to 1.0.
#[must_use]
pub fn progress(job: &QueuedJobView) -> f32 {
    #[expect(
        clippy::cast_precision_loss,
        reason = "tick counts of a job are far below f32's exact range"
    )]
    let (done, total) = (
        job.total_ticks.saturating_sub(job.remaining_ticks) as f32,
        job.total_ticks.max(1) as f32,
    );
    done / total
}

/// The display name of what `item` delivers.
#[must_use]
pub fn item_label(model: &HudModel, item: QueuedItem) -> &str {
    match item {
        // A structure's morph shows the structure it becomes (plan
        // `2026-12-02-morphs-larva-warpin-power` D-6).
        QueuedItem::Unit(unit_type) | QueuedItem::Morph(unit_type) => {
            model.catalog.label(unit_type)
        }
        QueuedItem::Research(upgrade) => model
            .catalog
            .upgrade(upgrade)
            .map_or("", |upgrade| upgrade.label.as_str()),
    }
}

/// Fills `panel` for the selection described by `facts`. Pure, so it is tested without Bevy.
pub fn derive_queue(model: &HudModel, facts: &[SelectedFact], panel: &mut QueuePanel) {
    panel.clear_rows();
    panel.foundation = None;
    panel.foundation_paused = false;
    panel.salvage = None;
    panel.line_count = 0;
    if !model.orders_open {
        return;
    }
    match facts {
        [] => {}
        [single] if single.foundation => {
            panel.foundation = Some(single.build_progress);
            panel.foundation_paused = single.paused;
        }
        [single] if model.view.salvage(single.id).is_some() => {
            panel.salvage = model.view.salvage(single.id).map(|salvage| {
                f32::from(salvage.remaining_ticks) / f32::from(salvage.total_ticks.max(1))
            });
        }
        [single] => panel.list_queue(model, single.id),
        several => panel.summarize(model, several),
    }
}

/// Keeps [`QueuePanel`] in step with the model.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
pub fn refresh_queue_panel(model: Res<'_, HudModel>, mut panel: ResMut<'_, QueuePanel>) {
    if panel.seen_refills != model.refills() {
        panel.seen_refills = model.refills();
        derive_queue(&model, model.selected_facts(), &mut panel);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim_types::{StructureQueueView, UnitTypeId};

    const STRUCTURE: EntityId = EntityId(7);
    const OTHER: EntityId = EntityId(9);
    const ITEM: QueuedItem = QueuedItem::Unit(UnitTypeId(3));

    fn job(remaining_ticks: u32) -> QueuedJobView {
        QueuedJobView {
            item: ITEM,
            remaining_ticks,
            total_ticks: 100,
            running: false,
        }
    }

    fn model_with_jobs(count: u32) -> HudModel {
        let mut model = HudModel::default();
        model.orders_open = true;
        model.view.jobs = (0..count).map(|index| job(100 - index)).collect();
        model.view.queues = vec![StructureQueueView {
            entity: STRUCTURE,
            first_job: 0,
            job_count: count,
            exit_blocked: true,
            supply_blocked: true,
        }];
        model
    }

    fn fact(id: EntityId, foundation: bool) -> SelectedFact {
        SelectedFact {
            id,
            unit_type: UnitTypeId(1),
            foundation,
            build_progress: 0.25,
            paused: false,
            stance_cannot_move: false,
        }
    }

    #[test]
    fn a_single_structure_lists_its_jobs_in_order() {
        let model = model_with_jobs(2);
        let mut panel = QueuePanel::default();
        derive_queue(&model, &[fact(STRUCTURE, false)], &mut panel);
        assert_eq!(panel.structure, Some(STRUCTURE));
        assert!(panel.exit_blocked);
        assert!(panel.supply_blocked);
        let shown = |row: Option<QueueRow>| row.map(|row| (row.job_index, row.progress));
        assert_eq!(shown(panel.rows[0]), Some((0, 0.0)));
        assert_eq!(shown(panel.rows[1]), Some((1, 0.01)));
        assert_eq!(panel.rows[2], None);
        assert_eq!(panel.overflow, "");
    }

    #[test]
    fn jobs_past_the_rows_are_counted() {
        let model = model_with_jobs(8);
        let mut panel = QueuePanel::default();
        derive_queue(&model, &[fact(STRUCTURE, false)], &mut panel);
        assert!(panel.rows[..SINGLE_LINE_ROWS].iter().all(Option::is_some));
        assert_eq!(panel.rows[SINGLE_LINE_ROWS], None);
        assert_eq!(panel.overflow, "+3 more");

        derive_queue(&model_with_jobs(5), &[fact(STRUCTURE, false)], &mut panel);
        assert_eq!(panel.overflow, "");
    }

    /// Beside a module the panel lists the longer queue, names both units in work once each, and
    /// marks as standing exactly the jobs that do not run.
    #[test]
    fn a_module_lists_more_jobs_and_shows_two_at_work() {
        let mut model = model_with_jobs(9);
        for job in &mut model.view.jobs[..2] {
            job.running = true;
        }
        model.view.module_links = vec![sim_types::ModuleLinkView {
            module: OTHER,
            serves: Some(STRUCTURE),
            extra_lines: 1,
        }];
        let mut panel = QueuePanel::default();
        derive_queue(&model, &[fact(STRUCTURE, false)], &mut panel);
        assert_eq!((panel.training, panel.listed), (2, QUEUE_ROWS));
        assert_eq!(panel.overflow, "+1 more");
        let stands: Vec<bool> = panel.rows.iter().flatten().map(|row| row.stands).collect();
        assert_eq!(stands, [false, false, true, true, true, true, true, true]);
        // One of the two is done and waits for its exit: only that one stands.
        model.view.jobs[0].remaining_ticks = 0;
        derive_queue(&model, &[fact(STRUCTURE, false)], &mut panel);
        assert!(panel.rows[0].is_some_and(|row| row.stands));
        assert!(panel.rows[1].is_some_and(|row| !row.stands));

        model.view.module_links.clear();
        derive_queue(&model, &[fact(STRUCTURE, false)], &mut panel);
        assert_eq!((panel.training, panel.listed), (1, SINGLE_LINE_ROWS));
        assert_eq!(panel.overflow, "+4 more");
    }

    #[test]
    fn a_structure_with_no_queue_lists_nothing() {
        let model = model_with_jobs(1);
        let mut panel = QueuePanel::default();
        derive_queue(&model, &[fact(OTHER, false)], &mut panel);
        assert_eq!(panel.structure, None);
        assert!(panel.rows.iter().all(Option::is_none));
    }

    /// Plan `2026-12-12-sc2-mechanic-gaps` D-11: a salvaging structure shows the share of its
    /// salvage left and no rows.
    #[test]
    fn a_salvaging_structure_shows_its_countdown_and_no_rows() {
        let mut model = model_with_jobs(1);
        model.view.salvages = vec![sim_types::SalvageView {
            entity: STRUCTURE,
            remaining_ticks: 22,
            total_ticks: 88,
        }];
        let mut panel = QueuePanel::default();
        derive_queue(&model, &[fact(STRUCTURE, false)], &mut panel);
        assert_eq!(panel.salvage, Some(0.25));
        assert_eq!(panel.structure, None);
        derive_queue(&model, &[fact(OTHER, false)], &mut panel);
        assert_eq!(panel.salvage, None, "another structure is not salvaging");
    }

    #[test]
    fn a_foundation_shows_its_progress_and_no_rows() {
        let model = model_with_jobs(1);
        let mut panel = QueuePanel::default();
        derive_queue(&model, &[fact(STRUCTURE, true)], &mut panel);
        assert_eq!(panel.foundation, Some(0.25));
        assert_eq!(panel.structure, None);
        assert!(!panel.foundation_paused);
        let waiting = SelectedFact {
            paused: true,
            ..fact(STRUCTURE, true)
        };
        derive_queue(&model, &[waiting], &mut panel);
        assert!(panel.foundation_paused, "no builder works at it");
        derive_queue(&model, &[fact(OTHER, false)], &mut panel);
        assert!(!panel.foundation_paused, "another structure is selected");
    }

    #[test]
    fn several_structures_show_counts_rather_than_rows() {
        let model = model_with_jobs(3);
        let mut panel = QueuePanel::default();
        derive_queue(
            &model,
            &[fact(STRUCTURE, false), fact(OTHER, false)],
            &mut panel,
        );
        assert_eq!(panel.structure, None);
        assert!(panel.rows.iter().all(Option::is_none));
        assert_eq!(panel.lines().len(), 1);
        assert!(panel.lines()[0].text.ends_with(": 3 queued"));
    }

    #[test]
    fn a_closed_match_shows_no_queue() {
        let mut model = model_with_jobs(1);
        model.orders_open = false;
        let mut panel = QueuePanel::default();
        derive_queue(&model, &[fact(STRUCTURE, false)], &mut panel);
        assert_eq!(panel.structure, None);
    }

    #[test]
    fn a_job_of_no_length_counts_as_done_without_dividing_by_zero() {
        let job = QueuedJobView {
            item: ITEM,
            remaining_ticks: 0,
            total_ticks: 0,
            running: true,
        };
        assert_eq!(progress(&job), 0.0);
    }
}
