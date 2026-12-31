//! Client-side battle selection and control groups.
//!
//! # Responsibility
//! Owns which units the local player has selected. The simulation has no such concept: every
//! [`RenderSnapshot`](sim_types::RenderSnapshot) reports `selected: false`, so the selection lives
//! here and [`sync_live_battle_system`](crate::sync_live_battle_system) applies it to each bubble
//! it publishes.
//!
//! # Invariants
//! - [`BattleSelection::ids`] is sorted and unique, and holds only the local player's units.
//! - A unit of anyone else can be looked at through [`BattleSelection::inspected`] but never joins
//!   [`BattleSelection::ids`], so it cannot receive orders.
//! - Everything here names entities of one session and one owner. Entity IDs restart with each
//!   session, so a new generation or owner clears all of it.
//! - A unit that leaves the snapshot is forgotten everywhere, including control groups.
//! - A housed unit (inside a structure while it gathers, or inside the foundation it became,
//!   plan `2026-12-10-faction-construction` D-11) is in no selection; control groups keep
//!   it (plan `2026-11-24-hidden-harvesters` D-10, Q0108's default (a)). A recall copies the group,
//!   and the next pass of
//!   [`apply_battle_fog`](crate::battle_hud::fog::apply_battle_fog), which runs under every profile,
//!   drops its housed members again.
//! - A unit of anyone else that the fog hides stops being inspected, through
//!   [`apply_battle_fog`](crate::battle_hud::fog::apply_battle_fog).
//! - A selected unit that passes to another player's control (Neural Parasite, plan
//!   `2026-12-08-control-spells` D-11) leaves the selection on the frame the presented snapshot
//!   shows its new owner ([`BattleSelection::leave_unowned`]); its control groups keep it, as
//!   they keep a housed unit, so it is there again once control returns. Orders already skip a
//!   recipient the player does not own.
//! - A standing larva is selected with its spawner's other standing larva (plan
//!   `2026-12-15-swarm-playable` D-10, B-281; 5.0.14's conjoined larva selection): the
//!   `*_conjoined` operations read the conjoined groups from the viewer's `PlayerView`, and every
//!   other unit is its own group.

use bevy::prelude::*;
use sim_types::{BubbleRenderInstance, EntityId, PlayerId, PlayerView, ResourceNodeId};

use crate::battle_pipeline::commands::SessionGeneration;
use crate::input_bindings::CONTROL_GROUP_COUNT;
use crate::sound::cues::{Cue, Cues};

/// A thing of the map that is no entity, and so can be looked at but never ordered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MapObjectId {
    /// A watchtower, by its place in the map's list.
    Tower(usize),
    /// A mineral field or a gas geyser.
    Node(ResourceNodeId),
}

// PERFORMANCE RATIONALE:
// Why: Sync asks "is this unit selected?" for every bubble on every frame of a 400-unit battle.
// What: Sorted vectors answer by binary search, and their storage is reused between selections.
// Trade-off: Editing a selection pays O(S) to keep order, for O(N log S) frames with no allocation.
/// The local player's selection and control groups for the current session.
#[derive(Resource, Debug, Default)]
pub struct BattleSelection {
    generation: Option<SessionGeneration>,
    owner: Option<PlayerId>,
    selected: Vec<EntityId>,
    inspected: Option<EntityId>,
    /// See [`Self::map_object`].
    map_object: Option<MapObjectId>,
    /// See [`Self::choices`].
    choices: u64,
    groups: [Vec<EntityId>; CONTROL_GROUP_COUNT],
    /// The groups set, for their sound.
    cues: Cues,
}

impl BattleSelection {
    /// Clears everything if `generation` is not the session this selection belongs to.
    pub fn bind_generation(&mut self, generation: Option<SessionGeneration>) {
        if self.generation != generation {
            self.generation = generation;
            self.clear_all();
        }
    }

    /// Clears everything if `owner` is not the player this selection belongs to.
    pub fn bind_owner(&mut self, owner: Option<PlayerId>) {
        if self.owner != owner {
            self.owner = owner;
            self.clear_all();
        }
    }

    /// Whether this selection belongs to the session `generation` and its player `owner`.
    #[must_use]
    pub fn is_of(&self, generation: Option<SessionGeneration>, owner: Option<PlayerId>) -> bool {
        self.generation == generation && self.owner == owner
    }

    /// Puts `groups` in place of the control groups: those a closed game had in the same match.
    /// Leaves out what is not among the presented `bubbles` (sorted by entity, as the snapshot
    /// publishes them). A unit under another player's control stays, as in play
    /// ([`Self::leave_unowned`]).
    pub fn restore_groups(
        &mut self,
        groups: [Vec<EntityId>; CONTROL_GROUP_COUNT],
        bubbles: &[BubbleRenderInstance],
    ) {
        self.groups = groups;
        for group in &mut self.groups {
            group.sort_unstable();
            group.dedup();
            group.retain(|id| {
                let found = bubbles.binary_search_by_key(id, |bubble| bubble.entity_id);
                found.is_ok()
            });
        }
    }

    /// Every growable buffer this selection retains, as `(name, address, capacity in elements)`.
    ///
    /// Evidence for the steady-state tests that frames without a gesture leave storage alone. Not
    /// part of the selection's interface.
    #[doc(hidden)]
    pub fn retained_buffers(&self) -> impl Iterator<Item = (&'static str, usize, usize)> + '_ {
        std::iter::once((
            "selection.selected",
            self.selected.as_ptr().addr(),
            self.selected.capacity(),
        ))
        .chain(
            self.groups
                .iter()
                .map(|group| ("selection.groups", group.as_ptr().addr(), group.capacity())),
        )
    }

    /// Removes the selection and every control group.
    pub fn clear_all(&mut self) {
        self.clear();
        for group in &mut self.groups {
            group.clear();
        }
    }

    /// How many times the selection has been made or changed: every select, box, recall and
    /// Shift-click. A selected unit that drops out (killed, gone inside a structure or a carrier,
    /// taken by another player) or merges into another is not one, so the command card keeps its
    /// page and its keys then.
    #[must_use]
    pub const fn choices(&self) -> u64 {
        self.choices
    }

    /// How often a control group was set, for its sound.
    #[must_use]
    pub const fn cues(&self) -> &Cues {
        &self.cues
    }

    /// Removes the selection and keeps control groups.
    pub fn clear(&mut self) {
        self.choices += 1;
        self.selected.clear();
        self.inspected = None;
        self.map_object = None;
    }

    /// Selected units of the local player, sorted by ID.
    #[must_use]
    pub fn ids(&self) -> &[EntityId] {
        &self.selected
    }

    /// Unit of another player being looked at, if any.
    #[must_use]
    pub fn inspected(&self) -> Option<EntityId> {
        self.inspected
    }

    /// The watchtower or resource node being looked at, if any. Looking at it selects nothing.
    #[must_use]
    pub const fn map_object(&self) -> Option<MapObjectId> {
        self.map_object
    }

    /// Replaces the selection with `object` of the map, which is only looked at.
    pub fn inspect_map_object(&mut self, object: MapObjectId) {
        self.clear();
        self.map_object = Some(object);
    }

    /// Stops looking at a thing of the map, if at any. The selection and groups stay.
    pub fn leave_map_object(&mut self) {
        self.map_object = None;
    }

    /// Whether `id` should draw as selected.
    #[must_use]
    pub fn contains(&self, id: EntityId) -> bool {
        self.inspected == Some(id) || self.selected.binary_search(&id).is_ok()
    }

    /// Replaces the selection with the local player's unit `id`.
    pub fn select_only(&mut self, id: EntityId) {
        self.clear();
        self.selected.push(id);
    }

    /// Adds the local player's unit `id`, or removes it if it was selected.
    pub fn toggle(&mut self, id: EntityId) {
        self.choices += 1;
        self.inspected = None;
        self.map_object = None;
        match self.selected.binary_search(&id) {
            Ok(index) => {
                self.selected.remove(index);
            }
            Err(index) => self.selected.insert(index, id),
        }
    }

    /// Takes every unit out of the selection that `keep` refuses.
    pub fn keep(&mut self, mut keep: impl FnMut(EntityId) -> bool) {
        self.choices += 1;
        self.inspected = None;
        self.map_object = None;
        self.selected.retain(|&id| keep(id));
    }

    /// Replaces the selection with unit `id` of another player, which is only looked at.
    pub fn inspect(&mut self, id: EntityId) {
        self.clear();
        self.inspected = Some(id);
    }

    /// Stops looking at the unit of another player, if any. The selection and groups stay.
    pub fn stop_inspecting(&mut self) {
        self.inspected = None;
    }

    /// Adds the local player's units `ids` to the selection. Units that are all selected already
    /// (a Shift-box round nothing new) change nothing and are no choice.
    pub fn extend(&mut self, ids: impl IntoIterator<Item = EntityId>) {
        let before = self.selected.len();
        let looking = self.inspected.take().is_some() | self.map_object.take().is_some();
        self.selected.extend(ids);
        self.selected.sort_unstable();
        self.selected.dedup();
        if looking || self.selected.len() != before {
            self.choices += 1;
        }
    }

    /// Replaces the selection with the local player's unit `id` and the larva conjoined with it
    /// in `view` ([`conjoined`]; plan `2026-12-15-swarm-playable` D-10).
    pub fn select_conjoined(&mut self, id: EntityId, view: Option<&PlayerView>) {
        self.select_only(id);
        self.extend(conjoined(view, id));
    }

    /// Adds the local player's unit `id` with the larva conjoined with it in `view`, or removes
    /// them all if `id` was selected (Shift-click toggles the whole group, D-10).
    pub fn toggle_conjoined(&mut self, id: EntityId, view: Option<&PlayerView>) {
        if self.selected.binary_search(&id).is_ok() {
            self.choices += 1;
            self.inspected = None;
            self.map_object = None;
            for member in conjoined(view, id) {
                if let Ok(index) = self.selected.binary_search(&member) {
                    self.selected.remove(index);
                }
            }
        } else {
            self.extend(conjoined(view, id));
        }
    }

    /// Adds the local player's units `ids` with the larva conjoined with each in `view` (a box
    /// selection adds whole groups, D-10).
    pub fn extend_conjoined(&mut self, ids: &[EntityId], view: Option<&PlayerView>) {
        self.extend(ids.iter().flat_map(|&id| conjoined(view, id)));
    }

    /// Adds to the selection the larva conjoined with each selected unit in `view`, as after a
    /// control group's recall: the group's spawners may have spawned larva since (D-10).
    pub fn join_conjoined(&mut self, view: Option<&PlayerView>) {
        let Some(view) = view else {
            return;
        };
        let start = self.selected.len();
        for index in 0..start {
            let id = self.selected[index];
            self.selected.extend(view.conjoined_larva(id));
        }
        if self.selected.len() > start {
            self.selected.sort_unstable();
            self.selected.dedup();
        }
    }

    /// Stores the selection in control group `index`. An empty selection changes nothing.
    ///
    /// An `index` of [`CONTROL_GROUP_COUNT`] or more does nothing.
    pub fn assign_group(&mut self, index: usize) {
        if self.selected.is_empty() {
            return;
        }
        if let Some(group) = self.groups.get_mut(index) {
            group.clone_from(&self.selected);
            self.cues.give(Cue::Group);
        }
    }

    /// Adds the selection to control group `index`. The selection stays.
    ///
    /// An `index` of [`CONTROL_GROUP_COUNT`] or more does nothing.
    pub fn join_group(&mut self, index: usize) {
        if self.selected.is_empty() {
            return;
        }
        if let Some(group) = self.groups.get_mut(index) {
            self.cues.give(Cue::Group);
            group.extend_from_slice(&self.selected);
            group.sort_unstable();
            group.dedup();
        }
    }

    /// Replaces the selection with control group `index`. An empty group changes nothing.
    ///
    /// An `index` of [`CONTROL_GROUP_COUNT`] or more does nothing.
    pub fn recall_group(&mut self, index: usize) {
        let Some(group) = self.groups.get(index).filter(|group| !group.is_empty()) else {
            return;
        };
        self.choices += 1;
        self.selected.clone_from(group);
        self.inspected = None;
        self.map_object = None;
    }

    /// Members of control group `index`, sorted by ID.
    #[must_use]
    pub fn group(&self, index: usize) -> &[EntityId] {
        self.groups.get(index).map_or(&[], Vec::as_slice)
    }

    /// Removes the local player's unit `id` from the selection while it cannot be selected, and
    /// keeps it in every control group: a unit gone inside a structure to gather (plan
    /// `2026-11-24-hidden-harvesters` D-10). A unit not selected is left alone.
    pub fn leave(&mut self, id: EntityId) {
        if self.inspected == Some(id) {
            self.inspected = None;
        }
        if let Ok(index) = self.selected.binary_search(&id) {
            self.selected.remove(index);
        }
    }

    /// Removes from the selection each unit whose presented bubble in `bubbles` (sorted by
    /// entity, as the snapshot publishes them) is owned by another player than the one this
    /// selection belongs to, and keeps it in every control group (plan
    /// `2026-12-08-control-spells` D-11). A unit with no bubble is left to [`Self::forget`].
    pub fn leave_unowned(&mut self, bubbles: &[BubbleRenderInstance]) {
        let Some(owner) = self.owner else {
            return;
        };
        self.selected.retain(|id| {
            bubbles
                .binary_search_by_key(id, |bubble| bubble.entity_id)
                .ok()
                .and_then(|index| bubbles.get(index))
                .is_none_or(|bubble| bubble.owner == owner)
        });
    }

    /// Puts the merged unit of `merge` where either of its sources stood (plan
    /// `2026-12-15-hellbat-archon-battlecruiser` D-5, §10; 5.0.14's `BestUnit`): in the
    /// selection when a source was selected, and in every control group that held a source; the
    /// sources leave both. A merge of another player, or of units this selection never held,
    /// changes nothing. The lists stay sorted and without duplicates.
    pub fn take_merged(&mut self, merge: &sim_types::MergedView) {
        if self.owner != Some(merge.owner) {
            return;
        }
        if self.inspected.is_some_and(|id| merge.sources.contains(&id)) {
            self.inspected = None;
        }
        replace_sources(&mut self.selected, merge);
        for group in &mut self.groups {
            replace_sources(group, merge);
        }
    }

    /// Removes a unit that has left the battle from the selection and every control group.
    pub fn forget(&mut self, id: EntityId) {
        if self.inspected == Some(id) {
            self.inspected = None;
        }
        if let Ok(index) = self.selected.binary_search(&id) {
            self.selected.remove(index);
        }
        for group in &mut self.groups {
            if let Ok(index) = group.binary_search(&id) {
                group.remove(index);
            }
        }
    }
}

/// Removes `merge`'s sources from the sorted list `ids` and, if it held either, inserts the merged
/// unit in order (once).
fn replace_sources(ids: &mut Vec<EntityId>, merge: &sim_types::MergedView) {
    let before = ids.len();
    ids.retain(|id| !merge.sources.contains(id));
    if ids.len() != before {
        if let Err(index) = ids.binary_search(&merge.into) {
            ids.insert(index, merge.into);
        }
    }
}

/// `id` and the standing larva conjoined with it in `view` (plan `2026-12-15-swarm-playable`
/// D-10): every larva of its spawner when `view` lists `id` as a larva, otherwise `id` alone.
/// Without a view (no viewer's HUD) every unit is its own group.
pub fn conjoined(view: Option<&PlayerView>, id: EntityId) -> impl Iterator<Item = EntityId> + '_ {
    let group = view.filter(|view| view.larva_of(id).is_some());
    group
        .into_iter()
        .flat_map(move |view| view.conjoined_larva(id))
        .chain(group.is_none().then_some(id))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(values: &[u32]) -> Vec<EntityId> {
        values.iter().copied().map(EntityId).collect()
    }

    /// Plan `2026-12-15-hellbat-archon-battlecruiser` §10: the merged unit replaces either
    /// source in the selection and in each control group that held one; a group without a source
    /// and another player's merge change nothing.
    #[test]
    fn a_merged_unit_takes_its_sources_places() {
        let owner = PlayerId(0);
        let mut selection = BattleSelection::default();
        selection.bind_owner(Some(owner));
        selection.extend(ids(&[2, 4, 7]));
        selection.assign_group(0);
        selection.clear();
        selection.extend(ids(&[7]));
        selection.assign_group(1);
        selection.clear();
        selection.extend(ids(&[1]));
        selection.assign_group(2);
        selection.clear();
        selection.extend(ids(&[4, 7, 9]));
        let merge = sim_types::MergedView {
            owner,
            sources: [EntityId(4), EntityId(7)],
            into: EntityId(12),
        };
        let foreign = sim_types::MergedView {
            owner: PlayerId(1),
            ..merge
        };
        selection.take_merged(&foreign);
        assert_eq!(selection.ids(), ids(&[4, 7, 9]), "another player's merge");
        let choices = selection.choices();
        selection.take_merged(&merge);
        assert_eq!(selection.choices(), choices, "the player chose nothing");
        assert_eq!(selection.ids(), ids(&[9, 12]));
        assert_eq!(selection.group(0), ids(&[2, 12]).as_slice());
        assert_eq!(selection.group(1), ids(&[12]).as_slice());
        assert_eq!(selection.group(2), ids(&[1]).as_slice(), "held no source");
        // An inspected source is no longer inspected.
        selection.inspect(EntityId(30));
        let watched = sim_types::MergedView {
            sources: [EntityId(30), EntityId(31)],
            into: EntityId(40),
            ..merge
        };
        selection.take_merged(&watched);
        assert_eq!(selection.inspected(), None);
    }

    #[test]
    fn extend_keeps_ids_sorted_and_unique() {
        let mut selection = BattleSelection::default();
        selection.extend(ids(&[9, 3, 9]));
        selection.extend(ids(&[3, 1]));
        assert_eq!(selection.ids(), ids(&[1, 3, 9]));
        let choices = selection.choices();
        selection.extend(ids(&[3, 9]));
        assert_eq!(selection.choices(), choices, "nothing was added");
        assert!(selection.contains(EntityId(3)));
        assert!(!selection.contains(EntityId(2)));
    }

    #[test]
    fn toggle_adds_then_removes_in_order() {
        let mut selection = BattleSelection::default();
        selection.toggle(EntityId(5));
        selection.toggle(EntityId(2));
        assert_eq!(selection.ids(), ids(&[2, 5]));
        selection.toggle(EntityId(5));
        assert_eq!(selection.ids(), ids(&[2]));
    }

    #[test]
    fn inspected_unit_draws_as_selected_but_never_joins_the_orderable_ids() {
        let mut selection = BattleSelection::default();
        selection.extend(ids(&[1, 2]));
        selection.inspect(EntityId(7));
        assert!(selection.contains(EntityId(7)));
        assert_eq!(selection.ids().len(), 0);
        selection.toggle(EntityId(1));
        assert_eq!(selection.inspected(), None);
        assert_eq!(selection.ids(), ids(&[1]));
    }

    #[test]
    fn stopping_an_inspection_keeps_the_groups() {
        let mut selection = BattleSelection::default();
        selection.extend(ids(&[1, 2]));
        selection.assign_group(0);
        selection.inspect(EntityId(7));
        selection.stop_inspecting();
        assert_eq!(selection.inspected(), None);
        assert!(!selection.contains(EntityId(7)));
        assert_eq!(selection.group(0), ids(&[1, 2]));
    }

    #[test]
    fn empty_operations_leave_groups_and_selection_unchanged() {
        let mut selection = BattleSelection::default();
        selection.extend(ids(&[4]));
        selection.assign_group(0);
        selection.clear();
        selection.assign_group(0);
        assert_eq!(selection.group(0), ids(&[4]));
        selection.select_only(EntityId(8));
        selection.recall_group(1);
        assert_eq!(selection.ids(), ids(&[8]));
    }

    #[test]
    fn joining_a_group_keeps_its_members_and_the_selection() {
        let mut selection = BattleSelection::default();
        selection.extend(ids(&[2, 5]));
        selection.assign_group(0);
        selection.clear();
        selection.extend(ids(&[1, 5]));
        selection.join_group(0);
        assert_eq!(selection.group(0), ids(&[1, 2, 5]));
        assert_eq!(selection.ids(), ids(&[1, 5]));
        selection.join_group(CONTROL_GROUP_COUNT);
    }

    #[test]
    fn out_of_range_groups_do_nothing() {
        let mut selection = BattleSelection::default();
        selection.extend(ids(&[4]));
        selection.assign_group(CONTROL_GROUP_COUNT);
        selection.recall_group(CONTROL_GROUP_COUNT);
        assert_eq!(selection.ids(), ids(&[4]));
        assert_eq!(selection.group(CONTROL_GROUP_COUNT).len(), 0);
    }

    #[test]
    fn recall_replaces_the_selection_with_a_copy_of_the_group() {
        let mut selection = BattleSelection::default();
        selection.extend(ids(&[1, 2]));
        selection.assign_group(3);
        selection.select_only(EntityId(9));
        selection.recall_group(3);
        selection.toggle(EntityId(1));
        assert_eq!(selection.ids(), ids(&[2]));
        assert_eq!(selection.group(3), ids(&[1, 2]), "groups do not alias");
    }

    /// Plan `2026-11-24-hidden-harvesters` D-10: a unit that leaves the selection stays in its
    /// control groups, and a recall brings it back.
    #[test]
    fn leave_removes_a_unit_from_the_selection_and_keeps_its_groups() {
        let mut selection = BattleSelection::default();
        selection.extend(ids(&[1, 2, 3]));
        selection.assign_group(0);
        selection.leave(EntityId(2));
        assert_eq!(selection.ids(), ids(&[1, 3]));
        assert_eq!(selection.group(0), ids(&[1, 2, 3]));
        selection.leave(EntityId(9));
        assert_eq!(selection.ids(), ids(&[1, 3]));
        selection.recall_group(0);
        assert_eq!(selection.ids(), ids(&[1, 2, 3]));
    }

    #[test]
    fn forget_removes_a_unit_from_selection_and_every_group() {
        let mut selection = BattleSelection::default();
        selection.extend(ids(&[1, 2]));
        selection.assign_group(0);
        selection.assign_group(9);
        selection.forget(EntityId(1));
        assert_eq!(selection.ids(), ids(&[2]));
        assert_eq!(selection.group(0), ids(&[2]));
        assert_eq!(selection.group(9), ids(&[2]));
        selection.inspect(EntityId(5));
        selection.forget(EntityId(5));
        assert_eq!(selection.inspected(), None);
    }

    fn bubble(id: u32, owner: u8) -> BubbleRenderInstance {
        use sim_types::enums::{AnimState, ShapeKind, SilhouetteClass, WeaponVisualKind};
        BubbleRenderInstance {
            entity_id: EntityId(id),
            shape: ShapeKind::UnitSphere,
            silhouette: SilhouetteClass::LightProngs,
            unit_type: sim_types::UnitTypeId(1),
            owner: PlayerId(owner),
            world_pos: [0.0; 3],
            ground_z: 0.0,
            radius: 0.5,
            velocity: [0.0; 2],
            heading_angle_rad: 0.0,
            aim_angle_rad: 0.0,
            is_attacking: false,
            weapon_visual: WeaponVisualKind::None,
            attack_target_pos: None,
            anim_state: AnimState::Idle,
            attack_swing: None,
            hp_ratio: 1.0,
            construction_hp_ratio: None,
            raises_itself: false,
            shield_ratio: 0.0,
            shield_hit_flash: 0.0,
            hull_hit_angle_rad: 0.0,
            hull_hit_flash: 0.0,
            build_or_queue_progress: None,
            selected: false,
            concealment: sim_types::Concealment::None,
            stance: sim_types::StanceView::default(),
            status: sim_types::StatusFlags::default(),
            barrier_ratio: 0.0,
            speed_boosted: false,
            housed: false,
            mode_zone: None,
            cliff_jump: None,
            carried: None,
        }
    }

    #[test]
    fn a_unit_taken_by_another_player_leaves_the_selection_and_stays_in_its_groups() {
        let mut selection = BattleSelection::default();
        selection.bind_owner(Some(PlayerId(0)));
        selection.extend(ids(&[1, 2, 3]));
        selection.assign_group(0);
        let taken = [bubble(1, 0), bubble(2, 1), bubble(3, 0)];
        let before: Vec<_> = selection.retained_buffers().collect();
        selection.leave_unowned(&taken);
        assert_eq!(
            selection.ids(),
            ids(&[1, 3]),
            "the taken unit drops out at once"
        );
        assert_eq!(selection.group(0), ids(&[1, 2, 3]), "its group keeps it");
        assert_eq!(selection.retained_buffers().collect::<Vec<_>>(), before);
        let returned = [bubble(1, 0), bubble(2, 0), bubble(3, 0)];
        selection.recall_group(0);
        selection.leave_unowned(&returned);
        assert_eq!(
            selection.ids(),
            ids(&[1, 2, 3]),
            "back once control returns"
        );
        selection.leave_unowned(&[]);
        assert_eq!(
            selection.ids(),
            ids(&[1, 2, 3]),
            "a unit with no bubble is forget's"
        );
    }

    #[test]
    fn restored_groups_leave_out_the_dead_and_keep_a_taken_unit_as_in_play() {
        let mut selection = BattleSelection::default();
        selection.bind_owner(Some(PlayerId(0)));
        selection.extend(ids(&[8]));
        selection.assign_group(1);
        let mut groups: [Vec<EntityId>; CONTROL_GROUP_COUNT] = Default::default();
        groups[4] = ids(&[3, 2, 1, 3]);
        groups[7] = ids(&[2]);
        let bubbles = [bubble(1, 0), bubble(3, 1), bubble(8, 0)];
        selection.restore_groups(groups, &bubbles);
        assert_eq!(selection.group(1), ids(&[]), "they take the place of all");
        assert_eq!(selection.group(4), ids(&[1, 3]));
        assert_eq!(selection.group(7), ids(&[]));
        selection.recall_group(4);
        selection.leave_unowned(&bubbles);
        assert_eq!(selection.ids(), ids(&[1]), "no key selects it");
    }

    #[test]
    fn a_selection_bound_to_no_owner_drops_nothing() {
        let mut selection = BattleSelection::default();
        selection.extend(ids(&[4]));
        selection.leave_unowned(&[bubble(4, 1)]);
        assert_eq!(selection.ids(), ids(&[4]));
    }

    #[test]
    fn a_new_session_or_owner_clears_everything() {
        let mut selection = BattleSelection::default();
        selection.bind_generation(Some(SessionGeneration::FIRST));
        selection.bind_owner(Some(PlayerId(0)));
        selection.extend(ids(&[1]));
        selection.assign_group(0);

        selection.bind_generation(Some(SessionGeneration::FIRST));
        selection.bind_owner(Some(PlayerId(0)));
        assert_eq!(selection.ids(), ids(&[1]), "same scope keeps the selection");

        selection.bind_owner(Some(PlayerId(1)));
        assert_eq!(selection.ids().len(), 0);
        assert_eq!(selection.group(0).len(), 0);

        selection.extend(ids(&[2]));
        selection.assign_group(0);
        selection.bind_generation(SessionGeneration::FIRST.next().ok());
        assert_eq!(selection.ids().len(), 0);
        assert_eq!(selection.group(0).len(), 0);
    }

    /// A view whose larva 10 and 11 belong to spawner 1 and larva 20 to spawner 2.
    fn larva_view() -> PlayerView {
        let link = |entity: u32, spawner: u32| sim_types::LarvaView {
            entity: EntityId(entity),
            larva_of: EntityId(spawner),
        };
        PlayerView {
            larva: vec![link(10, 1), link(11, 1), link(20, 2)],
            ..PlayerView::default()
        }
    }

    /// P-13 (plan `2026-12-15-swarm-playable` D-10, B-281): a click on one larva selects its
    /// spawner's standing larva and no other's; Shift-click toggles the whole group; a box adds
    /// whole groups; a recalled group joins its spawners' newer larva; other units and a
    /// selection without a view stay single.
    #[test]
    fn a_larva_is_selected_with_its_conjoined_larva() {
        let view = larva_view();
        let mut selection = BattleSelection::default();
        selection.select_conjoined(EntityId(11), Some(&view));
        assert_eq!(selection.ids(), ids(&[10, 11]));
        selection.toggle_conjoined(EntityId(20), Some(&view));
        assert_eq!(selection.ids(), ids(&[10, 11, 20]));
        selection.toggle_conjoined(EntityId(10), Some(&view));
        assert_eq!(selection.ids(), ids(&[20]), "the whole group leaves");
        selection.select_conjoined(EntityId(5), Some(&view));
        assert_eq!(selection.ids(), ids(&[5]), "a unit is its own group");
        selection.extend_conjoined(&ids(&[20, 7]), Some(&view));
        assert_eq!(selection.ids(), ids(&[5, 7, 20]));
        selection.select_conjoined(EntityId(10), None);
        assert_eq!(selection.ids(), ids(&[10]), "no view, no group");
        selection.join_conjoined(Some(&view));
        assert_eq!(selection.ids(), ids(&[10, 11]), "a recall joins the group");
    }
}
