//! Everything the HUD draws, refreshed only when what it depends on changes.
//!
//! # Responsibility
//! Owns [`HudModel`]: one viewer's [`PlayerView`], the session's [`CommandCatalog`], the selection
//! summarized by type, and display text cached as strings.
//!
//! # How it fits
//! [`refresh_hud_model`] runs in `PreparePresentation`, after the tick driver and scene sync, and
//! the panels read the result on the next frame. This is the only place the HUD reads the world.
//!
//! # Invariants
//! - `view` holds only what its viewer may know, because `sim_core` wrote it.
//! - The selection summary is rebuilt from the presented snapshot, so it never names a unit the
//!   scene does not hold.
//! - A frame on which neither tick, viewer nor selection changed rewrites nothing and allocates
//!   nothing. A rewrite reuses every retained buffer.
//! - [`HudModel::selected_facts`] holds the selection in its order, less any unit not presented.

use std::fmt::Write;

use bevy::prelude::*;
use sim_types::snapshot::{BubbleRenderInstance, PlayerStatusView};
use sim_types::{
    AnimState, EntityId, HangarView, PlayerId, PlayerView, QueuedItem, Tick, UnitTypeId,
};

use super::catalog::CommandCatalog;
use super::feed::BattleFeed;
use crate::battle_input::command_mode::orders_open;
use crate::battle_pipeline::clock::SIM_TICK_PERIOD;
use crate::battle_pipeline::commands::SessionGeneration;
use crate::battle_pipeline::session::BattleSession;
use crate::battle_presentation::BattlePresentation;
use crate::battle_selection::BattleSelection;
use crate::bubble_shader::FlipbookRegistry;
use crate::media::ClientMediaStatus;

/// Selected units of one type.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SelectionGroup {
    /// The type all of these units share.
    pub unit_type: UnitTypeId,
    /// How many are selected.
    pub count: usize,
    /// Cached display text.
    pub label: String,
}

/// One selected unit, as the command card and the queue panel read it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SelectedFact {
    /// The unit.
    pub id: EntityId,
    /// Its catalog identity.
    pub unit_type: UnitTypeId,
    /// Whether it is an unfinished structure, read from its presented action.
    pub foundation: bool,
    /// A foundation's share done, from 0.0 to 1.0, and otherwise 0.0.
    pub build_progress: f32,
}

/// The one unit a selection is looking at, for its name and bars.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FocusedUnit {
    /// Its catalog identity.
    pub unit_type: UnitTypeId,
    /// Health as a ratio of its maximum, from 0.0 to 1.0.
    pub health: f32,
    /// Shield as a ratio of its maximum, from 0.0 to 1.0. `None` for a unit of another player,
    /// and for a type with no shield.
    pub shield: Option<f32>,
    /// Its hangar's numbers, for one of the viewer's own hangar units only (plan
    /// `2026-12-01-death-spawns-and-hangar-commands` D-10): `PlayerView` holds no other
    /// player's hangar.
    pub hangar: Option<HangarView>,
    /// The morph its queue ends in, for one of the viewer's own structures only (plan
    /// `2026-12-02-morphs-larva-warpin-power` WP3; Q0177's default (a)): `PlayerView` holds no
    /// other player's queue.
    pub morph: Option<MorphFocus>,
}

/// The morph a focused structure is making: what it becomes and how far it has come.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MorphFocus {
    /// The archetype the structure becomes.
    pub target: UnitTypeId,
    /// The morph job's share done, from 0.0 to 1.0; 0.0 while a job ahead of it runs.
    pub progress: f32,
}

/// What the HUD draws, as of the latest refresh.
#[derive(Resource, Debug, Default)]
pub struct HudModel {
    /// What the viewer may know.
    pub view: PlayerView,
    /// Labels and capabilities of this session.
    pub catalog: CommandCatalog,
    /// Whose HUD this is. `None` until a battle is committed, and the HUD then draws no panels.
    pub viewer: Option<PlayerId>,
    /// Whether the match still takes orders.
    pub orders_open: bool,
    /// The single selected or inspected unit, if there is exactly one.
    pub focus: Option<FocusedUnit>,
    /// Cached bank and supply text, rewritten only when its numbers change.
    pub resource_line: String,
    /// Cached match clock, rewritten only when its seconds change.
    pub clock_line: String,
    /// Cached members line of the focused hangar unit (plan
    /// `2026-12-01-death-spawns-and-hangar-commands` D-10), rewritten only when one of its
    /// numbers changes; empty when the focus has no hangar of the viewer's.
    pub hangar_line: String,
    /// The focused hangar's type and numbers `hangar_line` was written for.
    shown_hangar: Option<(UnitTypeId, HangarView)>,
    /// Cached "Morphing into <target>" line of the focused structure's morph (plan
    /// `2026-12-02-morphs-larva-warpin-power` WP3), rewritten only when the target changes;
    /// empty when the focus is not morphing.
    pub morph_line: String,
    /// The target `morph_line` was written for.
    shown_morph: Option<UnitTypeId>,
    generation: Option<SessionGeneration>,
    /// Viewer and tick `view` was written for.
    written: Option<(PlayerId, u32)>,
    last_selection: Vec<EntityId>,
    last_inspected: Option<EntityId>,
    /// Retained slots, of which the first `group_count` are live.
    groups: Vec<SelectionGroup>,
    group_count: usize,
    /// Scratch list of selected types, sorted during a rebuild.
    selected_types: Vec<UnitTypeId>,
    /// The selection, unit by unit.
    facts: Vec<SelectedFact>,
    /// How many times the selection has changed.
    selection_changes: u64,
    shown_status: Option<PlayerStatusView>,
    shown_seconds: Option<u64>,
    refills: u64,
}

impl HudModel {
    /// One entry per distinct selected type, sorted by type.
    #[must_use]
    pub fn selection_groups(&self) -> &[SelectionGroup] {
        &self.groups[..self.group_count]
    }

    /// One fact per selected unit the scene holds. Empty for an inspected enemy.
    #[must_use]
    pub fn selected_facts(&self) -> &[SelectedFact] {
        &self.facts
    }

    /// How many times this model has been rewritten: the change detection of what derives from it.
    #[must_use]
    pub const fn refills(&self) -> u64 {
        self.refills
    }

    /// How many times the selection has changed, so a reader can tell that from a new tick.
    #[must_use]
    pub const fn selection_changes(&self) -> u64 {
        self.selection_changes
    }

    /// Every growable buffer this model retains, as `(name, address, capacity in elements)`.
    ///
    /// Evidence for the steady-state tests that a refresh reuses storage: the list is the same on
    /// every frame that does not grow a buffer. Not part of the HUD's interface.
    #[doc(hidden)]
    pub fn retained_buffers(&self) -> impl Iterator<Item = (&'static str, usize, usize)> + '_ {
        // Strings and vectors alike: the name, where the storage starts, and how much it holds.
        macro_rules! buffer {
            ($name:literal, $storage:expr) => {
                ($name, $storage.as_ptr().addr(), $storage.capacity())
            };
        }
        let view = &self.view;
        [
            buffer!("hud.resource_line", self.resource_line),
            buffer!("hud.clock_line", self.clock_line),
            buffer!("hud.hangar_line", self.hangar_line),
            buffer!("hud.morph_line", self.morph_line),
            buffer!("hud.view.visibility", view.visibility),
            buffer!("hud.view.queues", view.queues),
            buffer!("hud.view.jobs", view.jobs),
            buffer!("hud.view.carriers", view.carriers),
            buffer!("hud.view.hangars", view.hangars),
            buffer!("hud.view.laden", view.laden),
            buffer!("hud.view.completed_types", view.completed_types),
            buffer!("hud.view.options", view.options),
            buffer!("hud.view.overclock_ready", view.overclock_ready),
            buffer!("hud.view.visible_nodes", view.visible_nodes),
            buffer!("hud.view.order_paths", view.order_paths),
            buffer!("hud.view.creep_generation", view.creep_generation),
            buffer!("hud.view.creep", view.creep),
            buffer!("hud.last_selection", self.last_selection),
            buffer!("hud.groups", self.groups),
            buffer!("hud.selected_types", self.selected_types),
            buffer!("hud.facts", self.facts),
        ]
        .into_iter()
        .chain(
            self.groups
                .iter()
                .map(|group| buffer!("hud.groups.label", group.label)),
        )
    }

    /// Whether the summary still describes `selection`.
    fn selection_is_current(&self, selection: &BattleSelection) -> bool {
        selection.ids() == self.last_selection && selection.inspected() == self.last_inspected
    }

    /// Catches the summary up with `selection` between two refreshes.
    ///
    /// A key that follows a click or a group recall can arrive before the next refresh, and it
    /// must meet the selection the player just made.
    pub fn sync_selection(
        &mut self,
        selection: &BattleSelection,
        bubbles: &[BubbleRenderInstance],
    ) {
        if !self.selection_is_current(selection) {
            self.rebuild_selection(selection, bubbles);
            self.refills += 1;
        }
    }

    /// Rewrites the cached lines whose numbers changed.
    fn rewrite_lines(&mut self) {
        let status = self.view.status;
        if self.shown_status != Some(status) {
            self.shown_status = Some(status);
            self.resource_line.clear();
            let _ = write!(
                self.resource_line,
                "Minerals {}    Gas {}    Supply {} / {}",
                status.minerals, status.gas, status.supply_used, status.supply_max
            );
        }
        let seconds = clock_seconds(self.view.tick);
        if self.shown_seconds != Some(seconds) {
            self.shown_seconds = Some(seconds);
            self.clock_line.clear();
            write_clock(&mut self.clock_line, seconds);
        }
    }

    /// Rebuilds the summary of `selection` from `bubbles`, which are sorted by entity ID.
    fn rebuild_selection(&mut self, selection: &BattleSelection, bubbles: &[BubbleRenderInstance]) {
        if !self.selection_is_current(selection) {
            self.selection_changes += 1;
        }
        self.last_selection.clear();
        self.last_selection.extend_from_slice(selection.ids());
        self.last_inspected = selection.inspected();
        self.facts.clear();
        self.facts.extend(selection.ids().iter().filter_map(|id| {
            let bubble = bubble_of(bubbles, *id)?;
            let foundation = bubble.anim_state == AnimState::Constructing;
            Some(SelectedFact {
                id: *id,
                unit_type: bubble.unit_type,
                foundation,
                build_progress: bubble
                    .build_or_queue_progress
                    .filter(|_| foundation)
                    .unwrap_or_default(),
            })
        }));
        self.selected_types.clear();
        self.selected_types.extend(
            selection
                .ids()
                .iter()
                .filter_map(|id| bubble_of(bubbles, *id))
                .map(|bubble| bubble.unit_type),
        );
        self.selected_types.sort_unstable();
        // PERFORMANCE RATIONALE:
        // Why: With units selected this runs on every tick, and a label is a heap string.
        // What: Slots outlive a rebuild, and a slot's text is rewritten only when its type or
        // count changed.
        // Trade-off: `group_count` must be respected, so readers go through `selection_groups`.
        self.group_count = 0;
        let mut start = 0;
        while let Some(&unit_type) = self.selected_types.get(start) {
            let run = self.selected_types[start..]
                .iter()
                .take_while(|candidate| **candidate == unit_type)
                .count();
            if self.group_count == self.groups.len() {
                self.groups.push(SelectionGroup::default());
            }
            let label = self.catalog.label(unit_type);
            let group = &mut self.groups[self.group_count];
            if group.unit_type != unit_type || group.count != run {
                group.unit_type = unit_type;
                group.count = run;
                group.label.clear();
                let _ = write!(group.label, "{run} × {label}");
            }
            self.group_count += 1;
            start += run;
        }
    }

    /// Points `focus` at the single selected or inspected unit, from `bubbles`.
    fn update_focus(&mut self, selection: &BattleSelection, bubbles: &[BubbleRenderInstance]) {
        let subject = match (selection.inspected(), selection.ids()) {
            (Some(id), _) => Some((id, true)),
            (None, [id]) => Some((*id, false)),
            (None, _) => None,
        };
        self.focus = subject.and_then(|(id, foreign)| {
            let bubble = bubble_of(bubbles, id)?;
            let shielded = self
                .catalog
                .archetype(bubble.unit_type)
                .is_some_and(|archetype| archetype.shielded);
            let hangar = (!foreign)
                .then(|| {
                    let hangars = &self.view.hangars;
                    hangars
                        .binary_search_by_key(&id, |hangar| hangar.entity)
                        .ok()
                        .map(|index| hangars[index])
                })
                .flatten();
            let morph = (!foreign).then(|| morph_of(&self.view, id)).flatten();
            Some(FocusedUnit {
                unit_type: bubble.unit_type,
                health: bubble.hp_ratio,
                shield: (shielded && !foreign).then_some(bubble.shield_ratio),
                hangar,
                morph,
            })
        });
        self.rewrite_hangar_line();
        self.rewrite_morph_line();
    }

    /// Rewrites `morph_line` when the focused structure's morph target changed: "Morphing into
    /// <target>", the target named by the catalog. Progress is drawn as a bar, not written.
    fn rewrite_morph_line(&mut self) {
        let shown = self
            .focus
            .and_then(|focus| focus.morph.map(|morph| morph.target));
        if shown == self.shown_morph {
            return;
        }
        self.shown_morph = shown;
        self.morph_line.clear();
        if let Some(target) = shown {
            let _ = write!(
                self.morph_line,
                "Morphing into {}",
                self.catalog.label(target)
            );
        }
    }

    /// Rewrites `hangar_line` when the focused hangar or one of its numbers changed (plan
    /// `2026-12-01-death-spawns-and-hangar-commands` D-10): "<member>s: 6 docked, 2 out, building
    /// 1 (40 %) · auto-build on". The member is named by the catalog.
    fn rewrite_hangar_line(&mut self) {
        let shown = self
            .focus
            .and_then(|focus| focus.hangar.map(|hangar| (focus.unit_type, hangar)));
        if shown == self.shown_hangar {
            return;
        }
        self.shown_hangar = shown;
        self.hangar_line.clear();
        let Some((unit_type, hangar)) = shown else {
            return;
        };
        let member = self
            .catalog
            .archetype(unit_type)
            .and_then(|archetype| archetype.hangar)
            .map_or("", |commands| self.catalog.label(commands.member));
        let _ = write!(
            self.hangar_line,
            "{member}s: {} docked, {} out",
            hangar.docked, hangar.launched
        );
        if hangar.queued > 0 {
            let percent =
                u32::from(hangar.build_progress) * 100 / u32::from(hangar.build_ticks.max(1));
            let _ = write!(
                self.hangar_line,
                ", building {} ({percent} %)",
                hangar.queued
            );
        }
        let switch = if hangar.auto_build { "on" } else { "off" };
        let _ = write!(self.hangar_line, " · auto-build {switch}");
    }
}

/// The morph the viewer's structure `id` is making, from its queue in `view`: the last job, when
/// it is a morph (plan `2026-12-02-morphs-larva-warpin-power` D-6).
fn morph_of(view: &PlayerView, id: EntityId) -> Option<MorphFocus> {
    let queue = view.queue_of(id)?;
    let job = view.jobs_of(queue).last()?;
    match job.item {
        QueuedItem::Morph(target) => Some(MorphFocus {
            target,
            progress: super::queue::progress(job),
        }),
        QueuedItem::Unit(_) | QueuedItem::Research(_) => None,
    }
}

/// Whole seconds of match time at `tick`.
pub(super) fn clock_seconds(tick: Tick) -> u64 {
    (SIM_TICK_PERIOD * tick.0).as_secs()
}

/// Appends `seconds` of match time to `line` as minutes and seconds.
pub(super) fn write_clock(line: &mut String, seconds: u64) {
    let _ = write!(line, "{}:{:02}", seconds / 60, seconds % 60);
}

/// Finds `id` in `bubbles`, which the simulation publishes sorted by entity ID.
fn bubble_of(bubbles: &[BubbleRenderInstance], id: EntityId) -> Option<&BubbleRenderInstance> {
    bubbles
        .binary_search_by_key(&id, |bubble| bubble.entity_id)
        .ok()
        .and_then(|index| bubbles.get(index))
}

// PERFORMANCE RATIONALE:
// Why: This runs every frame, while its inputs change at 25 Hz at most.
// What: Compare tick and selection, then refill retained buffers only on a change.
// Trade-off: A little state in exchange for a frame with no world access or allocation.
/// Brings [`HudModel`] up to date with the session and the selection.
///
/// O(S) in the selection on a frame without change. The focused unit's bars follow in
/// [`refresh_hud_focus`].
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
pub fn refresh_hud_model(
    session: Res<'_, BattleSession>,
    presentation: Res<'_, BattlePresentation>,
    selection: Res<'_, BattleSelection>,
    registry: Res<'_, FlipbookRegistry>,
    media: Res<'_, ClientMediaStatus>,
    mut model: ResMut<'_, HudModel>,
    mut feed: ResMut<'_, BattleFeed>,
) {
    let model = &mut *model;
    let Some(world) = session.world() else {
        model.viewer = None;
        return;
    };
    let generation = session.commands.generation();
    if model.generation != generation {
        model.generation = generation;
        model.written = None;
        model.shown_status = None;
        model.shown_seconds = None;
        model.catalog =
            CommandCatalog::build(&world.catalog, &world.upgrade_catalog, |unit_type| {
                media
                    .presentable(&registry, unit_type)
                    .err()
                    .map(|error| error.to_string())
            });
        feed.clear();
    }
    model.viewer = presentation.controlled;
    let Some(viewer) = model.viewer else {
        return;
    };
    let bubbles = session.frames.presented().bubbles.as_slice();
    let written = Some((viewer, world.current_tick));
    let tick_changed = model.written != written;
    if tick_changed {
        world.write_player_view(viewer, &mut model.view);
        crate::raised::lift_attack_snapshots(
            &mut model.view.attack_snapshots,
            session.raised_looks(),
            &world.map,
        );
        model.orders_open = orders_open(world);
        model.written = written;
        model.rewrite_lines();
    }
    if tick_changed || !model.selection_is_current(&selection) {
        model.rebuild_selection(&selection, bubbles);
        model.refills += 1;
    }
}

/// Points the panel at the single selected or inspected unit.
///
/// Runs after the fog, on its own, because the fog can end an inspection and the panel is drawn
/// from this on the next frame: a focus taken any earlier would show a hidden enemy for one frame.
/// O(log N) in the bubbles.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
pub fn refresh_hud_focus(
    session: Res<'_, BattleSession>,
    selection: Res<'_, BattleSelection>,
    mut model: ResMut<'_, HudModel>,
) {
    if model.viewer.is_some() {
        model.update_focus(&selection, &session.frames.presented().bubbles);
    } else {
        model.focus = None;
    }
}

#[cfg(test)]
mod tests {
    use super::HudModel;
    use sim_types::Supply;

    /// Plan `2026-12-05-half-unit-supply` D-9: the resource line shows half supply exactly, and
    /// is rewritten only when one of its numbers changes.
    #[test]
    fn the_resource_line_shows_halves_and_is_rewritten_only_on_change() {
        let mut model = HudModel::default();
        model.view.status.minerals = 50;
        model.view.status.supply_used = Supply::from_halves(25);
        model.view.status.supply_max = Supply::whole(200);
        model.rewrite_lines();
        assert_eq!(
            model.resource_line,
            "Minerals 50    Gas 0    Supply 12.5 / 200"
        );
        model.resource_line.clear();
        model.resource_line.push_str("unchanged");
        model.rewrite_lines();
        assert_eq!(model.resource_line, "unchanged", "no number changed");
        model.view.status.supply_used = Supply::whole(13);
        model.rewrite_lines();
        assert_eq!(
            model.resource_line,
            "Minerals 50    Gas 0    Supply 13 / 200"
        );
    }
}
