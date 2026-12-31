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
//! - Once the match is decided the bank, the supply and the idle workers stand with the clock
//!   ([`HudModel::settled`]), while the world ticks on behind the result window.

use std::fmt::Write;

use bevy::prelude::*;
use sim_core::{Entity, SimWorld};
use sim_types::snapshot::{BubbleRenderInstance, PlayerStatusView};
use sim_types::{
    AnimState, CarrierView, EnergyView, EntityId, HangarView, LarvaSpawnerView, MatchResult,
    PlayerId, PlayerView, QueuedItem, RenderSnapshot, ResourceKind, Tick, UnitMorphView,
    UnitTypeId,
};

use super::card_names::CardNames;
use super::card_words::CardWords;
use super::catalog::CommandCatalog;
use super::feed::BattleFeed;
use super::held_back::write_held_back;
use super::idle_workers::IdleWorkers;
use super::squares::{KindCount, Moment, SelectionTile, Squares};
use crate::battle_input::command_mode::orders_open;
use crate::battle_pipeline::clock::SIM_TICK_PERIOD;
use crate::battle_pipeline::commands::SessionGeneration;
use crate::battle_pipeline::fog::BattleFog;
use crate::battle_pipeline::session::BattleSession;
use crate::battle_presentation::BattlePresentation;
use crate::battle_selection::{BattleSelection, MapObjectId};
use crate::bubble_shader::FlipbookRegistry;
use crate::input_policy::InputOwnership;
use crate::media::ClientMediaStatus;

/// What stands between the parts of [`HudModel::resource_line`], which the bar colours apart.
pub const RESOURCE_SEPARATOR: &str = "    ";

/// Selected units of one type; standing larva also of one spawner (plan
/// `2026-12-15-swarm-playable` D-10: the panel shows conjoined larva per hatchery, with the count).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SelectionGroup {
    /// The type all of these units share.
    pub unit_type: UnitTypeId,
    /// The spawner these standing larva belong to (`PlayerView::larva_of`); `None` for every
    /// other group.
    pub larva_of: Option<EntityId>,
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
    /// Whether it is a foundation its builders raise that none of them works at now, so that it
    /// stands still until a worker is sent to it ([`foundation_paused`]).
    pub paused: bool,
    /// Whether rule M of plan `2026-12-08-zerg-burrow` D-5 anchors it: the stance it is in or
    /// is switching to may move, yet its owner's research leaves it a speed of zero (5.0.14's
    /// burrowed Roach before Tunneling Claws). Such a unit takes no Stop and no Scan Move, so the
    /// card does not offer them for it. Read from the world by [`stance_anchored`].
    pub stance_cannot_move: bool,
}

/// Whether `world`'s entity `id` is anchored by rule M (see
/// [`SelectedFact::stance_cannot_move`]): the simulation's own `SimWorld::stance_cannot_move`,
/// so the card and admission share one rule. False for an unknown entity or archetype.
#[must_use]
pub fn stance_anchored(world: &SimWorld, id: EntityId) -> bool {
    world.entities.get(&id).is_some_and(|entity| {
        world
            .catalog
            .get(entity.unit_type_id)
            .is_ok_and(|archetype| world.stance_cannot_move(entity, archetype))
    })
}

/// Whether `id` is a foundation raised by its builders at which none worked on the latest tick.
#[must_use]
pub fn foundation_paused(world: &SimWorld, id: EntityId) -> bool {
    let record = world.entities.get(&id).and_then(|unit| unit.construction);
    record.is_some_and(|record| {
        !record.raises_itself() && !record.is_worked_on(Tick(world.current_tick))
    })
}

/// The unit the panel leads with, whose video the portrait plays.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SelectionLead {
    /// The unit: the single selected or inspected one, else the first of the grid.
    pub id: EntityId,
    /// Its catalog identity.
    pub unit_type: UnitTypeId,
    /// Whose it is.
    pub owner: PlayerId,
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
    /// Its energy, for one of the viewer's own units with a use for energy only
    /// ([`ArchetypeCommands::spends_energy`](super::catalog::ArchetypeCommands)): `PlayerView`
    /// holds no other player's.
    pub energy: Option<EnergyView>,
    /// Its hangar's numbers, for one of the viewer's own hangar units only (plan
    /// `2026-12-01-death-spawns-and-hangar-commands` D-10): `PlayerView` holds no other
    /// player's hangar.
    pub hangar: Option<HangarView>,
    /// The morph it is making, for one of the viewer's own entities only: a structure's morph
    /// job its queue ends in (plan `2026-12-02-morphs-larva-warpin-power` WP3; Q0177's default
    /// (a)), or a unit's morph as a cocoon or an egg (WP8). `PlayerView` holds no other
    /// player's queue or morph.
    pub morph: Option<MorphFocus>,
    /// Its larva and injects, for one of the viewer's own larva spawners only (plan WP8).
    pub larva: Option<LarvaSpawnerView>,
    /// Its passengers, for one of the viewer's own carriers only (plan
    /// `2026-12-09-nydus-network` D-11, C-3): an exit of a shared hold reports the hold's, the
    /// same on every exit. `PlayerView` holds no other player's carrier.
    pub cargo: Option<CarrierView>,
    /// Its forming after a merge, as a share done from 0.0 to 1.0, for one of the viewer's own
    /// units only (plan `2026-12-15-hellbat-archon-battlecruiser` §10): drawn as a morph's
    /// progress is.
    pub forming: Option<f32>,
    /// Its cast prep, as a share done from 0.0 to 1.0, for one of the viewer's own units only
    /// (plan `2026-12-15-hellbat-archon-battlecruiser` §10): the Singularity Cannon's prep, on
    /// the same bar.
    pub prep: Option<f32>,
    /// Whether it is one of the viewer's structures standing without power, whose bars stand
    /// still.
    pub unpowered: bool,
}

/// The morph a focused structure or unit is making: what it becomes and how far it has come.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MorphFocus {
    /// The archetype it becomes, or that an egg hatches.
    pub target: UnitTypeId,
    /// The morph's share done, from 0.0 to 1.0; for a structure 0.0 while a job ahead of it
    /// runs.
    pub progress: f32,
    /// The units it becomes: 1, or the hatch count of an egg that makes several.
    pub count: u8,
    /// Whether it hatches new units at the end (an egg) rather than becoming the target.
    pub hatches: bool,
}

/// What the HUD draws, as of the latest refresh.
#[derive(Resource, Debug, Default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each is one independent fact that a panel or a notice reads"
)]
pub struct HudModel {
    /// What the viewer may know.
    pub view: PlayerView,
    /// Labels and capabilities of this session.
    pub catalog: CommandCatalog,
    /// Whose HUD this is. `None` until a battle is committed, and the HUD then draws no panels.
    pub viewer: Option<PlayerId>,
    /// Whether the match still takes orders.
    pub orders_open: bool,
    /// `false` only for a viewer whose town halls are lost and who has no unit that can raise
    /// another, as of the latest tick.
    pub can_found_hall: bool,
    /// The single selected or inspected unit, if there is exactly one.
    pub focus: Option<FocusedUnit>,
    /// The unit the panel leads with, if anything is selected or inspected.
    pub lead: Option<SelectionLead>,
    /// What the viewer knows of the watchtower or resource node looked at, if one is.
    pub map_object: Option<MapObjectLook>,
    /// Cached line under its name: who holds the tower, or how much the node holds. Empty without
    /// one.
    pub map_object_line: String,
    /// Cached "120 / 150" of the focused unit's health in whole points; empty without a focus.
    pub health_line: String,
    /// Cached "40 / 80" of the focused unit's shield; empty when it shows none.
    pub shield_line: String,
    /// The held and most points of health and shield the two lines were written for.
    shown_vitals: [Option<(i32, i32)>; 2],
    /// Cached bank and supply text, rewritten only when its numbers change.
    pub resource_line: String,
    /// The viewer's workers with nothing to do.
    pub idle_workers: IdleWorkers,
    /// The tick the match ended on, once the presented snapshot shows a verdict. The clock
    /// stands there.
    pub verdict_tick: Option<Tick>,
    /// Whether an earlier refresh already found [`Self::verdict_tick`]. From then on the bank, the
    /// supply, the idle workers and the message feed stay as they are and no alert is raised. The
    /// refresh that finds the verdict still takes in its own frame, which may hold several ticks,
    /// the deciding one among them.
    pub settled: bool,
    /// Cached match clock, rewritten only when its seconds change.
    pub clock_line: String,
    /// Cached members line of the focused hangar unit (plan
    /// `2026-12-01-death-spawns-and-hangar-commands` D-10), rewritten only when one of its
    /// numbers changes; empty when the focus has no hangar of the viewer's.
    pub hangar_line: String,
    /// How much faster than usual the focused structure works while it bears a status that hurries
    /// it, and for how long yet ("50 % faster · 12 s"); empty otherwise.
    pub haste_line: String,
    /// The per cent and the seconds `haste_line` was written for.
    shown_haste: (u32, u64),
    /// Cached "Energy 75 / 200" line of the focused unit, rewritten only when one of the two
    /// whole numbers changes; empty when the focus shows no energy.
    pub energy_line: String,
    /// The held and most energy `energy_line` was written for.
    shown_energy: Option<(u32, u32)>,
    /// The focused hangar's type and numbers `hangar_line` was written for.
    shown_hangar: Option<(UnitTypeId, HangarView)>,
    /// Cached "Morphing into <target>" line of the focused structure's morph (plan
    /// `2026-12-02-morphs-larva-warpin-power` WP3), rewritten only when the target changes;
    /// empty when the focus is not morphing.
    pub morph_line: String,
    /// The target, count and hatching `morph_line` was written for.
    shown_morph: Option<(UnitTypeId, u8, bool)>,
    /// Cached count of the focused spawner's larva, "Larva 2", and when it grows the next one by
    /// itself, "next in 8 s" or "next when below 3"; the bar of its timer holds both. Rewritten
    /// with [`Self::larva_line`].
    pub larva_count: String,
    /// See [`Self::larva_count`].
    pub larva_next: String,
    /// Cached inject line of the focused spawner (plan `2026-12-02-morphs-larva-warpin-power`
    /// WP8): "Inject +3 in 12 s", rewritten only when one of its numbers changes; empty
    /// when the focus is no spawner of the viewer's.
    pub larva_line: String,
    /// The numbers `larva_line` was written for.
    shown_larva: Option<LarvaLineFacts>,
    /// Cached passengers line of the focused carrier (plan `2026-12-09-nydus-network` D-11,
    /// C-3): "Passengers 3" for an exit of a shared hold, whose slot sizes 5.0.14 hides
    /// (`ShowCargoSize 0`), and "Cargo 4 / 8" (slots in use of slots in all) for any other
    /// carrier; rewritten only when one of its numbers changes, empty when the focus is no
    /// carrier of the viewer's.
    pub cargo_line: String,
    /// The numbers `cargo_line` was written for.
    shown_cargo: Option<CargoLineFacts>,
    /// The viewer's structures standing without power, by ID ([`held_back`](super::held_back)).
    pub unpowered: Vec<EntityId>,
    /// The viewer's units still warping in, by ID.
    pub arriving: Vec<EntityId>,
    /// Cached "No power" line of the selection, empty while every selected structure has power.
    pub power_line: String,
    /// The selected without power, and selected in all, that `power_line` was written for.
    shown_power: (usize, usize),
    /// Cached line of the single selected module, saying which structure it serves or that it
    /// serves none, or of the single selected structure a module serves; empty for any other.
    pub module_line: String,
    /// Whether that line is about a module that serves nothing.
    pub module_idles: bool,
    /// What `module_line` was written for.
    shown_module: Option<ModuleLineFacts>,
    generation: Option<SessionGeneration>,
    /// Viewer and tick `view` was written for.
    written: Option<(PlayerId, u32)>,
    last_selection: Vec<EntityId>,
    last_inspected: Option<EntityId>,
    /// Retained slots, of which the first `group_count` are live.
    groups: Vec<SelectionGroup>,
    group_count: usize,
    /// Scratch list of selected types, each with a standing larva's spawner, sorted during a
    /// rebuild.
    selected_types: Vec<(UnitTypeId, Option<EntityId>)>,
    /// The selection, unit by unit.
    facts: Vec<SelectedFact>,
    /// The places of the panel's grid.
    squares: Squares,
    /// See [`Self::selection_changes`].
    selection_changes: u64,
    /// [`BattleSelection::choices`] as last seen.
    seen_choices: u64,
    shown_status: Option<PlayerStatusView>,
    shown_seconds: Option<u64>,
    refills: u64,
}

/// Who holds a watchtower, to the player of the HUD.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TowerHolder {
    /// No player: nobody stands beside it, or more than one does.
    Nobody,
    /// The player of the HUD.
    You,
    /// Another player.
    Enemy,
}

impl TowerHolder {
    /// The holder `controlling` is to `viewer`.
    fn of(controlling: Option<PlayerId>, viewer: PlayerId) -> Self {
        match controlling {
            None => Self::Nobody,
            Some(player) if player == viewer => Self::You,
            Some(_) => Self::Enemy,
        }
    }

    /// What the panel says of it.
    #[must_use]
    pub const fn words(self) -> &'static str {
        match self {
            Self::Nobody => "Nobody holds it",
            Self::You => "You hold it",
            Self::Enemy => "The enemy holds it",
        }
    }
}

/// How much a resource node holds, as far as the viewer knows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NodeAmount {
    /// It is in sight and holds this much.
    InSight(u32),
    /// It is out of sight and held this much when last seen.
    LastSeen(u32),
    /// It was never in sight.
    Unseen,
}

/// What the viewer knows of the thing of the map they look at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MapObjectLook {
    /// A watchtower and who holds it.
    Tower(TowerHolder),
    /// A resource node.
    Node(ResourceKind, NodeAmount),
}

/// What the module line of one structure says ([`HudModel::module_line`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ModuleLineFacts {
    /// A module that serves nothing.
    Idle,
    /// A module that serves a finished structure of this type, which trains `units` at once.
    Serves { structure: UnitTypeId, units: u16 },
    /// A module whose structure, of this type, is still being built.
    Waits { structure: UnitTypeId },
    /// A structure that trains `units` at once by a module of this type.
    ServedBy { module: UnitTypeId, units: u16 },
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

    /// The selected units by their place in the panel's grid, `None` where one was lost since the
    /// places were laid out ([`squares`](super::squares)).
    #[must_use]
    pub fn places(&self) -> &[Option<SelectionTile>] {
        self.squares.places()
    }

    /// The selected units in the order of [`Self::places`].
    pub fn tiles(&self) -> impl Iterator<Item = &SelectionTile> + '_ {
        self.places().iter().flatten()
    }

    /// The kinds of [`Self::tiles`] by their place in the view by kinds, one that died out with a
    /// count of 0.
    #[must_use]
    pub fn kinds(&self) -> &[KindCount] {
        self.squares.kinds()
    }

    /// How many times this model has been rewritten: the change detection of what derives from it.
    #[must_use]
    pub const fn refills(&self) -> u64 {
        self.refills
    }

    /// How many times the player has given the selection other members
    /// ([`BattleSelection::choices`]), so a reader can tell that from a new tick and from a
    /// selected unit that only dropped out.
    #[must_use]
    pub const fn selection_changes(&self) -> u64 {
        self.selection_changes
    }

    /// [`BattleSelection::choices`] as of the latest rewrite: moves with every selection the player
    /// makes, of the same units too, and never with a loss or a morph.
    #[must_use]
    pub const fn selection_choices(&self) -> u64 {
        self.seen_choices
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
            buffer!("hud.map_object_line", self.map_object_line),
            buffer!("hud.clock_line", self.clock_line),
            buffer!("hud.hangar_line", self.hangar_line),
            buffer!("hud.haste_line", self.haste_line),
            buffer!("hud.energy_line", self.energy_line),
            buffer!("hud.health_line", self.health_line),
            buffer!("hud.shield_line", self.shield_line),
            buffer!("hud.morph_line", self.morph_line),
            buffer!("hud.larva_line", self.larva_line),
            buffer!("hud.larva_count", self.larva_count),
            buffer!("hud.larva_next", self.larva_next),
            buffer!("hud.cargo_line", self.cargo_line),
            buffer!("hud.power_line", self.power_line),
            buffer!("hud.module_line", self.module_line),
            buffer!("hud.unpowered", self.unpowered),
            buffer!("hud.arriving", self.arriving),
            buffer!("hud.view.visibility", view.visibility),
            buffer!("hud.view.queues", view.queues),
            buffer!("hud.view.jobs", view.jobs),
            buffer!("hud.view.module_links", view.module_links),
            buffer!("hud.view.carriers", view.carriers),
            buffer!("hud.view.hangars", view.hangars),
            buffer!("hud.view.energies", view.energies),
            buffer!("hud.view.laden", view.laden),
            buffer!("hud.view.completed_types", view.completed_types),
            buffer!("hud.view.options", view.options),
            buffer!("hud.view.overclock_ready", view.overclock_ready),
            buffer!("hud.view.visible_nodes", view.visible_nodes),
            buffer!("hud.view.order_paths", view.order_paths),
            buffer!("hud.view.planned_sites", view.planned_sites),
            buffer!("hud.view.creep_generation", view.creep_generation),
            buffer!("hud.view.creep", view.creep),
            buffer!("hud.view.power_fields", view.power_fields),
            buffer!("hud.view.larva_spawners", view.larva_spawners),
            buffer!("hud.view.unit_morphs", view.unit_morphs),
            buffer!("hud.view.warp_gates", view.warp_gates),
            buffer!("hud.view.forming", view.forming),
            buffer!("hud.view.ability_preps", view.ability_preps),
            buffer!("hud.view.healings", view.healings),
            buffer!("hud.last_selection", self.last_selection),
            buffer!("hud.groups", self.groups),
            buffer!("hud.selected_types", self.selected_types),
            buffer!("hud.facts", self.facts),
        ]
        .into_iter()
        .chain(self.idle_workers.retained_buffers())
        .chain(
            self.groups
                .iter()
                .map(|group| buffer!("hud.groups.label", group.label)),
        )
        .chain(self.squares.retained_buffers())
    }

    /// Whether the summary still describes `selection`, as the player last made it: a choice of the
    /// same units is a choice all the same.
    fn selection_is_current(&self, selection: &BattleSelection) -> bool {
        selection.ids() == self.last_selection
            && selection.inspected() == self.last_inspected
            && selection.choices() == self.seen_choices
    }

    /// Catches the summary up with `selection` between two refreshes.
    ///
    /// A key that follows a click or a group recall can arrive before the next refresh, and it
    /// must meet the selection the player just made.
    pub fn sync_selection(
        &mut self,
        world: Option<&SimWorld>,
        selection: &BattleSelection,
        bubbles: &[BubbleRenderInstance],
    ) {
        if !self.selection_is_current(selection) {
            // A selection the player did not make waits for the refresh to close its gaps.
            self.rebuild_selection(world, selection, bubbles, true);
            self.refills += 1;
        }
    }

    /// What the viewer knows of `object`. How much a node holds comes from the viewer's own view,
    /// and out of sight from what `fog` remembers, never from `world`.
    fn look_at(
        &self,
        object: MapObjectId,
        world: &SimWorld,
        fog: Option<&BattleFog>,
    ) -> Option<MapObjectLook> {
        let viewer = self.viewer?;
        match object {
            MapObjectId::Tower(index) => {
                let tower = world.map.watchtowers().get(index)?;
                let holder = TowerHolder::of(tower.controlling_player, viewer);
                Some(MapObjectLook::Tower(holder))
            }
            MapObjectId::Node(id) => {
                let kind = world.map.resources().get(id.0 as usize)?.kind;
                let mut in_sight = self.view.visible_nodes.iter();
                let amount = in_sight.find(|node| node.id == id).map_or_else(
                    || {
                        fog.and_then(|fog| fog.node_last_seen(id))
                            .map_or(NodeAmount::Unseen, NodeAmount::LastSeen)
                    },
                    |node| NodeAmount::InSight(node.remaining),
                );
                Some(MapObjectLook::Node(kind, amount))
            }
        }
    }

    /// Takes in what is known of the thing looked at, and rewrites its line if that changed.
    fn show_map_object(&mut self, look: Option<MapObjectLook>) {
        if self.map_object == look {
            return;
        }
        self.map_object = look;
        let line = &mut self.map_object_line;
        line.clear();
        let words = self.catalog.map_object_words();
        let (template, amount) = match look {
            None => return,
            Some(MapObjectLook::Tower(holder)) => (holder.words(), 0),
            Some(MapObjectLook::Node(_, amount)) => match amount {
                NodeAmount::InSight(amount) => (words.left.as_str(), amount),
                NodeAmount::LastSeen(amount) => (words.last_seen.as_str(), amount),
                NodeAmount::Unseen => (words.unseen.as_str(), 0),
            },
        };
        match template.split_once("{amount}") {
            Some((before, after)) => {
                let _ = write!(line, "{before}{amount}{after}");
            }
            None => line.push_str(template),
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
                "Minerals {}{sep}Gas {}{sep}Supply {} / {}",
                status.minerals,
                status.gas,
                status.supply_used,
                status.supply_max,
                sep = RESOURCE_SEPARATOR,
            );
        }
        let seconds = clock_seconds(self.verdict_tick.unwrap_or(self.view.tick));
        if self.shown_seconds != Some(seconds) {
            self.shown_seconds = Some(seconds);
            self.clock_line.clear();
            write_clock(&mut self.clock_line, seconds);
        }
    }

    /// Rebuilds the summary of `selection` from `bubbles`, which are sorted by entity ID, and
    /// each fact's rule M anchoring from `world` (none without a world). `pointed` says whether the
    /// pointer may be on its way to a square of the grid.
    fn rebuild_selection(
        &mut self,
        world: Option<&SimWorld>,
        selection: &BattleSelection,
        bubbles: &[BubbleRenderInstance],
        pointed: bool,
    ) {
        let same =
            selection.ids() == self.last_selection && selection.inspected() == self.last_inspected;
        if !same && self.seen_choices != selection.choices() {
            self.selection_changes += 1;
        }
        self.seen_choices = selection.choices();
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
                paused: world.is_some_and(|world| foundation_paused(world, *id)),
                stance_cannot_move: world.is_some_and(|world| stance_anchored(world, *id)),
            })
        }));
        self.rewrite_power_line();
        self.rewrite_module_line(bubbles);
        let moment = Moment {
            choice: self.seen_choices,
            tick: world.map_or(self.view.tick.0, |world| world.current_tick),
            pointed,
        };
        self.squares
            .refresh(&self.facts, &self.catalog, bubbles, moment);
        self.selected_types.clear();
        let view = &self.view;
        self.selected_types.extend(
            selection
                .ids()
                .iter()
                .filter_map(|id| bubble_of(bubbles, *id))
                .map(|bubble| (bubble.unit_type, view.larva_of(bubble.entity_id))),
        );
        self.selected_types.sort_unstable();
        // PERFORMANCE RATIONALE:
        // Why: With units selected this runs on every tick, and a label is a heap string.
        // What: Slots outlive a rebuild, and a slot's text is rewritten only when its type or
        // count changed.
        // Trade-off: `group_count` must be respected, so readers go through `selection_groups`.
        self.group_count = 0;
        let mut start = 0;
        while let Some(&(unit_type, larva_of)) = self.selected_types.get(start) {
            let run = self.selected_types[start..]
                .iter()
                .take_while(|candidate| **candidate == (unit_type, larva_of))
                .count();
            if self.group_count == self.groups.len() {
                self.groups.push(SelectionGroup::default());
            }
            let label = self.catalog.label(unit_type);
            let spawner = larva_of
                .and_then(|spawner| bubble_of(bubbles, spawner))
                .map(|bubble| self.catalog.label(bubble.unit_type));
            let group = &mut self.groups[self.group_count];
            if group.unit_type != unit_type || group.larva_of != larva_of || group.count != run {
                group.unit_type = unit_type;
                group.larva_of = larva_of;
                group.count = run;
                group.label.clear();
                let _ = match spawner {
                    Some(spawner) => write!(group.label, "{run} × {label} of {spawner}"),
                    None => write!(group.label, "{run} × {label}"),
                };
            }
            self.group_count += 1;
            start += run;
        }
    }

    /// Whether `id` is one of the viewer's structures standing without power.
    #[must_use]
    pub fn is_unpowered(&self, id: EntityId) -> bool {
        self.unpowered.binary_search(&id).is_ok()
    }

    /// Whether `id` is one of the viewer's units still warping in.
    #[must_use]
    pub fn is_arriving(&self, id: EntityId) -> bool {
        self.arriving.binary_search(&id).is_ok()
    }

    /// Rewrites `power_line` when the selected without power, or the selected in all, changed.
    fn rewrite_power_line(&mut self) {
        let lost = self
            .facts
            .iter()
            .filter(|fact| self.is_unpowered(fact.id))
            .count();
        let shown = (lost, self.facts.len());
        if shown == self.shown_power {
            return;
        }
        self.shown_power = shown;
        self.power_line.clear();
        let _ = match shown {
            (0, _) => Ok(()),
            (_, 1) => write!(self.power_line, "No power"),
            (lost, all) => write!(self.power_line, "No power: {lost} of {all} selected"),
        };
    }

    /// Rewrites `module_line` when what it says about the single selected structure changed.
    fn rewrite_module_line(&mut self, bubbles: &[BubbleRenderInstance]) {
        let about = match self.facts.as_slice() {
            [fact] => self.module_facts(fact.id, bubbles),
            _ => None,
        };
        if about == self.shown_module {
            return;
        }
        self.shown_module = about;
        self.module_line.clear();
        self.module_idles = matches!(about, Some(ModuleLineFacts::Idle));
        let line = &mut self.module_line;
        let catalog = &self.catalog;
        let _ = match about {
            None => Ok(()),
            Some(ModuleLineFacts::Idle) => {
                write!(line, "Idle: touches no building that needs it")
            }
            Some(ModuleLineFacts::Serves { structure, units }) => write!(
                line,
                "{} beside it: {units} units at once",
                catalog.label(structure)
            ),
            Some(ModuleLineFacts::Waits { structure }) => {
                write!(line, "Waits for the {}", catalog.label(structure))
            }
            Some(ModuleLineFacts::ServedBy { module, units }) => {
                write!(line, "{}: {units} units at once", catalog.label(module))
            }
        };
    }

    /// What there is to say of the viewer's structure `id` and the module that ties it to another.
    fn module_facts(
        &self,
        id: EntityId,
        bubbles: &[BubbleRenderInstance],
    ) -> Option<ModuleLineFacts> {
        let finished = |id| bubble_of(bubbles, id).map(|b| b.anim_state != AnimState::Constructing);
        let kind = |id| bubble_of(bubbles, id).map(|bubble| bubble.unit_type);
        if let Some(link) = self.view.module_link(id) {
            let units = 1 + u16::from(link.extra_lines);
            let Some(served) = link.serves else {
                return Some(ModuleLineFacts::Idle);
            };
            let structure = kind(served)?;
            return Some(if finished(served)? {
                ModuleLineFacts::Serves { structure, units }
            } else {
                ModuleLineFacts::Waits { structure }
            });
        }
        let link = self
            .view
            .module_serving(id)
            .filter(|_| finished(id) == Some(true))?;
        Some(ModuleLineFacts::ServedBy {
            module: kind(link.module)?,
            units: 1 + u16::from(link.extra_lines),
        })
    }

    /// Points `focus` at the single selected or inspected unit, from `bubbles`, and `lead` at it or
    /// at the first unit of the grid. `world` gives the focus its points of health and shield.
    fn update_focus(
        &mut self,
        world: Option<&SimWorld>,
        selection: &BattleSelection,
        bubbles: &[BubbleRenderInstance],
    ) {
        let subject = match (selection.inspected(), selection.ids()) {
            (Some(id), _) => Some((id, true)),
            (None, [id]) => Some((*id, false)),
            (None, _) => None,
        };
        let first = self.tiles().next().map(|tile| tile.id);
        self.lead = subject
            .map(|(id, _)| id)
            .or(first)
            .and_then(|id| bubble_of(bubbles, id))
            .map(|bubble| SelectionLead {
                id: bubble.entity_id,
                unit_type: bubble.unit_type,
                owner: bubble.owner,
            });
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
            let spends_energy = self
                .catalog
                .archetype(bubble.unit_type)
                .is_some_and(|archetype| archetype.spends_energy);
            let energy = (!foreign && spends_energy)
                .then(|| {
                    let energies = &self.view.energies;
                    energies
                        .binary_search_by_key(&id, |energy| energy.entity)
                        .ok()
                        .map(|index| energies[index])
                })
                .flatten();
            let morph = (!foreign).then(|| morph_of(&self.view, id)).flatten();
            let larva = (!foreign)
                .then(|| self.view.larva_spawner(id).copied())
                .flatten();
            let cargo = (!foreign).then(|| carrier_of(&self.view, id)).flatten();
            let forming = (!foreign)
                .then(|| {
                    self.view
                        .forming_of(id)
                        .map(|view| share_done(view.remaining_ticks, view.total_ticks))
                })
                .flatten();
            let prep = (!foreign)
                .then(|| {
                    self.view
                        .ability_prep(id)
                        .map(|view| share_done(view.remaining_ticks, view.total_ticks))
                })
                .flatten();
            Some(FocusedUnit {
                unpowered: !foreign && self.is_unpowered(id),
                unit_type: bubble.unit_type,
                health: bubble.hp_ratio,
                shield: (shielded && !foreign).then_some(bubble.shield_ratio),
                energy,
                hangar,
                morph,
                larva,
                cargo,
                forming,
                prep,
            })
        });
        let entity = subject.and_then(|(id, _)| world?.entities.get(&id));
        let shows_shield = self.focus.is_some_and(|focus| focus.shield.is_some());
        self.rewrite_vitals(world, entity.filter(|_| self.focus.is_some()), shows_shield);
        self.rewrite_energy_line();
        self.rewrite_hangar_line();
        self.rewrite_morph_line();
        self.rewrite_larva_line();
        self.rewrite_cargo_line();
    }

    /// Rewrites `health_line` and `shield_line` when the points of `entity`, the focused unit,
    /// changed. A living unit shows at least one point.
    fn rewrite_vitals(
        &mut self,
        world: Option<&SimWorld>,
        entity: Option<&Entity>,
        shows_shield: bool,
    ) {
        let health = entity.map(|unit| {
            (
                unit.hp.0.ceil().to_num::<i32>(),
                unit.max_hp.0.ceil().to_num::<i32>(),
            )
        });
        let shield = entity.filter(|_| shows_shield).and_then(|unit| {
            let archetype = world?.catalog.get(unit.unit_type_id).ok()?;
            Some((
                unit.shields.0.to_num::<i32>(),
                archetype.max_shields.0.to_num::<i32>(),
            ))
        });
        let lines = [&mut self.health_line, &mut self.shield_line];
        for ((line, points), shown) in lines
            .into_iter()
            .zip([health, shield])
            .zip(&mut self.shown_vitals)
        {
            if *shown == points {
                continue;
            }
            *shown = points;
            line.clear();
            if let Some((held, most)) = points {
                let _ = write!(line, "{held} / {most}");
            }
        }
    }

    /// Rewrites `energy_line` when the focused unit's whole energy numbers changed.
    fn rewrite_energy_line(&mut self) {
        let shown = self
            .focus
            .and_then(|focus| focus.energy)
            .map(|energy| (energy.energy, energy.max_energy));
        if shown == self.shown_energy {
            return;
        }
        self.shown_energy = shown;
        self.energy_line.clear();
        if let Some((held, most)) = shown {
            let _ = write!(self.energy_line, "Energy {held} / {most}");
        }
    }

    /// Rewrites `cargo_line` when the focused carrier's numbers changed (plan
    /// `2026-12-09-nydus-network` D-11, C-3): "Passengers 3" for a shared hold's exit (the
    /// hold's count; 5.0.14 shows no slot sizes there), "Cargo 4 / 8" for any other carrier.
    fn rewrite_cargo_line(&mut self) {
        let shown = self
            .focus
            .and_then(|focus| focus.cargo)
            .map(CargoLineFacts::of);
        if shown == self.shown_cargo {
            return;
        }
        self.shown_cargo = shown;
        self.cargo_line.clear();
        let _ = match shown {
            None => Ok(()),
            Some(CargoLineFacts::Hold { passengers }) => {
                write!(self.cargo_line, "Passengers {passengers}")
            }
            Some(CargoLineFacts::Slots { used, capacity }) => {
                write!(self.cargo_line, "Cargo {used} / {capacity}")
            }
        };
    }

    /// Rewrites `morph_line` when the focused morph's target, count or kind changed: "Morphing
    /// into <target>", or for an egg "Hatching <product>" ("Hatching 2 × <product>" when it makes
    /// several), named by the catalog. Progress is drawn as a bar, not written.
    fn rewrite_morph_line(&mut self) {
        let shown = self.focus.and_then(|focus| {
            focus
                .morph
                .map(|morph| (morph.target, morph.count, morph.hatches))
        });
        if shown == self.shown_morph {
            return;
        }
        self.shown_morph = shown;
        self.morph_line.clear();
        let Some((target, count, hatches)) = shown else {
            return;
        };
        let label = self.catalog.label(target);
        let _ = match (hatches, count) {
            (false, _) => write!(self.morph_line, "Morphing into {label}"),
            (true, 0 | 1) => write!(self.morph_line, "Hatching {label}"),
            (true, _) => write!(self.morph_line, "Hatching {count} × {label}"),
        };
    }

    /// Rewrites the lines of the focused spawner when its larva or inject numbers changed (plan
    /// `2026-12-02-morphs-larva-warpin-power` WP8): "Larva 2" and "next in 8 s", and below them
    /// "Inject +3 in 12 s" while an inject runs, " (+1 queued)" for injects behind it, and
    /// "Releasing 2" while released larva wait. Seconds are match seconds, rounded up.
    fn rewrite_larva_line(&mut self) {
        let shown = self
            .focus
            .and_then(|focus| focus.larva)
            .map(LarvaLineFacts::of);
        if shown == self.shown_larva {
            return;
        }
        self.shown_larva = shown;
        self.larva_line.clear();
        self.larva_count.clear();
        self.larva_next.clear();
        let Some(facts) = shown else {
            return;
        };
        let _ = write!(self.larva_count, "Larva {}", facts.larva);
        let _ = if facts.larva >= facts.natural_cap {
            write!(self.larva_next, "next when below {}", facts.natural_cap)
        } else if facts.next_seconds > 0 {
            write!(self.larva_next, "next in {} s", facts.next_seconds)
        } else {
            Ok(())
        };
        if facts.injects > 0 {
            let _ = write!(
                self.larva_line,
                "Inject +{} in {} s",
                facts.inject_larva, facts.inject_seconds
            );
            if facts.injects > 1 {
                let _ = write!(self.larva_line, " (+{} queued)", facts.injects - 1);
            }
        }
        if facts.releasing > 0 {
            let gap = if facts.injects > 0 { " · " } else { "" };
            let _ = write!(self.larva_line, "{gap}Releasing {}", facts.releasing);
        }
    }

    /// Rewrites `haste_line` when the production rate of the statuses the leading unit bears, or
    /// the whole seconds until the first of them runs out, changed.
    fn rewrite_haste_line(&mut self, spells: &sim_core::catalog::SpellCatalog) {
        let borne = self
            .focus
            .and(self.lead)
            .map_or(&[][..], |lead| self.view.status_times_of(lead.id));
        let (mut rate, mut ticks) = (1.0_f32, u32::MAX);
        for view in borne {
            let Some(status) = spells.status(view.status) else {
                continue;
            };
            let factor = status.spec.production_rate_factor;
            if factor != sim_types::SimScalar::ONE {
                rate *= factor.to_f32();
                ticks = ticks.min(view.remaining_ticks);
            }
        }
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a rate is a small number, and a negative share saturates to none"
        )]
        let haste = ((rate - 1.0) * 100.0).round() as u32;
        let shown = match haste {
            0 => (0, 0),
            _ => (haste, seconds_up(ticks)),
        };
        if shown != self.shown_haste {
            self.shown_haste = shown;
            self.haste_line.clear();
            if let (1.., seconds) = shown {
                let _ = write!(self.haste_line, "{haste} % faster · {seconds} s");
            }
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

/// The numbers of one larva line, so it is rewritten only when one changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct LarvaLineFacts {
    larva: u8,
    natural_cap: u8,
    next_seconds: u64,
    injects: u8,
    inject_larva: u8,
    inject_seconds: u64,
    releasing: u8,
}

impl LarvaLineFacts {
    fn of(spawner: LarvaSpawnerView) -> Self {
        Self {
            larva: spawner.larva,
            natural_cap: spawner.natural_cap,
            next_seconds: seconds_up(spawner.spawn_remaining_ticks),
            injects: spawner.injects,
            inject_larva: spawner.inject_larva,
            inject_seconds: seconds_up(spawner.inject_remaining_ticks),
            releasing: spawner.releasing,
        }
    }
}

/// The numbers of one cargo line, so it is rewritten only when one changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CargoLineFacts {
    /// An exit of a shared hold: the hold's passengers.
    Hold { passengers: u32 },
    /// Any other carrier: slots in use of slots in all.
    Slots { used: u32, capacity: u32 },
}

impl CargoLineFacts {
    const fn of(carrier: CarrierView) -> Self {
        if carrier.hold {
            Self::Hold {
                passengers: carrier.passengers,
            }
        } else {
            Self::Slots {
                used: carrier.slots_used,
                capacity: carrier.capacity,
            }
        }
    }
}

/// The viewer's carrier `id` in `view`, if it is one (`carriers` is sorted by entity).
fn carrier_of(view: &PlayerView, id: EntityId) -> Option<CarrierView> {
    view.carriers
        .binary_search_by_key(&id, |carrier| carrier.entity)
        .ok()
        .and_then(|index| view.carriers.get(index))
        .copied()
}

/// Whole match seconds of `ticks` simulation ticks, rounded up.
fn seconds_up(ticks: u32) -> u64 {
    let millis = SIM_TICK_PERIOD.as_millis() * u128::from(ticks);
    u64::try_from(millis.div_ceil(1000)).unwrap_or(u64::MAX)
}

/// The morph the viewer's `id` is making: a structure's morph job, the last job of its queue in
/// `view` (plan `2026-12-02-morphs-larva-warpin-power` D-6), or a unit's morph as a cocoon or an
/// egg (D-5, WP8).
fn morph_of(view: &PlayerView, id: EntityId) -> Option<MorphFocus> {
    if let Some(morph) = view.unit_morph(id) {
        return Some(MorphFocus {
            target: morph.target,
            progress: unit_morph_progress(morph),
            count: morph.count,
            hatches: morph.hatches,
        });
    }
    let queue = view.queue_of(id)?;
    let job = view.jobs_of(queue).last()?;
    match job.item {
        QueuedItem::Morph(target) => Some(MorphFocus {
            target,
            progress: super::queue::progress(job),
            count: 1,
            hatches: false,
        }),
        QueuedItem::Unit(_) | QueuedItem::Research(_) => None,
    }
}

/// A unit morph's share done, from 0.0 to 1.0, counted in whole ticks.
#[must_use]
pub fn unit_morph_progress(morph: &UnitMorphView) -> f32 {
    share_done(morph.remaining_ticks, morph.total_ticks)
}

/// The share of `total` ticks done when `remaining` are left, from 0.0 to 1.0, counted in whole
/// ticks; 1.0 for an empty whole. A morph's, a merge's forming and a cast prep's bars read it
/// (plan `2026-12-15-hellbat-archon-battlecruiser` §10).
#[must_use]
pub fn share_done(remaining: u32, total: u32) -> f32 {
    if total == 0 {
        return 1.0;
    }
    #[expect(
        clippy::cast_precision_loss,
        reason = "tick counts of a morph, a merge or a prep are far below f32's exact range"
    )]
    let (done, total) = (total.saturating_sub(remaining) as f32, total as f32);
    (done / total).clamp(0.0, 1.0)
}

/// Whole seconds of match time at `tick`.
pub(crate) fn clock_seconds(tick: Tick) -> u64 {
    (SIM_TICK_PERIOD * tick.0).as_secs()
}

/// Appends `seconds` of match time to `line` as minutes and seconds.
pub(crate) fn write_clock(line: &mut String, seconds: u64) {
    let _ = write!(line, "{}:{:02}", seconds / 60, seconds % 60);
}

/// Finds `id` in `bubbles`, which the simulation publishes sorted by entity ID.
pub(super) fn bubble_of(
    bubbles: &[BubbleRenderInstance],
    id: EntityId,
) -> Option<&BubbleRenderInstance> {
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
    (selection, ownership): (Res<'_, BattleSelection>, Res<'_, InputOwnership>),
    registry: Res<'_, FlipbookRegistry>,
    (media, names, words): (
        Res<'_, ClientMediaStatus>,
        Option<Res<'_, CardNames>>,
        Option<Res<'_, CardWords>>,
    ),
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
        model.verdict_tick = None;
        model.catalog =
            CommandCatalog::build(&world.catalog, &world.upgrade_catalog, |unit_type| {
                media
                    .presentable(&registry, unit_type)
                    .err()
                    .map(|error| error.to_string())
            });
        model
            .catalog
            .label_placeholders(|unit_type| media.placeholder_line(unit_type).map(str::to_owned));
        if let Some(names) = names {
            model
                .catalog
                .shorten(&names, &world.catalog, &world.upgrade_catalog);
        }
        if let Some(words) = words {
            model
                .catalog
                .describe(&words, &world.catalog, &world.upgrade_catalog);
        }
        feed.clear();
    }
    model.settled = model.verdict_tick.is_some();
    model.viewer = presentation.controlled;
    let Some(viewer) = model.viewer else {
        return;
    };
    let bubbles = session.frames.presented().bubbles.as_slice();
    let written = Some((viewer, world.current_tick));
    let tick_changed = model.written != written;
    if tick_changed {
        let status = model.view.status;
        world.write_player_view(viewer, &mut model.view);
        if model.settled {
            model.view.status = status;
        }
        write_held_back(
            world,
            viewer,
            &mut model.view,
            &mut model.unpowered,
            &mut model.arriving,
        );
        crate::raised::lift_attack_snapshots(
            &mut model.view.attack_snapshots,
            session.raised_looks(),
            &world.map,
        );
        model.orders_open = orders_open(world);
        let frame = session.frames.presented();
        model.can_found_hall = can_found_hall(frame, world, &model.catalog, viewer);
        model.verdict_tick = match session.frames.presented().match_result {
            MatchResult::InProgress => None,
            MatchResult::Victory { tick, .. } | MatchResult::Draw { tick } => Some(tick),
        };
        model.written = written;
        model.rewrite_lines();
        if !model.settled {
            model.idle_workers.refresh(world, viewer, &model.catalog);
        }
    }
    if tick_changed || !model.selection_is_current(&selection) {
        model.rebuild_selection(Some(world), &selection, bubbles, !ownership.pointer);
        model.refills += 1;
    }
}

/// Whether `viewer` of `frame` has a town hall, or a unit in `world` that can raise one. It reads
/// no entity of another player.
fn can_found_hall(
    frame: &RenderSnapshot,
    world: &SimWorld,
    catalog: &CommandCatalog,
    viewer: PlayerId,
) -> bool {
    let without_hall = viewer.slot().is_some_and(|slot| {
        let own = frame.players[slot.index()];
        own.revealed || own.reveal_ticks_left.is_some()
    });
    !without_hall
        || world.entities.values().any(|unit| {
            unit.owner == viewer
                && catalog
                    .archetype(unit.unit_type_id)
                    .is_some_and(|archetype| archetype.founds_hall)
        })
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
    fog: Option<Res<'_, BattleFog>>,
    selection: Res<'_, BattleSelection>,
    mut model: ResMut<'_, HudModel>,
) {
    if model.viewer.is_some() {
        model.update_focus(
            session.world(),
            &selection,
            &session.frames.presented().bubbles,
        );
        if let Some(world) = session.world() {
            model.rewrite_haste_line(world.catalog.spells());
        }
    } else {
        model.focus = None;
        model.lead = None;
    }
    let looked_at = selection.map_object().zip(session.world());
    let look = looked_at.and_then(|(object, world)| model.look_at(object, world, fog.as_deref()));
    model.show_map_object(look);
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::{
        can_found_hall, seconds_up, unit_morph_progress, CommandCatalog, FocusedUnit, HudModel,
        MorphFocus, SelectionLead,
    };
    use sim_types::{
        EntityId, LarvaSpawnerView, PlayerId, RenderSnapshot, Supply, UnitMorphView, UnitTypeId,
    };

    fn focused(morph: Option<MorphFocus>, larva: Option<LarvaSpawnerView>) -> FocusedUnit {
        FocusedUnit {
            unit_type: UnitTypeId(1),
            health: 1.0,
            shield: None,
            energy: None,
            hangar: None,
            morph,
            larva,
            cargo: None,
            forming: None,
            prep: None,
            unpowered: false,
        }
    }

    /// A player without a town hall is told to start one only while a unit of theirs can.
    #[test]
    fn only_a_builder_of_the_viewer_can_bring_a_town_hall_back(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let mut world = sim_fixtures::default_battle_sandbox()?;
        let catalog = CommandCatalog::build(&world.catalog, &world.upgrade_catalog, |_| None);
        let builds = |unit_type| {
            catalog
                .archetype(unit_type)
                .is_some_and(|archetype| archetype.founds_hall)
        };
        let builder = world
            .catalog
            .archetypes()
            .find(|archetype| builds(archetype.unit_type_id))
            .ok_or("a builder")?
            .unit_type_id;
        // The sandbox holds soldiers only: one of them becomes a builder.
        let unit = world.entities.values_mut().next().ok_or("a unit")?;
        unit.unit_type_id = builder;
        let viewer = unit.owner;
        let mut frame = RenderSnapshot::default();
        frame.players[usize::from(viewer.0)].revealed = true;
        assert!(can_found_hall(&frame, &world, &catalog, viewer));

        // Another player's builders do not count.
        let other = PlayerId(viewer.0 ^ 1);
        for unit in world.entities.values_mut() {
            if builds(unit.unit_type_id) {
                unit.owner = other;
            }
        }
        assert!(!can_found_hall(&frame, &world, &catalog, viewer));
        frame.players[usize::from(viewer.0)].revealed = false;
        frame.players[usize::from(viewer.0)].reveal_ticks_left = Some(5);
        assert!(!can_found_hall(&frame, &world, &catalog, viewer));
        // With a town hall nothing is asked.
        frame.players[usize::from(viewer.0)].reveal_ticks_left = None;
        assert!(can_found_hall(&frame, &world, &catalog, viewer));
        Ok(())
    }

    /// Only a status that hurries production is told, and only of the unit in focus.
    #[test]
    fn the_focused_structure_says_how_much_faster_a_status_makes_it_work_and_how_long() {
        let catalogs = sim_fixtures::shipped_catalogs();
        let spells = catalogs.units.spells();
        let id = |name| spells.status_id(name).expect("invariant: a shipped status");
        let lead = |id| SelectionLead {
            id,
            unit_type: UnitTypeId(1),
            owner: PlayerId(0),
        };
        let borne = |entity, status, remaining_ticks| sim_types::StatusTimeView {
            entity,
            status,
            remaining_ticks,
        };
        let (hurried, other) = (EntityId(4), EntityId(7));
        let mut model = HudModel {
            focus: Some(focused(None, None)),
            lead: Some(lead(hurried)),
            ..HudModel::default()
        };
        let delay = id("shadow_stride_attack_delay");
        model.view.status_times = vec![
            borne(hurried, delay, 3),
            borne(hurried, id("time_surge"), 500),
            borne(other, delay, 10),
        ];
        model.view.status_times.sort_unstable();
        model.rewrite_haste_line(spells);
        assert_eq!(model.haste_line, "50 % faster · 20 s");
        for time in &mut model.view.status_times {
            time.remaining_ticks = 26;
        }
        model.rewrite_haste_line(spells);
        assert_eq!(model.haste_line, "50 % faster · 2 s", "rounded up");
        model.lead = Some(lead(other));
        model.rewrite_haste_line(spells);
        assert_eq!(model.haste_line, "");
    }

    fn spawner(larva: u8, injects: u8, inject_remaining_ticks: u32) -> LarvaSpawnerView {
        LarvaSpawnerView {
            entity: EntityId(4),
            larva,
            natural_cap: 3,
            injects,
            inject_larva: if injects > 0 { 3 } else { 0 },
            inject_remaining_ticks,
            releasing: 0,
            spawn_remaining_ticks: if larva < 3 { 190 } else { 0 },
            spawn_total_ticks: 268,
        }
    }

    /// Plan `2026-12-02-morphs-larva-warpin-power` WP8: the spawner's line counts its larva and
    /// times its inject in match seconds, rounded up, and is rewritten only on a change.
    #[test]
    fn the_larva_line_counts_larva_and_times_the_inject() {
        let mut model = HudModel {
            focus: Some(focused(None, Some(spawner(2, 0, 0)))),
            ..HudModel::default()
        };
        model.rewrite_larva_line();
        assert_eq!(model.larva_count, "Larva 2");
        assert_eq!(model.larva_next, "next in 8 s");
        assert_eq!(model.larva_line, "");
        model.larva_count.push_str(" kept");
        model.rewrite_larva_line();
        assert_eq!(model.larva_count, "Larva 2 kept", "nothing changed");
        model.focus = Some(focused(None, Some(spawner(1, 2, 301))));
        model.rewrite_larva_line();
        assert_eq!(model.larva_line, "Inject +3 in 13 s (+1 queued)");
        let mut releasing = spawner(19, 0, 0);
        releasing.releasing = 2;
        model.focus = Some(focused(None, Some(releasing)));
        model.rewrite_larva_line();
        assert_eq!(model.larva_line, "Releasing 2");
        assert_eq!(model.larva_count, "Larva 19");
        assert_eq!(model.larva_next, "next when below 3");
        model.focus = Some(focused(None, None));
        model.rewrite_larva_line();
        assert!(model.larva_line.is_empty(), "no spawner, no line");
        assert!(model.larva_count.is_empty() && model.larva_next.is_empty());
    }

    /// Plan WP8: a cocoon morphs into its target; an egg hatches its product, with the count
    /// when it makes several.
    /// C-3 (plan `2026-12-09-nydus-network` D-11): a shared hold's exit shows the hold's
    /// passenger count and no slot sizes (5.0.14 `ShowCargoSize 0`), so every exit of one hold
    /// shows the same line; any other carrier shows its slots; the line is rewritten only on a
    /// change and emptied when the focus carries nothing.
    #[test]
    fn the_cargo_line_counts_a_holds_passengers_and_a_carriers_slots() {
        let exit = |entity: u32| sim_types::CarrierView {
            entity: EntityId(entity),
            slots_used: 6,
            capacity: 1020,
            unloading: false,
            cargo_stim: false,
            hold: true,
            passengers: 3,
        };
        let mut model = HudModel::default();
        for entity in [7, 9] {
            model.focus = Some(FocusedUnit {
                cargo: Some(exit(entity)),
                ..focused(None, None)
            });
            model.rewrite_cargo_line();
            assert_eq!(model.cargo_line, "Passengers 3", "exit {entity}");
        }
        model.cargo_line.push_str(" kept");
        model.rewrite_cargo_line();
        assert_eq!(model.cargo_line, "Passengers 3 kept", "nothing changed");
        let carrier = sim_types::CarrierView {
            hold: false,
            slots_used: 4,
            capacity: 8,
            passengers: 2,
            ..exit(5)
        };
        model.focus = Some(FocusedUnit {
            cargo: Some(carrier),
            ..focused(None, None)
        });
        model.rewrite_cargo_line();
        assert_eq!(model.cargo_line, "Cargo 4 / 8");
        model.focus = Some(focused(None, None));
        model.rewrite_cargo_line();
        assert_eq!(model.cargo_line, "");
    }

    #[test]
    fn the_morph_line_tells_a_cocoon_from_an_egg() {
        let mut model = HudModel::default();
        let morph = |count, hatches| MorphFocus {
            target: UnitTypeId(1),
            progress: 0.5,
            count,
            hatches,
        };
        for (focus, line) in [
            (morph(1, false), "Morphing into "),
            (morph(1, true), "Hatching "),
            (morph(2, true), "Hatching 2 × "),
        ] {
            model.focus = Some(focused(Some(focus), None));
            model.rewrite_morph_line();
            assert_eq!(model.morph_line, line, "the catalog is empty here");
        }
    }

    #[test]
    fn seconds_round_up_and_progress_counts_whole_ticks() {
        assert_eq!(seconds_up(0), 0);
        assert_eq!(seconds_up(25), 1);
        assert_eq!(seconds_up(26), 2);
        assert_eq!(seconds_up(715), 29);
        let morph = UnitMorphView {
            entity: EntityId(1),
            target: UnitTypeId(2),
            remaining_ticks: 300,
            total_ticks: 400,
            count: 1,
            hatches: false,
        };
        assert!((unit_morph_progress(&morph) - 0.25).abs() < f32::EPSILON);
        let done = UnitMorphView {
            remaining_ticks: 0,
            total_ticks: 0,
            ..morph
        };
        assert!((unit_morph_progress(&done) - 1.0).abs() < f32::EPSILON);
        // A merge's and a prep's bars share the rule; more left than the whole reads 0.
        assert!((super::share_done(27, 54) - 0.5).abs() < f32::EPSILON);
        assert!(super::share_done(90, 54).abs() < f32::EPSILON);
        assert!((super::share_done(3, 0) - 1.0).abs() < f32::EPSILON);
    }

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
