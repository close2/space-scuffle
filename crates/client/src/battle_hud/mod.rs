//! The heads-up display of a person playing one side of a battle.
//!
//! # Responsibility
//! Replaces the developer inspector under
//! [`BattleProfile::Player`](crate::battle_presentation::BattleProfile::Player): resources, supply
//! and clock along the top, selection along the bottom, a message feed above it, and a result
//! window when the match ends. This module owns the plugin, the system order and the rectangles
//! the panels occupy.
//!
//! # How it fits
//! ```text
//! CollectIntent        battle_hud_system, battle_result_system, draw_match_notices, then
//!                      lab_ui_system computes the world rectangle
//!                      apply_hud_intent, before take_turns
//! InputTurn            select_idle_worker, show_next_base and collect_card_keys, after collect_key_intent
//! PreparePresentation  sync_live_battle_system, refresh_hud_model, refresh_battle_fog,
//!                      apply_battle_fog, refresh_hud_focus, collect_battle_feed,
//!                      refresh_command_card, refresh_queue_panel, refresh_result_screen,
//!                      refresh_match_notices;
//!                      sync_attack_snapshots after refresh_battle_fog
//! Present              update_placement_preview, update_planned_sites, update_module_hosts,
//!                      update_power_rings,
//!                      update_zone_rings
//! ```
//! `apply_battle_fog` alone also runs under `Sandbox`, where there is no fog, because a housed
//! unit is hidden for every viewer (plan `2026-11-24-hidden-harvesters` Amendment 2, B-357).
//! The bars are egui panels drawn before [`lab_ui_system`](crate::lab_ui_system) measures what is
//! left, so that rectangle is both the camera viewport and the hit test
//! [`sample_input_ownership`](crate::input_policy::sample_input_ownership) applies: a press on a
//! panel cannot reach the world, with no second mechanism to keep in step. The result window
//! floats and reserves nothing: that same system refuses the world any pointer over it.
//!
//! This module depends on `battle_input` and `battle_pipeline`, never the reverse. The HUD reads
//! [`HudModel`](model::HudModel), which is filled from a viewer-scoped
//! [`PlayerView`](sim_types::PlayerView), and never reads the world while drawing.
//!
//! # Invariants
//! - Every system here runs only under the `Player` profile, except `apply_battle_fog`, which
//!   under `Sandbox` hides housed units and touches no other bubble.
//! - Nothing here names a unit or structure: all text comes from catalog data.
//! - [`HudGeometry`] holds only rectangles drawn on the current frame.

pub mod actions;
pub mod attack_snapshots;
pub mod base_view;
pub mod borrowed_letters;
pub mod card;
pub mod card_names;
pub mod card_panel;
pub mod card_words;
pub mod catalog;
pub mod feed;
pub mod first_hint;
pub mod fog;
pub mod forms;
pub mod held_back;
pub mod idle_workers;
pub mod look;
pub mod match_notices;
pub mod model;
pub mod module_hosts;
pub mod panels;
pub mod placement;
pub mod planned_sites;
pub mod power_rings;
pub mod queue;
pub mod result;
pub mod selection_panel;
pub mod square_clicks;
pub mod squares;
pub mod zone_rings;

use bevy::prelude::*;
use bevy_egui::egui;

use crate::battle_input::collect_key_intent;
use crate::battle_input::turns::{take_turns, InputTurn};
use crate::battle_pipeline::fog::BattleFog;
use crate::battle_pipeline::BattleSet;
use crate::battle_presentation::BattleProfile;
use crate::bubble_look::BubbleLook;
use crate::input_bindings::COMMAND_CARD_SLOTS;
use crate::sound::volume::SoundVolume;
use crate::unit_haze::UnitHaze;

/// Visible rectangles of HUD surfaces and controls, in egui points, recorded each frame.
///
/// Tests aim real pointer events with these, and they are the evidence of what was drawn. A field
/// is `None` when that surface was not drawn on the current frame.
#[derive(Resource, Debug, Default)]
pub struct HudGeometry {
    /// The resource bar along the top of the window.
    pub top: Option<egui::Rect>,
    /// The command panel along the bottom of the window.
    pub bottom: Option<egui::Rect>,
    /// The failure banner above the resource bar.
    pub failure: Option<egui::Rect>,
    /// The minimap's square, in the command panel's left part or alone at the bottom left (plan
    /// `2026-12-01-minimap` D-14).
    pub minimap: Option<egui::Rect>,
    /// The portrait, right of the minimap.
    pub portrait: Option<egui::Rect>,
    /// The first square of the grid of a selection of many, a unit's or a kind's.
    pub first_tile: Option<egui::Rect>,
    /// The last square of that grid that shows a unit or a kind.
    pub last_tile: Option<egui::Rect>,
    /// The room of the selection's words, bars and grid, right of the portrait.
    pub selection_column: Option<egui::Rect>,
    /// The room of the queue, at the foot of the selection's.
    pub queue_column: Option<egui::Rect>,
    /// The right column of the command panel.
    pub card_column: Option<egui::Rect>,
    /// The message feed floating above the command panel.
    pub feed: Option<egui::Rect>,
    /// The framed block of dropped building orders, within `feed`.
    pub dropped: Option<egui::Rect>,
    /// The sign of a paused match.
    pub paused: Option<egui::Rect>,
    /// The pause button of the resource bar.
    pub pause: Option<egui::Rect>,
    /// The button lowering the simulation speed.
    pub speed_down: Option<egui::Rect>,
    /// The resource bar's button that leads to the next idle worker.
    pub idle_workers: Option<egui::Rect>,
    /// The button raising the simulation speed.
    pub speed_up: Option<egui::Rect>,
    /// The button resetting a failed battle.
    pub reset: Option<egui::Rect>,
    /// The filled command card positions, in slot order.
    pub card: [Option<egui::Rect>; COMMAND_CARD_SLOTS],
    /// The filled fixed entries of the card, in the order of [`card::CommandCard::fixed`].
    pub card_fixed: [Option<egui::Rect>; card::FIXED_SLOTS],
    /// The queue rows, front of the queue first.
    pub queue: [Option<egui::Rect>; queue::QUEUE_ROWS],
    /// The progress bar of each queue row.
    pub queue_bars: [Option<egui::Rect>; queue::QUEUE_ROWS],
    /// The button cancelling the selected foundation.
    pub queue_cancel: Option<egui::Rect>,
    /// The notices of the stalemate and reveal rules ([`match_notices`]).
    pub match_notices: Option<egui::Rect>,
    /// The note saying why the site under the pointer is refused.
    pub site_note: Option<egui::Rect>,
    /// The name, line and sentence of the watchtower or resource node looked at.
    pub map_object_card: Option<egui::Rect>,
    /// The "No power" line at the top of the selection column.
    pub power_line: Option<egui::Rect>,
    /// The focused module's or served structure's line in the selection column.
    pub module_line: Option<egui::Rect>,
    /// The focused unit's energy line in the selection column.
    pub energy_line: Option<egui::Rect>,
    /// The focused hangar unit's members line in the selection column (plan
    /// `2026-12-01-death-spawns-and-hangar-commands` D-10).
    pub hangar_line: Option<egui::Rect>,
    /// The focused structure's, cocoon's or egg's morph line in the selection column (plan
    /// `2026-12-02-morphs-larva-warpin-power` WP3, WP8).
    pub morph_line: Option<egui::Rect>,
    /// The bar of the focused larva spawner's larva count and own timer.
    pub larva_bar: Option<egui::Rect>,
    /// The focused larva spawner's inject line in the selection column (plan
    /// `2026-12-02-morphs-larva-warpin-power` WP8).
    pub larva_line: Option<egui::Rect>,
    /// The focused unit's interim placeholder line in the selection column (plan
    /// `2026-12-15-swarm-playable` D-6).
    pub placeholder_line: Option<egui::Rect>,
    /// The focused carrier's passengers line in the selection column (plan
    /// `2026-12-09-nydus-network` D-11, C-3).
    pub cargo_line: Option<egui::Rect>,
    /// The window showing how the match ended.
    pub result: Option<egui::Rect>,
    /// The line of the result window that says by name who won a network match.
    pub result_names: Option<egui::Rect>,
    /// The line of the result window that says where the other player of a network match is.
    pub result_note: Option<egui::Rect>,
    /// The button of the result window that starts a new match.
    pub play_again: Option<egui::Rect>,
    /// The button of the result window that returns to the setup screen.
    pub setup: Option<egui::Rect>,
    /// The button of the result window that leaves the game.
    pub exit: Option<egui::Rect>,
    /// Whether the result window's buttons take input on this frame
    /// ([`result::RESULT_INPUT_DELAY`]).
    pub result_ready: bool,
    /// The resource bar's button that opens the match menu.
    pub menu: Option<egui::Rect>,
    /// The names of the two players of a network match, in the resource bar.
    pub names: Option<egui::Rect>,
    /// The match menu ([`crate::skirmish::screen`]).
    pub menu_window: Option<egui::Rect>,
    /// The button of the match menu that returns to the setup screen.
    pub menu_setup: Option<egui::Rect>,
    /// The match menu's bubble looks, in the order of [`BubbleLook::ALL`].
    pub menu_looks: [Option<egui::Rect>; BubbleLook::ALL.len()],
    /// The match menu's choices of haze, in the order of [`UnitHaze::ALL`].
    pub menu_haze: [Option<egui::Rect>; UnitHaze::ALL.len()],
    /// The match menu's volumes, in the order of [`SoundVolume::ALL`]; none in a game without sound.
    pub menu_volumes: [Option<egui::Rect>; SoundVolume::ALL.len()],
    /// The button of the match menu that closes it.
    pub menu_close: Option<egui::Rect>,
    /// The button of the match menu that asks whether to give the match up.
    pub menu_surrender: Option<egui::Rect>,
    /// The button that answers the match menu's question with yes.
    pub menu_surrender_confirm: Option<egui::Rect>,
    /// The button that takes the match menu's question back.
    pub menu_surrender_back: Option<egui::Rect>,
    /// The button that answers the match menu's question about leaving with yes.
    pub menu_leave_confirm: Option<egui::Rect>,
    /// Whether that button takes input on this frame.
    pub menu_leave_ready: bool,
    /// The button that takes the match menu's question about leaving back.
    pub menu_leave_back: Option<egui::Rect>,
    /// The button of the failure banner that returns to the setup screen.
    pub failure_setup: Option<egui::Rect>,
}

/// Which optional HUD surfaces the `Player` profile draws.
///
/// The game always draws everything ([`HudLayout::default`]). A non-interactive presentation of a
/// battle, such as a recorded showcase video, may leave out the command panel,
/// which then reserves no room: the world viewport extends to the bottom of the window. Nothing
/// else changes; the selection, the card and their keys keep working, and a run that draws the
/// panel again gets it back on the next frame.
///
/// The minimap sits in the command panel's left part. A layout without the panel but with the
/// minimap draws the minimap alone at the bottom left, reserving no room; one without either
/// draws no minimap (plan `2026-12-01-minimap` D-14).
#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq)]
pub struct HudLayout {
    /// Whether the command panel (selection, queue and card) is drawn along the bottom.
    pub command_panel: bool,
    /// Whether the minimap is drawn.
    pub minimap: bool,
}

impl Default for HudLayout {
    fn default() -> Self {
        Self {
            command_panel: true,
            minimap: true,
        }
    }
}

/// Registers the HUD. Added by [`ClientAppPlugin`](crate::ClientAppPlugin) only, because the map
/// editor and the headless check present no player.
pub struct BattleHudPlugin;

/// Reads the HUD's letters and the card's short names and words when the client starts.
fn read_authored_files(app: &mut App) {
    app.init_resource::<look::HudFontFiles>()
        .init_resource::<look::HudFonts>()
        .init_resource::<card_names::CardNames>()
        .init_resource::<card_words::CardWords>()
        .add_systems(
            Startup,
            (
                look::read_hud_fonts,
                card_names::read_card_names,
                card_words::read_card_words,
            )
                .run_if(resource_equals(BattleProfile::Player)),
        );
}

impl Plugin for BattleHudPlugin {
    fn build(&self, app: &mut App) {
        // Readers take the fog as an `Option`, and its absence is what keeps `Sandbox` unfiltered.
        if app.world().get_resource::<BattleProfile>() == Some(&BattleProfile::Player) {
            app.init_resource::<BattleFog>()
                .init_resource::<attack_snapshots::AttackSnapshotPool>();
        }
        read_authored_files(app);
        app.init_resource::<HudGeometry>()
            .init_resource::<HudLayout>()
            .init_resource::<model::HudModel>()
            .init_resource::<feed::BattleFeed>()
            .init_resource::<planned_sites::PlannedSiteMarkers>()
            .init_resource::<module_hosts::ModuleHostMarkers>()
            .init_resource::<card::CommandCard>()
            .init_resource::<queue::QueuePanel>()
            .init_resource::<actions::HudIntent>()
            .init_resource::<placement::PlacementPreview>()
            .init_resource::<power_rings::PowerRingPool>()
            .init_resource::<zone_rings::ZoneRingPool>()
            .add_systems(
                Startup,
                placement::setup_placement_ghost.run_if(resource_equals(BattleProfile::Player)),
            )
            .init_resource::<result::ResultScreen>()
            .init_resource::<match_notices::MatchNotices>()
            .init_resource::<held_back::PowerLosses>()
            .add_systems(
                InputTurn,
                (
                    idle_workers::select_idle_worker,
                    base_view::show_next_base,
                    actions::collect_card_keys,
                )
                    .chain()
                    .after(collect_key_intent)
                    .run_if(resource_equals(BattleProfile::Player)),
            )
            .add_systems(
                Update,
                (
                    panels::battle_hud_system
                        .before(crate::lab_ui_system)
                        .in_set(BattleSet::CollectIntent),
                    actions::apply_hud_intent
                        .after(panels::battle_hud_system)
                        .before(take_turns)
                        .in_set(BattleSet::CollectIntent),
                    (
                        model::refresh_hud_model,
                        fog::refresh_battle_fog,
                        model::refresh_hud_focus,
                        feed::collect_battle_feed,
                        card::refresh_command_card,
                        queue::refresh_queue_panel,
                    )
                        .chain()
                        .after(crate::sync_live_battle_system)
                        .in_set(BattleSet::PreparePresentation),
                    attack_snapshots::sync_attack_snapshots
                        .after(fog::refresh_battle_fog)
                        .after(crate::fog_of_war::refresh_fog_field)
                        .in_set(BattleSet::PreparePresentation),
                    placement::update_placement_preview.in_set(BattleSet::Present),
                    planned_sites::update_planned_sites.in_set(BattleSet::Present),
                    module_hosts::update_module_hosts.in_set(BattleSet::Present),
                    // After the minimap's alerts, which empty their log for a new session.
                    held_back::report_power_losses
                        .after(crate::minimap::collect_alerts)
                        .before(crate::minimap::build_minimap_marks)
                        .in_set(BattleSet::Present),
                    power_rings::update_power_rings.in_set(BattleSet::Present),
                    zone_rings::update_zone_rings.in_set(BattleSet::Present),
                )
                    .run_if(resource_equals(BattleProfile::Player)),
            )
            .add_systems(
                Update,
                // Under every profile: a housed unit is hidden with or without fog (plan
                // `2026-11-24-hidden-harvesters` Amendment 2, B-357). Under `Player` it sits where
                // the chain above had it, between the fog refresh and the HUD's focus.
                fog::apply_battle_fog
                    .after(crate::sync_live_battle_system)
                    .after(fog::refresh_battle_fog)
                    .before(model::refresh_hud_focus)
                    .in_set(BattleSet::PreparePresentation),
            )
            .add_systems(
                Update,
                (
                    result::battle_result_system
                        .after(panels::battle_hud_system)
                        .before(crate::lab_ui_system)
                        .in_set(BattleSet::CollectIntent),
                    result::refresh_result_screen
                        .after(model::refresh_hud_model)
                        .in_set(BattleSet::PreparePresentation),
                    match_notices::draw_match_notices
                        .after(panels::battle_hud_system)
                        .before(crate::lab_ui_system)
                        .in_set(BattleSet::CollectIntent),
                    match_notices::refresh_match_notices
                        .after(model::refresh_hud_model)
                        .in_set(BattleSet::PreparePresentation),
                )
                    .run_if(resource_equals(BattleProfile::Player)),
            );
    }
}
