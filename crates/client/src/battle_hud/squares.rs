//! The places of the selected units in the panel's grid.
//!
//! # Responsibility
//! Owns [`Squares`]: which place of the grid holds which selected unit, and which place of the view
//! by kinds holds which kind. A place that lost its unit stays, empty, so that no square moves or
//! changes size under a pointer on its way to it.
//!
//! # How it fits
//! The [`HudModel`](super::model::HudModel) refreshes this with its facts on every tick with a
//! selection, and [`selection_panel`](super::selection_panel) draws one square per place; the
//! number of places, not of units, decides how large the squares are.
//!
//! # Invariants
//! - The places are laid out when the player makes a selection
//!   ([`BattleSelection::choices`](crate::battle_selection::BattleSelection::choices)): kind by
//!   kind, the kind that costs most first, and within a kind by ID.
//! - Between two selections they are laid out again only to close gaps, and only at a calm moment:
//!   no selected unit was lost or hurt for [`CALM_TICKS`], and the pointer is not on the panel.
//! - When no selected unit is left, neither is a place.
//! - A unit that comes without the player's choice (a merged one, a hatched larva) takes the first
//!   empty place, or a new one at the end.
//! - Nothing here allocates once warm.

use std::cmp::Reverse;
use std::fmt::Write;

use sim_types::{BubbleRenderInstance, EntityId, UnitTypeId};

use super::catalog::CommandCatalog;
use super::model::{bubble_of, SelectedFact};

/// Match time without a loss or a wound in the selection after which gaps are closed, in ticks:
/// five seconds at normal speed. A pause of a fight is shorter.
pub const CALM_TICKS: u32 = 125;

/// One selected unit's square in the panel's grid.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SelectionTile {
    /// The unit.
    pub id: EntityId,
    /// Its catalog identity.
    pub unit_type: UnitTypeId,
    /// Health as a share of its maximum, from 0.0 to 1.0.
    pub health: f32,
    /// Shield as a share of its maximum; `None` for a type with no shield.
    pub shield: Option<f32>,
}

impl SelectionTile {
    /// The square of `fact`'s unit, if `bubbles` presents it.
    fn of(
        fact: &SelectedFact,
        catalog: &CommandCatalog,
        bubbles: &[BubbleRenderInstance],
    ) -> Option<Self> {
        let bubble = bubble_of(bubbles, fact.id)?;
        let shielded = catalog
            .archetype(fact.unit_type)
            .is_some_and(|archetype| archetype.shielded);
        Some(Self {
            id: fact.id,
            unit_type: fact.unit_type,
            health: bubble.hp_ratio,
            shield: shielded.then_some(bubble.shield_ratio),
        })
    }

    /// Whether the unit has less health or shield than `before`.
    fn is_worse_than(&self, before: &Self) -> bool {
        self.health < before.health || self.shield < before.shield
    }
}

/// One selected kind of the grid, with its count as text.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct KindCount {
    /// The kind.
    pub unit_type: UnitTypeId,
    /// How many of it are selected; 0 for the empty place of a kind that died out.
    pub count: usize,
    /// Cached display text of `count`.
    pub text: String,
}

impl KindCount {
    /// Counts `count` of `unit_type`, and writes the text only when the number changed.
    fn set(&mut self, unit_type: UnitTypeId, count: usize) {
        self.unit_type = unit_type;
        if self.count != count {
            self.count = count;
            self.text.clear();
            let _ = write!(self.text, "{count}");
        }
    }
}

/// When a refresh happens, for the choice between keeping the places and laying them out.
#[derive(Debug, Clone, Copy)]
pub(super) struct Moment {
    /// The number of the player's latest selection.
    pub choice: u64,
    /// The match's tick.
    pub tick: u32,
    /// Whether the pointer may be on its way to a square.
    pub pointed: bool,
}

/// The places of the grid and of the view by kinds.
#[derive(Debug, Default)]
pub(super) struct Squares {
    places: Vec<Option<SelectionTile>>,
    /// Retained slots, of which the first `kind_count` are live.
    kinds: Vec<KindCount>,
    kind_count: usize,
    /// The selection the places were laid out for.
    choice: Option<u64>,
    /// The tick a selected unit was last lost or hurt, or the selection was made.
    troubled: u32,
}

impl Squares {
    /// The places in order, `None` where a unit was lost.
    pub fn places(&self) -> &[Option<SelectionTile>] {
        &self.places
    }

    /// The kinds in the order of their places, a kind that died out with a count of 0.
    pub fn kinds(&self) -> &[KindCount] {
        &self.kinds[..self.kind_count]
    }

    /// Every retained buffer as its name, address and capacity (see
    /// [`HudModel::retained_buffers`](super::model::HudModel::retained_buffers)).
    pub fn retained_buffers(&self) -> impl Iterator<Item = (&'static str, usize, usize)> + '_ {
        [
            (
                "hud.places",
                self.places.as_ptr().addr(),
                self.places.capacity(),
            ),
            (
                "hud.kinds",
                self.kinds.as_ptr().addr(),
                self.kinds.capacity(),
            ),
        ]
        .into_iter()
        .chain(self.kinds.iter().map(|kind| {
            (
                "hud.kinds.text",
                kind.text.as_ptr().addr(),
                kind.text.capacity(),
            )
        }))
    }

    /// Brings the squares up to date with `facts`, the selected units sorted by ID, whose units
    /// `bubbles` presents.
    pub fn refresh(
        &mut self,
        facts: &[SelectedFact],
        catalog: &CommandCatalog,
        bubbles: &[BubbleRenderInstance],
        moment: Moment,
    ) {
        if facts.is_empty() {
            self.places.clear();
            self.kind_count = 0;
            return;
        }
        let mut kept = 0;
        let mut trouble = false;
        for place in &mut self.places {
            let Some(before) = *place else {
                continue;
            };
            *place = facts
                .binary_search_by_key(&before.id, |fact| fact.id)
                .ok()
                .and_then(|index| SelectionTile::of(&facts[index], catalog, bubbles));
            kept += usize::from(place.is_some());
            trouble |= place.is_none_or(|now| now.is_worse_than(&before));
        }
        let chosen = self.choice != Some(moment.choice);
        if chosen || trouble {
            self.troubled = moment.tick;
        }
        let calm = !moment.pointed && moment.tick.wrapping_sub(self.troubled) >= CALM_TICKS;
        if chosen || (calm && kept < self.places.len()) {
            self.choice = Some(moment.choice);
            self.lay_out(facts, catalog, bubbles);
        } else if kept < facts.len() {
            self.take_in(facts, catalog, bubbles);
        }
        self.count_kinds();
    }

    /// Gives every unit of `facts` a new place, with no gap.
    fn lay_out(
        &mut self,
        facts: &[SelectedFact],
        catalog: &CommandCatalog,
        bubbles: &[BubbleRenderInstance],
    ) {
        let tiles = facts
            .iter()
            .filter_map(|fact| SelectionTile::of(fact, catalog, bubbles));
        self.places.clear();
        self.places.extend(tiles.map(Some));
        let worth = |tile: &SelectionTile| {
            catalog
                .archetype(tile.unit_type)
                .map_or(0, |archetype| archetype.worth)
        };
        self.places.sort_unstable_by_key(|place| {
            place.map(|tile| (Reverse(worth(&tile)), tile.unit_type, tile.id))
        });
        self.kind_count = 0;
    }

    /// Gives each unit of `facts` that has no place the first empty one, or a new one.
    fn take_in(
        &mut self,
        facts: &[SelectedFact],
        catalog: &CommandCatalog,
        bubbles: &[BubbleRenderInstance],
    ) {
        for fact in facts {
            if self.places.iter().flatten().any(|tile| tile.id == fact.id) {
                continue;
            }
            let tile = SelectionTile::of(fact, catalog, bubbles);
            match self.places.iter_mut().find(|place| place.is_none()) {
                Some(place) => *place = tile,
                None => self.places.push(tile),
            }
        }
    }

    /// Counts the kinds of the places. A kind keeps its place, and one that died out leaves it
    /// empty for the next new kind.
    fn count_kinds(&mut self) {
        let places = &self.places;
        let count_of = |unit_type: UnitTypeId| {
            let of_it = places.iter().flatten();
            of_it.filter(|tile| tile.unit_type == unit_type).count()
        };
        for kind in &mut self.kinds[..self.kind_count] {
            kind.set(kind.unit_type, count_of(kind.unit_type));
        }
        for tile in places.iter().flatten() {
            let live = &self.kinds[..self.kind_count];
            if live
                .iter()
                .any(|kind| kind.count > 0 && kind.unit_type == tile.unit_type)
            {
                continue;
            }
            let free = live.iter().position(|kind| kind.count == 0);
            let index = free.unwrap_or(self.kind_count);
            if index == self.kinds.len() {
                self.kinds.push(KindCount::default());
            }
            self.kind_count = self.kind_count.max(index + 1);
            self.kinds[index].set(tile.unit_type, count_of(tile.unit_type));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim_types::enums::{AnimState, ShapeKind, SilhouetteClass, WeaponVisualKind};
    use sim_types::PlayerId;

    const SMALL: UnitTypeId = UnitTypeId(1);
    const LARGE: UnitTypeId = UnitTypeId(2);

    /// A selection whose members a test takes, hurts and adds.
    struct Scene {
        squares: Squares,
        units: Vec<(u32, UnitTypeId, f32)>,
        moment: Moment,
    }

    impl Scene {
        fn new(units: &[(u32, UnitTypeId)]) -> Self {
            let mut scene = Self {
                squares: Squares::default(),
                units: units.iter().map(|&(id, kind)| (id, kind, 1.0)).collect(),
                moment: Moment {
                    choice: 1,
                    tick: 1000,
                    pointed: false,
                },
            };
            scene.after(0);
            scene
        }

        /// Refreshes the squares `ticks` later and returns the IDs by place, 0 for an empty one.
        fn after(&mut self, ticks: u32) -> Vec<u32> {
            self.moment.tick += ticks;
            let facts: Vec<_> = self
                .units
                .iter()
                .map(|&(id, unit_type, _)| SelectedFact {
                    id: EntityId(id),
                    unit_type,
                    foundation: false,
                    build_progress: 0.0,
                    paused: false,
                    stance_cannot_move: false,
                })
                .collect();
            let bubbles: Vec<_> = self
                .units
                .iter()
                .map(|&(id, unit_type, health)| bubble(id, unit_type, health))
                .collect();
            let catalog = CommandCatalog::default();
            self.squares
                .refresh(&facts, &catalog, &bubbles, self.moment);
            self.ids()
        }

        fn ids(&self) -> Vec<u32> {
            let places = self.squares.places().iter();
            places
                .map(|place| place.map_or(0, |tile| tile.id.0))
                .collect()
        }

        fn lose(&mut self, id: u32) {
            self.units.retain(|unit| unit.0 != id);
        }

        fn counts(&self) -> Vec<(UnitTypeId, &str)> {
            let kinds = self.squares.kinds().iter();
            kinds
                .map(|kind| (kind.unit_type, kind.text.as_str()))
                .collect()
        }
    }

    fn bubble(id: u32, unit_type: UnitTypeId, hp_ratio: f32) -> BubbleRenderInstance {
        BubbleRenderInstance {
            entity_id: EntityId(id),
            shape: ShapeKind::UnitSphere,
            silhouette: SilhouetteClass::LightProngs,
            unit_type,
            owner: PlayerId(0),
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
            hp_ratio,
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
    fn a_death_leaves_its_place_empty_until_the_player_selects_again() {
        let mut scene = Scene::new(&[(1, SMALL), (2, SMALL), (3, SMALL), (4, SMALL)]);
        scene.lose(2);
        assert_eq!(scene.after(1), [1, 0, 3, 4]);
        scene.lose(4);
        assert_eq!(scene.after(1), [1, 0, 3, 0], "the last place stays too");
        scene.moment.choice += 1;
        assert_eq!(scene.after(1), [1, 3]);
    }

    #[test]
    fn the_last_death_leaves_no_place() {
        let mut scene = Scene::new(&[(1, SMALL), (2, LARGE)]);
        scene.moment.pointed = true;
        scene.lose(1);
        assert_eq!(scene.after(1), [0, 2]);
        scene.lose(2);
        assert_eq!(scene.after(1), [0; 0]);
        assert_eq!(scene.counts(), []);
        scene.units.push((3, SMALL, 1.0));
        assert_eq!(scene.after(1), [3], "a hatched one starts anew");
    }

    #[test]
    fn gaps_close_when_the_selection_was_left_alone_and_the_pointer_is_away() {
        let mut scene = Scene::new(&[(1, SMALL), (2, SMALL), (3, SMALL)]);
        scene.lose(1);
        assert_eq!(scene.after(1), [0, 2, 3]);
        assert_eq!(scene.after(CALM_TICKS - 1), [0, 2, 3]);
        scene.units[1].2 = 0.5;
        assert_eq!(scene.after(1), [0, 2, 3], "a wound is no calm");
        assert_eq!(scene.after(CALM_TICKS - 1), [0, 2, 3]);
        scene.moment.pointed = true;
        assert_eq!(scene.after(CALM_TICKS), [0, 2, 3], "a click is on its way");
        scene.moment.pointed = false;
        assert_eq!(scene.after(1), [2, 3]);
    }

    #[test]
    fn a_unit_that_joins_by_itself_moves_no_other() {
        let mut scene = Scene::new(&[(1, SMALL), (2, SMALL), (3, SMALL)]);
        scene.lose(2);
        scene.units.push((8, LARGE, 1.0));
        scene.units.push((9, LARGE, 1.0));
        assert_eq!(scene.after(1), [1, 8, 3, 9]);
    }

    #[test]
    fn a_kind_that_dies_out_leaves_its_place_empty() {
        let mut scene = Scene::new(&[(1, SMALL), (2, SMALL), (3, LARGE)]);
        assert_eq!(scene.counts(), [(SMALL, "2"), (LARGE, "1")]);
        scene.lose(1);
        scene.lose(2);
        scene.after(1);
        assert_eq!(scene.counts(), [(SMALL, "0"), (LARGE, "1")]);
        scene.moment.choice += 1;
        scene.after(1);
        assert_eq!(scene.counts(), [(LARGE, "1")]);
    }
}
