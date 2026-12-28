//! The command card: what the selection can do, as positions on a grid.
//!
//! # Responsibility
//! Owns [`CommandCard`] and [`derive_card`], the pure rule from the HUD's facts to fifteen positions
//! and the fixed entries. It decides what appears, in what order, and whether it can be used. It
//! issues nothing: [`actions`](super::actions) carries a pressed slot out, and
//! [`panels`](super::panels) draws the slots.
//!
//! # How it fits
//! Input is [`HudModel`], so nothing here reads the world, and everything shown was already scoped
//! to the viewer. [`refresh_command_card`] re-derives when the model reports a change or the page
//! changes, and [`actions`](super::actions) re-derives between two keys of one frame, so a key
//! always meets the page the previous key opened.
//!
//! The card is the union of what the selection can do (D-7), and a slot's key depends only on its
//! position (D-6), so no key belongs to a unit. A lock is shown rather than hidden (D-8). Shortage
//! of money or supply is not a lock: the simulation's typed rejection explains it.
//!
//! Targeted effect-tree abilities follow the mode entries, one entry per cast of the selection,
//! and arm a cast mode (plan `2026-11-10-spellcaster-mechanics` D-10). Energy and cooldown are
//! locks, read from [`PlayerView::cast_states`], because they belong to the units, not to money.
//! The tooltip of a cast, and of a mode that takes something, says the energy and cooldown the
//! catalog gives the ability.
//!
//! The units a selection of structures alone makes, by training or warp-in, lead its card, so
//! a unit keeps its key when its structure morphs into one that attacks, casts or warps in. In
//! a selection with a mobile unit they stand after that selection's commands, warp-ins where
//! trains were.
//!
//! The *types* selected decide the places of the list, never the state their units are in: an entry
//! a type can have and no unit has now (Unburrow while all stand, a cast out of its stance, Return
//! cargo with empty hands, what a foundation in the group will train) leaves its place empty, so
//! no key becomes another command while the selection stays the same types.
//!
//! The morphs of mobile units stand outside that order ([`morph_position`]): each has a position of
//! its own, counted back from the last one every page of entries has, in the catalog's order within
//! its faction, so it is on one key whatever else is selected. The list fills the positions
//! around them. A cast that destroys its caster never takes the position of such a morph, of any
//! faction and on any page, so a key learnt for a morph never blows its unit up. Two things break
//! the rule, both harmless for that reason: units of two factions in one selection, whose morphs
//! may want one position, and a type that joins the selection without the player's choice after the
//! list has taken its position. The morph that finds its position taken goes into the list.
//!
//! The places are laid out when the player makes the selection ([`CardLayout`]) and stand until the
//! player makes another one ([`BattleSelection::choices`]):
//! what is lost (a type that died out, boarded or was taken) leaves its places empty, on every
//! page, and what comes without the player's choice (the new type of a unit that morphed or merged)
//! is put on the first free place. Only a sixteenth place on a card of one page moves keys, since
//! More and Back need two. A page whose entries are all lost stays open with its Back, so a key
//! meant for it never reaches the root's commands.
//!
//! Build is outside the list too: it stands beside Stop and Hold on every page while a completed
//! selected unit can raise something, on [`BUILD_KEY`] whatever the faction and the rest of the
//! selection, and opens the build list.
//!
//! Cancel is outside the list as well: a foundation's, a morph's and a channel's stand beside Stop
//! and Hold, each on a key of its own ([`CANCEL_BUILD_KEY`], [`CANCEL_MORPH_KEY`],
//! [`CANCEL_CHANNEL_KEY`]) and on every page, so a key that trains, builds or casts never cancels.
//!
//! A selection holding a hangar unit shows its three hangar entries after Unload:
//! build one member at every selected hangar unit, cancel the newest build of one, and switch
//! automatic builds, read from [`PlayerView::hangars`] (plan
//! `2026-12-01-death-spawns-and-hangar-commands` D-9). They too take their position's key.
//!
//! A selection holding a structure that can morph shows one entry per authored morph target
//! after its train, warp-in and research entries, priced at the morph's increment and locked by the
//! morph's missing structure, from [`PlayerView::options`]; a structure whose queue ends in a
//! morph trains, researches and morphs nothing more, so it keeps those entries on the card,
//! locked as changing form unless another selected unit offers them, and shows Cancel morph
//! (plan `2026-12-02-morphs-larva-warpin-power` WP3, D-6). Like every entry they take their
//! position's key (Q0115).
//!
//! A selection holding a larva spawner shows one entry per product its larva hatch into, which
//! sends `UnitOrder::Produce` to the selected spawner with the most larva standing (the spawner
//! stands in for larva's conjoined selection, B-281), locked while no selected spawner has a
//! larva; a selected larva shows the same products as its own morphs. A selection holding a gate
//! with a warp ability shows one entry per unit it warps in, which arms
//! [`CommandMode::WarpIn`], locked while no selected gate is free. A unit in a morph (a cocoon
//! or an egg) shows the cancel entry, as a morphing structure does (plan
//! `2026-12-02-morphs-larva-warpin-power` WP8).
//!
//! A selection holding a unit that channels a cancelable spell (Graviton Beam, Neural Parasite)
//! shows a Cancel entry, which sends `UnitOrder::CancelChannel` to the selection, from
//! [`PlayerView::channel_states`] (plan `2026-12-08-control-spells` D-10).
//!
//! A selection holding a unit with an autocast switch (plan `2026-12-07-autocast-toggle` D-8;
//! 5.0.14's `Flags AutoCast`) shows the switch on the entry of its ability: a morph's entry
//! keeps its morph as the left click and switches the automatic morph by a right click, and the
//! leave entry of a mode does the same with the automatic leave (Unburrow); an
//! ability with no entry of its own (Charge) gets one after the cast entries, which switches by
//! either click. The hangar's build entry switches automatic builds by a right click (D-9). An
//! autocast that is on is drawn with the accent stroke and "(auto)" after its caption; the
//! state shown is on only when every selected unit declaring it has it on, and a click sends the
//! opposite to the whole selection. A locked entry issues nothing by either button and shows no
//! autocast. A toggle
//! (an autocast whose catalog entry names two captions, 5.0.14 `CAbilBehavior` `Flags Toggle`:
//! Attack Buildings; Amendment 1, D-A7) gets one entry captioned with the action it takes,
//! switched by its left click alone, without the stroke or "(auto)".
//!
//! A selection holding structures with a rally shows one entry per rally slot of their abilities,
//! named by data, each arming [`CommandMode::Rally`] (plan `2026-11-25-rallies` D-8). They stand
//! outside the list too, beside Stop and Hold on every page, each on its own of [`RALLY_KEYS`], so
//! a rally keeps its key and its button whatever the structure makes or morphs into.
//!
//! # Invariants
//! - Pure: [`derive_card`] depends only on its arguments, and no Bevy type but [`Resource`] is here.
//! - A slot is enabled exactly when it carries no [`CardLock`].
//! - The card is empty for an empty selection, an inspected enemy, a defeated player and a closed
//!   match.
//! - Entries that do not fit are paged, never dropped.
//! - Deriving allocates nothing once warm. Text is rewritten only for a slot that changed.

use std::fmt::Write;

use bevy::prelude::*;
use sim_types::Supply;
use sim_types::{
    AttackCommand, AutocastKey, CommandOptionView, CommandSubject, EntityId, HangarView,
    OptionLock, PlayerView, QueuedItem, UnitOrder, UnitTypeId, WarpGateView,
};

use super::catalog::{
    AbilitySpend, ArchetypeCommands, CastCommand, CastId, HangarCommands, ModeCommand, ModeId,
};
use super::model::{HudModel, SelectedFact};
use crate::battle_input::command_mode::CommandMode;
use crate::battle_pipeline::clock::SIM_TICK_PERIOD;
use crate::battle_pipeline::commands::{CastKey, CastTarget, ModeDirection};
use crate::battle_selection::BattleSelection;
use crate::input_bindings::{
    BUILD_KEY, BUILD_KEY_LABEL, CANCEL_BUILD_KEY, CANCEL_BUILD_KEY_LABEL, CANCEL_CHANNEL_KEY,
    CANCEL_CHANNEL_KEY_LABEL, CANCEL_MORPH_KEY, CANCEL_MORPH_KEY_LABEL, COMMAND_CARD_KEYS,
    COMMAND_CARD_KEY_LABELS, COMMAND_CARD_SLOTS, HOLD_POSITION_KEY, HOLD_POSITION_KEY_LABEL,
    RALLY_KEYS, RALLY_KEY_LABELS, STOP_KEY, STOP_KEY_LABEL,
};

/// Entries on a page that needs [`More`](CardAction::NextPage) or [`Back`](CardAction::Back).
pub const PAGED_ENTRIES: usize = COMMAND_CARD_SLOTS - 2;

/// Position of the entry that opens the next page, on every paged card.
const MORE_POSITION: usize = PAGED_ENTRIES;

/// Position of the entry that goes back, on every paged card.
const BACK_POSITION: usize = PAGED_ENTRIES + 1;

/// Number of fixed entries: Stop, Hold, Build, the Cancel of a foundation, of a morph and of a
/// channel, and the rally slots.
pub const FIXED_SLOTS: usize = RALLY_ENTRY + RALLY_KEYS.len();

/// The first rally slot's place among the fixed entries; the others follow.
pub(super) const RALLY_ENTRY: usize = 6;

/// Tooltip of an identity whose media cannot be presented.
pub const NO_MEDIA_TEXT: &str = "No approved media";

/// One thing a command card position can do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CardAction {
    /// Send this to the selection at once.
    Order(UnitOrder),
    /// Enter a targeted mode.
    Mode(CommandMode),
    /// Cast an ability that aims at nothing on every selected unit that would take it, at once
    /// (an `InstantSelf` effect tree, [`CastTarget::Instant`]; plan
    /// `2026-11-05-sc2-deviation-fixes` Amendment 31, D-31-5).
    CastNow(CastKey),
    /// Switch the selected units that can into or out of a unit mode (Siege Mode, Burrow).
    SwitchMode {
        /// The unit mode.
        mode: ModeId,
        /// Into it or out of it.
        direction: ModeDirection,
    },
    /// Train at the selected capable structure with the shortest queue.
    Train(UnitTypeId),
    /// Research the upgrade with this catalog ID at the selected capable structure with the
    /// shortest queue.
    Research(u32),
    /// Open the first page of structures.
    OpenBuildMenu,
    /// Show the next page of this list.
    NextPage,
    /// Show the previous page, or the root from a list's first page.
    Back,
    /// Cancel the newest member build of one selected hangar unit: the one with the most builds
    /// queued, lowest ID first ([`hangar_cancel_recipient`]; plan
    /// `2026-12-01-death-spawns-and-hangar-commands` D-9).
    CancelHangarBuild,
    /// Make this product from a larva of the selection's larva spawner (a selected spawner, or the
    /// spawner of a selected larva) with the most larva standing, lowest ID first (plan
    /// `2026-12-02-morphs-larva-warpin-power` D-9, WP8; plan `2026-12-15-swarm-playable` D-10).
    Hatch(UnitTypeId),
}

/// Which list the card is showing, and how far through it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CardPage {
    /// What the selection can do.
    Root {
        /// Zero-based page. A root page beyond the first exists only for a mixed selection whose
        /// union does not fit.
        page: u8,
    },
    /// What the selected builders can raise.
    Build {
        /// Zero-based page.
        page: u8,
    },
}

impl CardPage {
    /// The first page of the root.
    pub const HOME: Self = Self::Root { page: 0 };

    /// The page [`CardAction::Back`] leads to.
    #[must_use]
    pub const fn previous(self) -> Self {
        match self {
            Self::Root { page } => Self::Root {
                page: page.saturating_sub(1),
            },
            Self::Build { page: 0 } => Self::HOME,
            Self::Build { page } => Self::Build { page: page - 1 },
        }
    }

    /// The page [`CardAction::NextPage`] leads to. [`derive_card`] clamps it to the list.
    #[must_use]
    pub const fn next(self) -> Self {
        match self {
            Self::Root { page } => Self::Root {
                page: page.saturating_add(1),
            },
            Self::Build { page } => Self::Build {
                page: page.saturating_add(1),
            },
        }
    }

    const fn with_index(self, page: u8) -> Self {
        match self {
            Self::Root { .. } => Self::Root { page },
            Self::Build { .. } => Self::Build { page },
        }
    }

    const fn index(self) -> u8 {
        match self {
            Self::Root { page } | Self::Build { page } => page,
        }
    }
}

impl Default for CardPage {
    fn default() -> Self {
        Self::HOME
    }
}

/// The identity a slot shows, so that the slot owns no string.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CardLabel {
    /// The `attack` ability's A command: an attack-move on a point, or an attack on a unit.
    Attack,
    /// The `move` ability's Scan Move, the A command of a selection with no member that has
    /// Attack (plan `2026-11-24-attack-orders` D-4; 5.0.14 face `AcquireMove`).
    ScanMove,
    /// Opens the structure list.
    Build,
    /// Carry a load home.
    ReturnCargo,
    /// The overclock ability.
    Overclock,
    /// Empty a carrier.
    Unload,
    /// Call units into a carrier with Load All (plan `2026-12-07-transport-unload-cadence`
    /// Amendment 1, D-A11).
    LoadAll,
    /// A carrier's targeted Load of a chosen unit (plan `2026-12-09-bunker-garrison`
    /// D-12).
    LoadUnit,
    /// Cancel a foundation.
    CancelBuild,
    /// Cancel the morph of every selected structure whose queue ends in one (plan
    /// `2026-12-02-morphs-larva-warpin-power` D-6).
    CancelMorph,
    /// End the spell channel of every selected unit that channels a cancelable ability (plan
    /// `2026-12-08-control-spells` D-10; 5.0.14's `Cancel` button).
    CancelChannel,
    /// Merge the selected units that can into pairs, or, with one such unit, arm the targeted
    /// merge with a chosen partner (plan `2026-12-15-hellbat-archon-battlecruiser` D-5, §10;
    /// 5.0.14's Archon Warp, `SelectedUnits` and `WithTarget`).
    Merge,
    /// A unit mode's enter or leave command, named by the catalog.
    Mode {
        /// The unit mode.
        mode: ModeId,
        /// Which of its two commands.
        direction: ModeDirection,
    },
    /// A targeted cast, named by the catalog.
    Cast(CastId),
    /// Stop.
    Stop,
    /// Hold position.
    Hold,
    /// A catalog identity, trained or raised.
    Unit(UnitTypeId),
    /// A morph into this catalog identity (plan `2026-12-02-morphs-larva-warpin-power` WP3).
    Morph(UnitTypeId),
    /// A larva product, named by the catalog, with the units one egg makes (plan
    /// `2026-12-02-morphs-larva-warpin-power` WP8; plan `2026-12-05-half-unit-supply` D-4).
    Hatch {
        /// The unit the egg hatches.
        product: UnitTypeId,
        /// How many it hatches.
        count: u8,
    },
    /// A warp-in of this catalog identity (plan `2026-12-02-morphs-larva-warpin-power` WP8).
    WarpIn(UnitTypeId),
    /// The upgrade with this catalog ID.
    Upgrade(u32),
    /// A rally slot's entry, named by the first selected structure that has the slot (plan
    /// `2026-11-25-rallies` D-8).
    Rally {
        /// The structure whose slot names the entry.
        structure: UnitTypeId,
        /// The rally slot.
        slot: u8,
    },
    /// Build one hangar member, named by the member's catalog identity (plan
    /// `2026-12-01-death-spawns-and-hangar-commands` D-9).
    HangarBuild(UnitTypeId),
    /// Cancel the newest hangar build; `requeue` when the hangar it goes to builds by itself, so
    /// the tooltip warns that the build will be queued again (Q0138's default (a)).
    HangarCancel {
        /// Whether automatic builds will queue the cancelled build again.
        requeue: bool,
    },
    /// The hangar's automatic builds switch, showing its state.
    HangarAutoBuild {
        /// Whether every selected hangar unit that may switch builds by itself.
        on: bool,
    },
    /// An autocast with no entry of its own, named by the catalog (plan
    /// `2026-12-07-autocast-toggle` D-8: Charge).
    Autocast(AutocastKey),
    /// A toggle autocast, captioned by the catalog with the action it takes: its `enable`
    /// caption when `on` is false, its `disable` caption when it is true (plan
    /// `2026-12-07-autocast-toggle` Amendment 1, D-A7: Attack Buildings).
    Toggle {
        /// The autocast's key.
        key: AutocastKey,
        /// Whether every selected unit declaring it has it on, so the entry turns it off.
        on: bool,
    },
    /// The creep generation switch (5.0.14 `GenerateCreep`; plan `2026-12-02-creep` WP6):
    /// "Generate Creep" when `on` is false, "Stop Creep" when it is true.
    CreepGeneration {
        /// Whether every selected unit with a switch has it on, so the entry turns it off.
        on: bool,
    },
    /// The next page.
    More,
    /// The previous page.
    Back,
}

/// Why a slot cannot be used now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CardLock {
    /// The simulation's own account of what is missing.
    Option(OptionLock),
    /// The product has no media the client could present.
    NoMedia,
    /// The ability needs this upgrade first, if the catalog names one.
    NeedsResearch(Option<u32>),
    /// The ability needs this upgrade first, and one of the viewer's structures is researching it.
    ResearchUnderWay(u32),
    /// Every unit that could morph stands in a mode that must be left first; this is the first
    /// one's.
    InMode(ModeId),
    /// Every unit that could take the command is switching a mode, or every structure that
    /// offers it is changing form.
    Transforming,
    /// Every unit that could cast it is waiting for the ability's cooldown.
    Cooldown,
    /// Every unit that could cast it has less energy than it costs.
    NeedsEnergy {
        /// What the cast costs the holder nearest to casting.
        need: u32,
        /// What that holder has, in whole points.
        have: u32,
    },
    /// No selected hangar unit has room for another build, in its count or its queue.
    HangarFull,
    /// No selected hangar unit has a build queued.
    NothingQueued,
    /// No selected larva spawner has a larva standing (plan `2026-12-02-morphs-larva-warpin-power`
    /// WP8).
    NoLarva,
    /// Every selected gate that warps the unit in is waiting for its charge or morphing (plan WP8).
    Recharging,
    /// Every structure that would do it stands without power.
    Unpowered,
    /// Every unit that could cast it is still warping in.
    Arriving,
}

/// Appended to the caption of an entry whose autocast is on (plan `2026-12-07-autocast-toggle`
/// D-8).
pub const AUTOCAST_SUFFIX: &str = " (auto)";

/// Tooltip of a hangar build entry with no room in any selected hangar.
pub const HANGAR_FULL_TEXT: &str = "The hangar is full";

/// Tooltip of a hangar cancel entry with nothing queued.
pub const NOTHING_QUEUED_TEXT: &str = "No build queued";

/// Tooltip of a hangar cancel entry whose hangar builds by itself (Q0138's default (a)).
pub const REQUEUE_TEXT: &str = "Auto-build will queue again";

/// First line of the tooltip of a larva product entry while no selected spawner has a larva; how
/// larva come follows it.
pub const NO_LARVA_TEXT: &str = "No larva";

/// Tooltip of a warp-in entry while every selected gate recharges.
pub const RECHARGING_TEXT: &str = "Recharging";

/// Tooltip of an entry whose structures all stand without power.
pub const UNPOWERED_TEXT: &str = "No power";

/// Tooltip of a cast entry whose casters are all still warping in.
pub const ARRIVING_TEXT: &str = "Still warping in";

/// Tooltip of a mode entry whose units are all switching.
pub const TRANSFORMING_TEXT: &str = "Transforming";

/// Tooltip of a cast entry whose casters are all cooling down.
pub const COOLDOWN_TEXT: &str = "Cooling down";

/// Tooltip of a cast entry whose casters all lack the energy, before the two numbers.
pub const NEEDS_ENERGY_TEXT: &str = "Not enough energy";

/// What a slot costs, for its tooltip.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CardPrice {
    /// Mineral cost.
    pub minerals: u32,
    /// Gas cost.
    pub gas: u32,
    /// Supply the job reserves, exact in half units (plan `2026-12-05-half-unit-supply` D-9).
    pub supply: Supply,
}

/// One filled position.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CardSlot {
    /// What pressing it does.
    pub action: CardAction,
    /// Whether it can be used now: `lock.is_none()`.
    pub enabled: bool,
    /// Which key shows on the button, and fires it.
    pub key: KeyCode,
    /// Identity in the catalog.
    pub label: CardLabel,
    /// First reason this cannot be used, if any.
    pub lock: Option<CardLock>,
    /// What it costs, if it costs anything.
    pub price: Option<CardPrice>,
    /// What using its ability takes of the caster, if it takes anything.
    pub spend: Option<AbilitySpend>,
    /// What a right click does, if anything (plan `2026-12-07-autocast-toggle` D-8: an autocast
    /// switch). A locked slot issues it no more than its primary action.
    pub secondary: Option<CardAction>,
    /// The autocast state the slot shows, if it carries a switch: on when every selected unit
    /// declaring it has it on and the entry is not locked.
    pub autocast: Option<bool>,
}

/// The cached words of one slot.
#[derive(Debug, Default)]
pub struct SlotText {
    /// Key and name, as drawn on the button.
    pub caption: String,
    /// The name alone, without its key and verb, as drawn on the button.
    pub name: String,
    /// The authored short name, for a button too narrow for `name`. Empty where there is none.
    pub short_name: String,
    /// The reason it is locked, otherwise its price. Empty when it has neither.
    pub tooltip: String,
    /// The price in minerals, as drawn on the button. Empty without a price.
    pub minerals: String,
    /// The price in gas, as drawn on the button. Empty without a price.
    pub gas: String,
}

/// The card on show.
#[derive(Resource, Debug, Default)]
pub struct CommandCard {
    /// The fifteen positions, in the reading order of
    /// [`COMMAND_CARD_KEYS`](crate::input_bindings::COMMAND_CARD_KEYS).
    pub slots: [Option<CardSlot>; COMMAND_CARD_SLOTS],
    /// Stop, Hold, Build, the three Cancels and the rally slots, in this order, each on its own key
    /// on every page.
    pub fixed: [Option<CardSlot>; FIXED_SLOTS],
    /// The list on show.
    pub page: CardPage,
    /// Words of `slots`, by position.
    pub text: [SlotText; COMMAND_CARD_SLOTS],
    /// Words of `fixed`, by position.
    pub fixed_text: [SlotText; FIXED_SLOTS],
    derived_page: Option<CardPage>,
    layout: CardLayout,
    seen_refills: u64,
    seen_selection: u64,
    seen_choices: u64,
    seen_mode: CommandMode,
}

impl CommandCard {
    /// Catches the card up with the model and the page: back to the root if the player changed
    /// the selection since this card last looked, then derived again if anything moved. A
    /// selection that only lost members keeps the page and the place of every entry; one the
    /// player made again, of the same units too, is laid out afresh.
    ///
    /// The refresh and a key between two refreshes both come here, so a page a key opens for the
    /// new selection is not closed again by the refresh that follows.
    pub fn follow_selection(&mut self, model: &HudModel) {
        if self.seen_selection != model.selection_changes() {
            self.seen_selection = model.selection_changes();
            self.page = CardPage::HOME;
            self.derived_page = None;
        }
        if self.seen_choices != model.selection_choices() {
            self.seen_choices = model.selection_choices();
            self.layout.clear();
            self.derived_page = None;
        }
        if self.seen_refills != model.refills() || self.derived_page != Some(self.page) {
            self.seen_refills = model.refills();
            derive_card(model, model.selected_facts(), self);
            self.derived_page = Some(self.page);
        }
    }
}

/// Which command a place of the card holds, whatever its state, caption or lock is now: two
/// entries with one identity are the same command, and take the same key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PlaceId {
    /// The A command, Attack or Scan Move, a garrison's too.
    Attack,
    Mode(ModeId, ModeDirection),
    Cast(CastId),
    /// An autocast or a toggle with an entry of its own.
    Autocast(AutocastKey),
    Merge,
    ReturnCargo,
    Overclock,
    /// A unit carrier's targeted Unload All At.
    UnloadAt,
    /// A structure carrier's untargeted Unload All.
    UnloadAll,
    LoadAll,
    LoadUnit,
    /// A garrison's Stop.
    Stop,
    HangarBuild,
    HangarCancel,
    HangarAutoBuild,
    CreepGeneration,
    /// A unit trained at a structure.
    Train(UnitTypeId),
    /// A structure raised by a builder.
    Raise(UnitTypeId),
    WarpIn(UnitTypeId),
    Research(u32),
    /// A morph, or a larva product.
    Morph(UnitTypeId),
    /// A rally slot.
    Rally(u8),
}

impl PlaceId {
    /// The place of what `subject` makes.
    const fn of_subject(subject: CommandSubject) -> Self {
        match subject {
            CommandSubject::Train(unit_type) => Self::Train(unit_type),
            CommandSubject::Raise(unit_type) => Self::Raise(unit_type),
            CommandSubject::Research(upgrade) => Self::Research(upgrade),
            CommandSubject::Morph(unit_type) => Self::Morph(unit_type),
            CommandSubject::Warp(unit_type) => Self::WarpIn(unit_type),
        }
    }

    /// This place without an entry: one the selection's types can have and its units do not have
    /// now, which stays empty so that the entries behind it keep their keys.
    const fn empty(self) -> Place {
        Place {
            id: self,
            stand_in: None,
            entry: None,
        }
    }

    /// This place with `entry`.
    const fn with(self, entry: CardEntry) -> Place {
        Place {
            id: self,
            stand_in: None,
            entry: Some(entry),
        }
    }
}

/// One place in the card's list, with its entry if the selection has it now.
struct Place {
    id: PlaceId,
    /// The place this entry takes while it has none of its own: that of the same unit made the
    /// other way, by training or by warp-in, when the selection does not make it so now.
    stand_in: Option<PlaceId>,
    entry: Option<CardEntry>,
}

/// The order of the card's places since the player last made the selection. It only grows until it
/// is cleared, so a place never moves.
#[derive(Debug, Default)]
struct CardLayout {
    /// The places of the root, over all its pages; `None` where nothing stands yet.
    root: Vec<Option<PlaceId>>,
    /// The places of the build list; empty until it is first shown.
    build: Vec<Option<PlaceId>>,
}

impl CardLayout {
    /// Forgets every place and keeps the storage.
    fn clear(&mut self) {
        self.root.clear();
        self.build.clear();
    }
}

/// The index of `place` in the list `places`: its own, else its stand-in's.
fn index_of(places: &[Option<PlaceId>], place: &Place) -> Option<usize> {
    let find = |id: PlaceId| places.iter().position(|candidate| *candidate == Some(id));
    find(place.id).or_else(|| place.stand_in.and_then(find))
}

/// The position of the morph of a mobile unit that is number `rank` among those of its faction
/// ([`CommandCatalog::unit_morph_rank`](super::catalog::CommandCatalog::unit_morph_rank)): counted
/// back from the last position that is never More or Back, so it is the same on a card with pages
/// and on one without. `None` past the first position.
const fn morph_position(rank: usize) -> Option<usize> {
    MORE_POSITION.checked_sub(rank + 1)
}

/// Whether a cast that destroys its caster may not stand at `index` of the root's places, because
/// on some page of some card a unit's morph has that key.
fn is_a_morphs_key(model: &HudModel, index: usize) -> bool {
    // Indices of a card without pages differ from this only at 13 and 14, which no morph has.
    (0..model.catalog.most_unit_morphs())
        .any(|rank| morph_position(rank) == Some(index % PAGED_ENTRIES))
}

/// Puts `id` into `places` at `wanted` if that is free, else at the first free index it may take,
/// and returns its index.
fn settle(
    model: &HudModel,
    places: &mut Vec<Option<PlaceId>>,
    id: PlaceId,
    wanted: Option<usize>,
) -> usize {
    let destroys = matches!(id, PlaceId::Cast(cast)
        if model.catalog.cast(cast).is_some_and(|labels| labels.destroys_caster));
    let free = |index: &usize| places.get(*index).is_none_or(Option::is_none);
    let index = wanted
        .filter(free)
        .or_else(|| {
            (0..places.len() + COMMAND_CARD_SLOTS)
                .filter(free)
                .find(|index| !destroys || !is_a_morphs_key(model, *index))
        })
        .unwrap_or(places.len());
    if places.len() <= index {
        places.resize(index + 1, None);
    }
    places[index] = Some(id);
    index
}

/// Gives the morph of every selected mobile type its own position, before the list fills the rest.
fn settle_unit_morphs(model: &HudModel, facts: &[SelectedFact], places: &mut Vec<Option<PlaceId>>) {
    for target in kinds(model, facts).flat_map(|archetype| &archetype.morphs) {
        let Some(rank) = model.catalog.unit_morph_rank(*target) else {
            continue;
        };
        let id = PlaceId::Morph(*target);
        if !places.contains(&Some(id)) {
            settle(model, places, id, morph_position(rank));
        }
    }
}

/// One candidate entry, before it has a position.
struct CardEntry {
    action: CardAction,
    label: CardLabel,
    lock: Option<CardLock>,
    price: Option<CardPrice>,
    spend: Option<AbilitySpend>,
    secondary: Option<CardAction>,
    autocast: Option<bool>,
}

impl CardEntry {
    const fn free(action: CardAction, label: CardLabel) -> Self {
        Self {
            action,
            label,
            lock: None,
            price: None,
            spend: None,
            secondary: None,
            autocast: None,
        }
    }

    /// This entry with what its ability takes of the caster, if it takes anything.
    fn with_spend(mut self, spend: AbilitySpend) -> Self {
        self.spend = (spend != AbilitySpend::default()).then_some(spend);
        self
    }

    /// This entry with the autocast switch `key` as its right click, showing `state` (plan
    /// `2026-12-07-autocast-toggle` D-8).
    fn with_switch(mut self, key: AutocastKey, state: AutocastState) -> Self {
        self.secondary = Some(state.action(key));
        self.autocast = Some(state.on);
        self
    }
}

/// What the selection shows of one autocast (plan `2026-12-07-autocast-toggle` D-8).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct AutocastState {
    /// Whether every selected completed unit declaring it has it on.
    on: bool,
    /// Whether every such unit still lacks the research its ability needs.
    locked: bool,
    /// The upgrade the first such unit's ability needs, for the lock's tooltip.
    unlock: Option<u32>,
}

impl AutocastState {
    /// The switch to the opposite of the state shown, for the whole selection.
    const fn action(self, key: AutocastKey) -> CardAction {
        CardAction::Order(UnitOrder::SetAutocast {
            ability: key,
            on: !self.on,
        })
    }
}

/// The state of the autocast `key` over the selected completed units that declare it and that
/// the view lists, if any does (plan `2026-12-07-autocast-toggle` D-7, D-8).
fn autocast_state(
    model: &HudModel,
    facts: &[SelectedFact],
    key: AutocastKey,
) -> Option<AutocastState> {
    let mut holders = facts
        .iter()
        .filter(|fact| !fact.foundation)
        .filter_map(|fact| {
            let command = model
                .catalog
                .archetype(fact.unit_type)?
                .autocasts
                .iter()
                .find(|command| command.key == key)?;
            let view = model.view.autocasts.get(
                model
                    .view
                    .autocasts
                    .binary_search_by_key(&fact.id, |view| view.entity)
                    .ok()?,
            )?;
            let index = usize::from(command.index);
            Some((
                view.on.is_on(index),
                view.locked.is_on(index),
                command.unlock,
            ))
        })
        .peekable();
    let &(_, _, unlock) = holders.peek()?;
    let mut state = AutocastState {
        on: true,
        locked: true,
        unlock,
    };
    for (on, locked, _) in holders {
        state.on &= on;
        state.locked &= locked;
    }
    Some(state)
}

/// A selected unit that can act on its archetype, which rules out a foundation.
fn completed<'a>(
    model: &'a HudModel,
    facts: &'a [SelectedFact],
) -> impl Iterator<Item = &'a ArchetypeCommands> {
    facts
        .iter()
        .filter(|fact| !fact.foundation)
        .filter_map(|fact| model.catalog.archetype(fact.unit_type))
}

/// The archetypes of the whole selection, foundations included: what decides the places of a card,
/// whatever state each unit is in.
fn kinds<'a>(
    model: &'a HudModel,
    facts: &'a [SelectedFact],
) -> impl Iterator<Item = &'a ArchetypeCommands> {
    facts
        .iter()
        .filter_map(|fact| model.catalog.archetype(fact.unit_type))
}

/// Whether some stance of `archetype` has an A command.
fn has_a_command(archetype: &ArchetypeCommands) -> bool {
    std::iter::once(&archetype.default_orders)
        .chain(&archetype.mode_orders)
        .any(|orders| orders.attack != AttackCommand::None)
}

/// Whether the viewer's `id` is morphing: a structure whose queue ends in a morph job, which
/// closes the queue behind it (plan `2026-12-02-morphs-larva-warpin-power` D-6), or a unit in a
/// unit morph, a cocoon or an egg (D-5, WP8).
fn morphing(view: &PlayerView, id: EntityId) -> bool {
    view.unit_morph(id).is_some()
        || view.queue_of(id).is_some_and(|queue| {
            view.jobs_of(queue)
                .last()
                .is_some_and(|job| matches!(job.item, QueuedItem::Morph(_)))
        })
}

/// Larva standing at the viewer's spawner `id`; 0 for anything else.
fn standing_larva(view: &PlayerView, id: EntityId) -> u8 {
    view.larva_spawner(id).map_or(0, |spawner| spawner.larva)
}

/// The viewer's spawners through which the selection makes the larva product `product`: each
/// selected finished spawner that makes it, and the living spawner of each selected standing
/// larva that morphs into it (plan `2026-12-15-swarm-playable` D-10: a larva selection trains
/// through its hatchery, as 5.0.14's conjoined larva do). A spawner may repeat.
fn larva_sources<'a>(
    model: &'a HudModel,
    facts: &'a [SelectedFact],
    product: UnitTypeId,
) -> impl Iterator<Item = EntityId> + 'a {
    facts
        .iter()
        .filter(|fact| !fact.foundation)
        .filter_map(move |fact| {
            let archetype = model.catalog.archetype(fact.unit_type)?;
            if archetype.larva_products.contains(&product) {
                return Some(fact.id);
            }
            let spawner = model.view.larva_of(fact.id)?;
            (archetype.morphs.contains(&product) && model.view.larva_spawner(spawner).is_some())
                .then_some(spawner)
        })
}

/// The spawner of the selection ([`larva_sources`]) whose larva hatch `product` with the most
/// larva left, lowest ID first, as UI policy (plan `2026-12-02-morphs-larva-warpin-power` WP8;
/// plan `2026-12-15-swarm-playable` D-10, Q0227 U-64: a press from larva of several hatcheries
/// goes the same way). `ordered(id)` counts the products ordered from `id` and not yet delivered,
/// which spend its larva, so two presses in one frame spread out. `None` when no spawner of the
/// selection makes it.
#[must_use]
pub fn hatch_recipient(
    model: &HudModel,
    facts: &[SelectedFact],
    product: UnitTypeId,
    ordered: impl Fn(EntityId) -> usize,
) -> Option<EntityId> {
    larva_sources(model, facts, product)
        .map(|spawner| {
            let left =
                usize::from(standing_larva(&model.view, spawner)).saturating_sub(ordered(spawner));
            (left, std::cmp::Reverse(spawner))
        })
        .max()
        .map(|(_, std::cmp::Reverse(id))| id)
}

/// The lock of a larva product made through the selection's spawners ([`larva_sources`]): none
/// while one has a larva.
fn larva_lock(model: &HudModel, facts: &[SelectedFact], product: UnitTypeId) -> Option<CardLock> {
    let standing = larva_sources(model, facts, product)
        .any(|spawner| standing_larva(&model.view, spawner) > 0);
    (!standing).then_some(CardLock::NoLarva)
}

/// The lock of a warp-in of `product` from the selected gates that warp it in: none while one is
/// free (charged, powered, not morphing), [`CardLock::Unpowered`] when every one is unpowered,
/// otherwise [`CardLock::Recharging`].
fn warp_lock(model: &HudModel, facts: &[SelectedFact], product: UnitTypeId) -> Option<CardLock> {
    let view = &model.view;
    let mut gates = facts
        .iter()
        .filter(|fact| !fact.foundation)
        .filter(|fact| {
            model
                .catalog
                .archetype(fact.unit_type)
                .is_some_and(|archetype| archetype.warps.contains(&product))
        })
        .map(|fact| (view.warp_gate(fact.id), morphing(view, fact.id)))
        .peekable();
    gates.peek()?;
    let mut all_unpowered = true;
    for (gate, morphs) in gates {
        if gate.is_some_and(WarpGateView::is_ready) && !morphs {
            return None;
        }
        all_unpowered &= gate.is_some_and(|gate| gate.unpowered);
    }
    Some(if all_unpowered {
        CardLock::Unpowered
    } else {
        CardLock::Recharging
    })
}

/// A selected unit that can still be given production: completed and not morphing. A
/// morphing structure admits no train, research or morph behind its morph ([`offer`]).
fn producing<'a>(
    model: &'a HudModel,
    facts: &'a [SelectedFact],
) -> impl Iterator<Item = &'a ArchetypeCommands> {
    facts
        .iter()
        .filter(|fact| !fact.foundation && !morphing(&model.view, fact.id))
        .filter_map(|fact| model.catalog.archetype(fact.unit_type))
}

fn sorted_contains(sorted: &[EntityId], id: EntityId) -> bool {
    sorted.binary_search(&id).is_ok()
}

fn carries_passengers(view: &PlayerView, id: EntityId) -> bool {
    view.carriers
        .binary_search_by_key(&id, |carrier| carrier.entity)
        .is_ok_and(|index| view.carriers[index].slots_used > 0)
}

/// The view of the viewer's hangar unit `id`, if it is one.
fn hangar_view(view: &PlayerView, id: EntityId) -> Option<&HangarView> {
    view.hangars
        .binary_search_by_key(&id, |hangar| hangar.entity)
        .ok()
        .and_then(|index| view.hangars.get(index))
}

/// The selected hangar units with their hangar's card facts and their view, in selection order.
fn hangar_holders<'a>(
    model: &'a HudModel,
    facts: &'a [SelectedFact],
) -> impl Iterator<Item = (HangarCommands, Option<&'a HangarView>)> + 'a {
    facts
        .iter()
        .filter(|fact| !fact.foundation)
        .filter_map(move |fact| {
            let commands = model.catalog.archetype(fact.unit_type)?.hangar?;
            Some((commands, hangar_view(&model.view, fact.id)))
        })
}

/// The selected hangar unit a cancel goes to: the one with the most builds queued, lowest ID
/// first, as UI policy beside the shortest-queue rule of training (plan
/// `2026-12-01-death-spawns-and-hangar-commands` D-9). `None` when none has a build queued.
#[must_use]
pub fn hangar_cancel_recipient<'a>(
    model: &'a HudModel,
    facts: &[SelectedFact],
) -> Option<&'a HangarView> {
    facts
        .iter()
        .filter(|fact| !fact.foundation)
        .filter_map(|fact| hangar_view(&model.view, fact.id))
        .filter(|hangar| hangar.queued > 0)
        .min_by_key(|hangar| (std::cmp::Reverse(hangar.queued), hangar.entity))
}

/// Calls `emit` with the hangar entries of the selection, if it holds a hangar unit (plan
/// `2026-12-01-death-spawns-and-hangar-commands` D-9): build (to the whole selection, priced,
/// locked when no selected hangar has room), cancel (to one, locked when nothing is queued), and
/// the switch, when some selected hangar may switch.
fn hangar_entries(model: &HudModel, facts: &[SelectedFact], mut emit: impl FnMut(Place)) {
    let Some((first, _)) = hangar_holders(model, facts).next() else {
        return;
    };
    let room = hangar_holders(model, facts).any(|(_, view)| view.is_some_and(HangarView::has_room));
    let switchable =
        || hangar_holders(model, facts).filter(|(commands, _)| commands.auto_build_toggle);
    let auto_build = switchable()
        .next()
        .map(|_| switchable().all(|(_, view)| view.is_some_and(|hangar| hangar.auto_build)));
    // The build entry is the 5.0.14 `AutoBuild` button: a right click switches automatic builds
    // (plan `2026-12-07-autocast-toggle` D-9), as the separate switch entry below does.
    emit(PlaceId::HangarBuild.with(CardEntry {
        action: CardAction::Order(UnitOrder::HangarBuild),
        label: CardLabel::HangarBuild(first.member),
        lock: (!room).then_some(CardLock::HangarFull),
        price: Some(CardPrice {
            minerals: first.minerals,
            gas: first.gas,
            supply: Supply::ZERO,
        }),
        spend: None,
        secondary:
            auto_build.map(|on| CardAction::Order(UnitOrder::SetHangarAutoBuild { enabled: !on })),
        autocast: auto_build,
    }));
    let recipient = hangar_cancel_recipient(model, facts);
    emit(PlaceId::HangarCancel.with(CardEntry {
        lock: recipient.is_none().then_some(CardLock::NothingQueued),
        ..CardEntry::free(
            CardAction::CancelHangarBuild,
            CardLabel::HangarCancel {
                requeue: recipient.is_some_and(|hangar| hangar.auto_build),
            },
        )
    }));
    if let Some(on) = auto_build {
        emit(PlaceId::HangarAutoBuild.with(CardEntry::free(
            CardAction::Order(UnitOrder::SetHangarAutoBuild { enabled: !on }),
            CardLabel::HangarAutoBuild { on },
        )));
    }
}

/// The creep generation entry, if a selected unit has a switch (plan `2026-12-02-creep` WP6),
/// from the view's `creep_generation`. When every such unit has it on, the entry turns it off
/// and is never locked; otherwise it turns it on, locked by the first unit's missing structure
/// when every unit whose switch is off is locked.
fn creep_generation_entry(model: &HudModel, facts: &[SelectedFact]) -> Option<CardEntry> {
    let view = &model.view;
    let holders = || {
        facts
            .iter()
            .filter(|fact| !fact.foundation)
            .filter_map(|fact| {
                view.creep_generation
                    .binary_search_by_key(&fact.id, |entry| entry.entity)
                    .ok()
                    .and_then(|index| view.creep_generation.get(index))
            })
    };
    holders().next()?;
    let on = holders().all(|entry| entry.on);
    let lock = if on {
        None
    } else {
        holders()
            .filter(|entry| !entry.on)
            .map(|entry| entry.lock)
            .try_fold(None, |first: Option<OptionLock>, lock| {
                lock.map(|lock| first.or(Some(lock)))
            })
            .flatten()
            .map(CardLock::Option)
    };
    Some(CardEntry {
        lock,
        ..CardEntry::free(
            CardAction::Order(UnitOrder::SetCreepGeneration { on: !on }),
            CardLabel::CreepGeneration { on },
        )
    })
}

/// The lock of `option`, media first: a player cannot do anything about that one.
fn option_lock(model: &HudModel, option: &CommandOptionView) -> Option<CardLock> {
    let product = match option.subject {
        CommandSubject::Train(unit_type)
        | CommandSubject::Raise(unit_type)
        | CommandSubject::Morph(unit_type)
        | CommandSubject::Warp(unit_type) => Some(unit_type),
        CommandSubject::Research(_) => None,
    };
    let unpresentable = product
        .and_then(|unit_type| model.catalog.archetype(unit_type))
        .is_some_and(|archetype| archetype.unpresentable.is_some());
    if unpresentable {
        Some(CardLock::NoMedia)
    } else {
        option.lock.map(CardLock::Option)
    }
}

/// The lock of an ability that needs `upgrade` first: under way while one of the viewer's
/// structures researches it.
fn research_lock(model: &HudModel, upgrade: Option<u32>) -> CardLock {
    let under_way = upgrade.filter(|upgrade| {
        model.view.options.iter().any(|option| {
            option.subject == CommandSubject::Research(*upgrade)
                && option.lock == Some(OptionLock::Researching)
        })
    });
    under_way.map_or(CardLock::NeedsResearch(upgrade), CardLock::ResearchUnderWay)
}

fn option_entry(
    model: &HudModel,
    option: &CommandOptionView,
    action: CardAction,
    label: CardLabel,
) -> CardEntry {
    CardEntry {
        action,
        label,
        lock: option_lock(model, option),
        price: Some(CardPrice {
            minerals: option.minerals,
            gas: option.gas,
            supply: option.supply,
        }),
        spend: None,
        secondary: None,
        autocast: None,
    }
}

/// The overclock entry, if a selected unit has that ability.
fn overclock_entry(model: &HudModel, facts: &[SelectedFact]) -> Option<CardEntry> {
    let holders = || {
        facts
            .iter()
            .filter(|fact| !fact.foundation)
            .filter_map(|fact| {
                let archetype = model.catalog.archetype(fact.unit_type)?;
                archetype
                    .overclock
                    .then_some((fact.unit_type, archetype.overclock_unlock))
            })
    };
    let (_, unlock) = holders().next()?;
    let ready = holders()
        .any(|(unit_type, _)| model.view.overclock_ready.binary_search(&unit_type).is_ok());
    Some(CardEntry {
        lock: (!ready).then(|| research_lock(model, unlock)),
        ..CardEntry::free(CardAction::Order(UnitOrder::UseStim), CardLabel::Overclock)
    })
}

/// The selected units that hold a command for `mode`, with that command.
fn mode_holders<'a>(
    model: &'a HudModel,
    facts: &'a [SelectedFact],
    mode: ModeId,
) -> impl Iterator<Item = (&'a SelectedFact, ModeCommand)> + 'a {
    facts
        .iter()
        .filter(|fact| !fact.foundation)
        .filter_map(move |fact| {
            let archetype = model.catalog.archetype(fact.unit_type)?;
            let command = archetype
                .modes
                .iter()
                .find(|command| command.mode == mode)?;
            Some((fact, *command))
        })
}

/// Which way `fact` switches `command`'s mode, and whether it is channelling now, from the view.
fn mode_side(model: &HudModel, fact: &SelectedFact, command: ModeCommand) -> (ModeDirection, bool) {
    let states = &model.view.mode_states;
    let state = states
        .binary_search_by_key(&fact.id, |state| state.entity)
        .ok()
        .map(|index| states[index]);
    let settles_in_mode = state.is_some_and(|state| state.settled_mode == Some(command.mode_index));
    let direction = if settles_in_mode {
        ModeDirection::Leave
    } else {
        ModeDirection::Enter
    };
    (direction, state.is_some_and(|state| state.channeling))
}

/// The entry of `mode` in `direction`, if a selected unit would switch that way.
///
/// Locked by research when every contributor's ability is locked, and as transforming when
/// every unlocked contributor is channelling (D-8 of the plan: shown, not hidden).
fn mode_entry(
    model: &HudModel,
    facts: &[SelectedFact],
    mode: ModeId,
    direction: ModeDirection,
) -> Option<CardEntry> {
    let locks = &model.view.ability_locks;
    let contributors = || {
        mode_holders(model, facts, mode).filter_map(|(fact, command)| {
            let (side, channeling) = mode_side(model, fact, command);
            let locked = locks
                .binary_search(&sim_types::AbilityLockView {
                    unit_type: fact.unit_type,
                    ability_index: command.ability_index,
                })
                .is_ok();
            let powerless = model.is_unpowered(fact.id);
            (side == direction).then_some((command, locked, channeling, powerless))
        })
    };
    let (first, ..) = contributors().next()?;
    let free = || contributors().filter(|(_, locked, ..)| !locked);
    let lock = if contributors().all(|(_, locked, ..)| locked) {
        Some(research_lock(model, first.unlock))
    } else if free().all(|(.., powerless)| powerless) {
        Some(CardLock::Unpowered)
    } else if free().all(|(_, _, channeling, _)| channeling) {
        Some(CardLock::Transforming)
    } else {
        None
    };
    // Entering a zoned mode aims at a point first (plan
    // `2026-12-08-liberator-defender-viking-landing` C-2); every other switch is sent at once.
    let action = match (direction, first.zone) {
        (ModeDirection::Enter, Some(key)) => CardAction::Mode(CommandMode::ZoneAtPoint(key)),
        _ => CardAction::SwitchMode { mode, direction },
    };
    let spend = match direction {
        ModeDirection::Enter => first.enter_spend,
        ModeDirection::Leave => first.leave_spend,
    };
    let entry = CardEntry {
        lock,
        ..CardEntry::free(action, CardLabel::Mode { mode, direction }).with_spend(spend)
    };
    // The automatic leave of the mode rides on its leave entry's right click, as on 5.0.14's one
    // Unburrow button: a second entry of the same name would do something else.
    let state = (direction == ModeDirection::Leave)
        .then(|| {
            mode_holders(model, facts, mode).find_map(|(_, command)| {
                let key = AutocastKey::LeaveMode {
                    mode: command.mode_index,
                };
                autocast_state(model, facts, key).map(|state| (key, state))
            })
        })
        .flatten();
    Some(match state {
        Some((key, state)) => entry.with_switch(key, state),
        None => entry,
    })
}

/// Why one contributor of a cast cannot cast now, ordered from the farthest from casting to the
/// nearest, so the entry of a group none of which can cast names its nearest member's reason.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum CastBlock {
    /// The ability still needs research.
    Research,
    /// The unit is a structure without power.
    Unpowered,
    /// The unit is still warping in.
    Arriving,
    /// The unit is switching a mode.
    Transforming,
    /// The ability is cooling down.
    Cooldown,
    /// The unit lacks the energy.
    Energy,
}

/// What keeps `fact` from casting `command` now, from the view, if anything.
fn cast_block(model: &HudModel, fact: &SelectedFact, command: CastCommand) -> Option<CastBlock> {
    let view = &model.view;
    let lock = sim_types::AbilityLockView {
        unit_type: fact.unit_type,
        ability_index: command.ability_index,
    };
    if view.ability_locks.binary_search(&lock).is_ok() {
        return Some(CastBlock::Research);
    }
    if model.is_unpowered(fact.id) {
        return Some(CastBlock::Unpowered);
    }
    if model.is_arriving(fact.id) {
        return Some(CastBlock::Arriving);
    }
    let channeling = view
        .mode_states
        .binary_search_by_key(&fact.id, |state| state.entity)
        .is_ok_and(|index| view.mode_states[index].channeling);
    if channeling {
        return Some(CastBlock::Transforming);
    }
    let state = view
        .cast_states
        .binary_search_by_key(&(fact.id, command.ability_index), |state| {
            (state.entity, state.ability_index)
        })
        .ok()
        .map(|index| view.cast_states[index]);
    match state {
        Some(state) if state.cooldown_ticks > 0 => Some(CastBlock::Cooldown),
        Some(state) if state.short_of_energy => Some(CastBlock::Energy),
        _ => None,
    }
}

/// The whole energy of the viewer's unit `id`, from the view; 0 for one it does not list.
fn energy_of(model: &HudModel, id: EntityId) -> u32 {
    let energies = &model.view.energies;
    energies
        .binary_search_by_key(&id, |energy| energy.entity)
        .map_or(0, |found| energies[found].energy)
}

/// Whether the view marks `fact`'s ability at `index` unavailable: its charges spent, or the
/// unit outside the ability's mode (plan `2026-12-02-creep` D-10).
fn cast_unavailable(model: &HudModel, fact: &SelectedFact, index: u8) -> bool {
    let states = &model.view.cast_states;
    states
        .binary_search_by_key(&(fact.id, index), |state| {
            (state.entity, state.ability_index)
        })
        .is_ok_and(|found| states[found].unavailable)
}

/// The entry of `cast`, if a selected unit holds it and may still use it.
///
/// Enabled when any holder could cast now; otherwise locked by the reason of the holder nearest
/// to casting ([`CastBlock`]). Shown, not hidden (D-8 of the mode plan), except that a holder
/// for which the ability is unavailable (a spent Creep Tumor analogue, plan `2026-12-02-creep`
/// D-10) holds no entry: its one charge never returns, so the entry could never be used.
fn cast_entry(model: &HudModel, facts: &[SelectedFact], cast: CastId) -> Option<CardEntry> {
    let labels = model.catalog.cast(cast)?;
    let contributors = || {
        facts
            .iter()
            .filter(|fact| !fact.foundation)
            .filter_map(move |fact| {
                let archetype = model.catalog.archetype(fact.unit_type)?;
                let command = archetype
                    .casts
                    .iter()
                    .find(|command| command.cast == cast)?;
                (!cast_unavailable(model, fact, command.ability_index)).then_some((fact, *command))
            })
    };
    let (first_fact, first) = contributors().next()?;
    let holder = first_fact.unit_type;
    // `None` as soon as one holder is free; otherwise the reason nearest to casting.
    let block = contributors().try_fold(CastBlock::Research, |nearest, (fact, command)| {
        cast_block(model, fact, command).map(|block| nearest.max(block))
    });
    // The energy of the holder short by the least, for the lock's two numbers.
    let shortest = contributors()
        .filter(|(fact, command)| cast_block(model, fact, *command) == Some(CastBlock::Energy))
        .map(|(fact, command)| (command.spend.energy, energy_of(model, fact.id)))
        .min_by_key(|(need, have)| need.saturating_sub(*have));
    let lock = block.map(|block| match block {
        CastBlock::Research => research_lock(model, first.unlock),
        CastBlock::Unpowered => CardLock::Unpowered,
        CastBlock::Arriving => CardLock::Arriving,
        CastBlock::Transforming => CardLock::Transforming,
        CastBlock::Cooldown => CardLock::Cooldown,
        CastBlock::Energy => {
            let (need, have) = shortest.unwrap_or((first.spend.energy, 0));
            CardLock::NeedsEnergy { need, have }
        }
    });
    let action = match labels.target {
        CastTarget::Point => CardAction::Mode(CommandMode::CastAtPoint(labels.key)),
        CastTarget::Unit => CardAction::Mode(CommandMode::CastOnUnit(labels.key)),
        CastTarget::Instant => CardAction::CastNow(labels.key),
    };
    let entry = CardEntry {
        lock,
        price: (first.minerals > 0 || first.gas > 0).then_some(CardPrice {
            minerals: first.minerals,
            gas: first.gas,
            supply: Supply::ZERO,
        }),
        ..CardEntry::free(action, CardLabel::Cast(cast)).with_spend(first.spend)
    };
    // A healer's autocast (Heal, Auto-Repair) rides on its cast entry's right click (plan
    // `2026-12-16-heal-and-repair` D-10, 5.0.14's `AutoCast` button).
    let key = AutocastKey::Ability {
        holder,
        index: first.ability_index,
    };
    Some(match autocast_state(model, facts, key) {
        Some(state) => entry.with_switch(key, state),
        None => entry,
    })
}

/// The entry of the autocast `key`, if it has no entry of its own and a selected unit declares
/// it (plan `2026-12-07-autocast-toggle` D-8): either click switches it, since the ability has
/// no manual use (F-5); locked by research while every declaring unit lacks it. A toggle
/// (Amendment 1, D-A7) is switched by its left click alone, which names the action: no right
/// click and no "(auto)" look, since 5.0.14 shows it as two command buttons, not an `AutoCast`
/// button.
fn autocast_entry(model: &HudModel, facts: &[SelectedFact], key: AutocastKey) -> Option<CardEntry> {
    // A morph's, a healer's and a mode's switch ride on their own entries' right click.
    if matches!(
        key,
        AutocastKey::Morph { .. } | AutocastKey::Ability { .. } | AutocastKey::LeaveMode { .. }
    ) {
        return None;
    }
    let state = autocast_state(model, facts, key)?;
    let action = state.action(key);
    let lock = state.locked.then(|| research_lock(model, state.unlock));
    if model.catalog.autocast_toggle(key).is_some() {
        let label = CardLabel::Toggle { key, on: state.on };
        return Some(CardEntry {
            lock,
            ..CardEntry::free(action, label)
        });
    }
    Some(CardEntry {
        lock,
        ..CardEntry::free(action, CardLabel::Autocast(key)).with_switch(key, state)
    })
}

/// Whether an Attack order would stand: every selected unit with an A command is a structure
/// without power, whose weapon the simulation does not step.
fn weapons_stand(model: &HudModel, facts: &[SelectedFact]) -> bool {
    facts
        .iter()
        .filter(|fact| !fact.foundation && settled_attack(model, fact) != AttackCommand::None)
        .all(|fact| model.is_unpowered(fact.id))
}

/// The A slot's place: its entry, an empty place while no unit has the A command its type can
/// have, and nothing at all for a selection of types without one.
fn a_place(model: &HudModel, facts: &[SelectedFact]) -> Option<Place> {
    // The A slot is shown when a member's settled stance has an A command (plan
    // `2026-11-24-attack-orders` D-4, B-174, B-186): Attack when one has `attack` (5.0.14's armed
    // units and stances, and the unburrowed Lurker), otherwise Scan Move, the face 5.0.14 puts
    // in every unarmed mobile unit's Attack slot (`liberty` UnitData:5485-5486). Both arm the
    // same mode on the same key.
    // A unit rule M anchors (plan `2026-12-08-zerg-burrow` D-5) takes no Scan Move, which walks:
    // its Scan Move does not count, its Attack on a unit does.
    let mut a_command = AttackCommand::None;
    for fact in facts.iter().filter(|fact| !fact.foundation) {
        match settled_attack(model, fact) {
            AttackCommand::Attack => {
                a_command = AttackCommand::Attack;
                break;
            }
            AttackCommand::ScanMove if !fact.stance_cannot_move => {
                a_command = AttackCommand::ScanMove;
            }
            AttackCommand::ScanMove | AttackCommand::None => {}
        }
    }
    // While no member has it now, but one of its type can, its place stays empty.
    let a_label = match a_command {
        AttackCommand::Attack => Some(CardLabel::Attack),
        AttackCommand::ScanMove => Some(CardLabel::ScanMove),
        AttackCommand::None => None,
    };
    if let Some(label) = a_label {
        return Some(PlaceId::Attack.with(CardEntry {
            lock: weapons_stand(model, facts).then_some(CardLock::Unpowered),
            ..CardEntry::free(CardAction::Mode(CommandMode::AttackMove), label)
        }));
    }
    kinds(model, facts)
        .any(has_a_command)
        .then_some(PlaceId::Attack.empty())
}

/// Calls `emit` with each root entry, in the order of the card's table.
fn root_entries(model: &HudModel, facts: &[SelectedFact], mut emit: impl FnMut(Place)) {
    let view = &model.view;
    // What a selection of structures alone makes leads its card, so a unit keeps its key
    // whatever its structure gains or loses by a morph (an attack, an ability, a morph back).
    // With a mobile unit selected, that unit's commands keep the first keys instead.
    let structures_alone = facts.iter().all(|fact| {
        let archetype = model.catalog.archetype(fact.unit_type);
        archetype.is_some_and(|archetype| archetype.structure)
    });
    if structures_alone {
        made_entries(model, facts, &mut emit);
    }
    if let Some(place) = a_place(model, facts) {
        emit(place);
    }
    // Mode entries follow Attack, by mode, the enter entry of a mode before its leave entry. Each
    // mode has both places whichever way its units stand, so a switch moves no key.
    if kinds(model, facts).any(|archetype| !archetype.modes.is_empty()) {
        for mode in model.catalog.mode_ids() {
            if !kinds(model, facts).any(|a| a.modes.iter().any(|command| command.mode == mode)) {
                continue;
            }
            for direction in [ModeDirection::Enter, ModeDirection::Leave] {
                emit(Place {
                    entry: mode_entry(model, facts, mode, direction),
                    ..PlaceId::Mode(mode, direction).empty()
                });
            }
        }
    }
    // Cast entries follow the mode entries, by cast, each with a place while a type has the cast.
    if kinds(model, facts).any(|archetype| !archetype.casts.is_empty()) {
        for cast in model.catalog.cast_ids() {
            if kinds(model, facts).any(|a| a.casts.iter().any(|command| command.cast == cast)) {
                emit(Place {
                    entry: cast_entry(model, facts, cast),
                    ..PlaceId::Cast(cast).empty()
                });
            }
        }
    }
    // Autocast entries follow the cast entries, by key: each autocast whose ability has no
    // entry of its own (a morph's switch rides on the morph's entry).
    if completed(model, facts).any(|archetype| !archetype.autocasts.is_empty()) {
        for key in model.catalog.autocast_keys() {
            if let Some(entry) = autocast_entry(model, facts, key) {
                emit(PlaceId::Autocast(key).with(entry));
            }
        }
    }
    if let Some(entry) = merge_entry(model, facts) {
        emit(PlaceId::Merge.with(entry));
    }
    if facts
        .iter()
        .any(|fact| sorted_contains(&view.laden, fact.id))
    {
        emit(PlaceId::ReturnCargo.with(CardEntry::free(
            CardAction::Order(UnitOrder::ReturnCargo),
            CardLabel::ReturnCargo,
        )));
    } else if kinds(model, facts).any(|archetype| archetype.harvester) {
        emit(PlaceId::ReturnCargo.empty());
    }
    if let Some(entry) = overclock_entry(model, facts) {
        emit(PlaceId::Overclock.with(entry));
    }
    if facts
        .iter()
        .any(|fact| carries_passengers(view, fact.id) && unloads_targeted(model, fact, true))
    {
        // 5.0.14's unit carriers have one unload button, the targeted Unload All At (plan
        // `2026-12-07-transport-unload-cadence` D-8).
        emit(PlaceId::UnloadAt.with(CardEntry::free(
            CardAction::Mode(CommandMode::UnloadAt),
            CardLabel::Unload,
        )));
    } else if facts.iter().any(|fact| unloads_targeted(model, fact, true)) {
        emit(PlaceId::UnloadAt.empty());
    }
    hangar_entries(model, facts, &mut emit);
    if let Some(entry) = creep_generation_entry(model, facts) {
        emit(PlaceId::CreepGeneration.with(entry));
    }
    if !structures_alone {
        made_entries(model, facts, &mut emit);
    }
    research_and_morph_entries(model, facts, &mut emit);
    rally_entries(model, facts, &mut emit);
    carrier_entries(model, facts, emit);
}

/// The selection's Merge entry (plan `2026-12-15-hellbat-archon-battlecruiser` D-5, §10), after
/// the cast and autocast entries: with two or more selected units whose archetype merges, the
/// instant merge of the selection, which the simulation pairs by least distance (U-65; 5.0.14
/// `SelectedUnits`); with one, the targeted merge, whose click names its partner (`WithTarget`).
/// `None` when no selected unit merges. Which pairs may merge is the simulation's typed answer.
fn merge_entry(model: &HudModel, facts: &[SelectedFact]) -> Option<CardEntry> {
    let mergers = completed(model, facts)
        .filter(|archetype| archetype.merges)
        .take(2)
        .count();
    let action = match mergers {
        0 => return None,
        1 => CardAction::Mode(CommandMode::MergeWith),
        _ => CardAction::Order(UnitOrder::Merge { partner: None }),
    };
    Some(CardEntry::free(action, CardLabel::Merge))
}

/// Which Cancel entries the selection has: a foundation's, a morph's, and a cancelable channel's.
fn cancels(model: &HudModel, facts: &[SelectedFact]) -> [bool; 3] {
    let view = &model.view;
    // A foundation its row makes uncancelable (plan `2026-12-09-nydus-network` D-8, 5.0.14
    // `Cancelable 0`) offers no Cancel, as the simulation refuses it (`NotCancelable`).
    let foundation = facts.iter().any(|fact| {
        fact.foundation
            && model
                .catalog
                .archetype(fact.unit_type)
                .is_some_and(|archetype| archetype.cancelable)
    });
    let morph = facts.iter().any(|fact| morphing(view, fact.id));
    // Plan `2026-12-08-control-spells` D-10: Cancel while a selected unit channels a cancelable
    // ability, read from the view the simulation admits by (`ChannelStateView::cancelable`).
    let channel = facts.iter().any(|fact| {
        view.channel_state(fact.id)
            .is_some_and(|channel| channel.cancelable)
    });
    [foundation, morph, channel]
}

/// Whether the selected `fact`'s card unload is the targeted Unload All At (`targeted`) or the
/// untargeted Unload All (`!targeted`), by its archetype's transport.
fn unloads_targeted(model: &HudModel, fact: &SelectedFact, targeted: bool) -> bool {
    model
        .catalog
        .archetype(fact.unit_type)
        .is_some_and(|archetype| archetype.carrier && archetype.targeted_unload == targeted)
}

/// Calls `emit` with the entries of a carrier whose card shows Load All and an untargeted
/// Unload All (5.0.14's `CommandCenterTransport`, `LoadAll` and `UnloadAll` with `ToSelection`;
/// plan `2026-12-07-transport-unload-cadence` Amendment 1, D-A11): Load All for every selection
/// holding such a carrier, a garrison's own entries, Load for every smart-loading carrier, a unit too
/// ([`smart_loads`]), and Unload All, a direct order, while one holds
/// passengers. They come
/// last, after the places of the rally entries, so the train and morph entries keep their positions
/// (stop rule S-A8); 5.0.14's row 2 has no counterpart in a card filled in order.
fn carrier_entries(model: &HudModel, facts: &[SelectedFact], mut emit: impl FnMut(Place)) {
    if producing(model, facts).any(|archetype| archetype.load_all) {
        emit(PlaceId::LoadAll.with(CardEntry::free(
            CardAction::Order(UnitOrder::LoadAll),
            CardLabel::LoadAll,
        )));
    } else if kinds(model, facts).any(|archetype| archetype.load_all) {
        emit(PlaceId::LoadAll.empty());
    }
    garrison_entries(model, facts, &mut emit);
    if smart_loads(model, facts) {
        emit(PlaceId::LoadUnit.with(CardEntry::free(
            CardAction::Mode(CommandMode::LoadUnit),
            CardLabel::LoadUnit,
        )));
    }
    if facts.iter().any(|fact| {
        !fact.foundation
            && carries_passengers(&model.view, fact.id)
            && unloads_targeted(model, fact, false)
    }) {
        emit(PlaceId::UnloadAll.with(CardEntry::free(
            CardAction::Order(UnitOrder::UnloadAll),
            CardLabel::Unload,
        )));
    }
}

/// Calls `emit` with a garrison carrier's own entries, before its Unload All (5.0.14's Bunker
/// card: Attack, Stop, Stim, Load, Unload All; plan `2026-12-09-bunker-garrison` D-12): Attack
/// (the A mode, whose click on a unit the carrier passes to its passengers), Stop, Stim while a
/// passenger has an unlocked overclock ([`sim_types::CarrierView::cargo_stim`]); its Load (the
/// targeted [`CommandMode::LoadUnit`]) follows, as every smart-loading carrier's
/// ([`smart_loads`]). Each comes from a completed selected garrison carrier
/// with the matching redirect, and is left out when another selected unit
/// already shows that command (the A slot, the fixed Stop, the overclock entry), so no command
/// appears twice.
fn garrison_entries(model: &HudModel, facts: &[SelectedFact], emit: &mut impl FnMut(Place)) {
    let garrisons = || {
        facts
            .iter()
            .filter(|fact| !fact.foundation)
            .filter_map(|fact| {
                let archetype = model.catalog.archetype(fact.unit_type)?;
                archetype
                    .garrison
                    .map(|garrison| (fact, archetype, garrison))
            })
    };
    if garrisons().next().is_none() {
        return;
    }
    let completed_facts = || facts.iter().filter(|fact| !fact.foundation);
    let a_slot = completed_facts().any(|fact| settled_attack(model, fact) != AttackCommand::None);
    if !a_slot && garrisons().any(|(_, _, garrison)| garrison.redirect_attack) {
        emit(PlaceId::Attack.with(CardEntry::free(
            CardAction::Mode(CommandMode::AttackMove),
            CardLabel::Attack,
        )));
    }
    let fixed_stop = completed_facts().any(|fact| {
        model
            .catalog
            .archetype(fact.unit_type)
            .is_some_and(|archetype| settled_orders(model, fact, archetype).stop)
    });
    if !fixed_stop && garrisons().any(|(_, _, garrison)| garrison.redirect_stop) {
        emit(PlaceId::Stop.with(CardEntry::free(
            CardAction::Order(UnitOrder::Stop),
            CardLabel::Stop,
        )));
    }
    let stims = garrisons()
        .any(|(fact, _, garrison)| garrison.redirect_stim && cargo_stims(&model.view, fact.id));
    if stims && overclock_entry(model, facts).is_none() {
        emit(PlaceId::Overclock.with(CardEntry::free(
            CardAction::Order(UnitOrder::UseStim),
            CardLabel::Overclock,
        )));
    }
}

/// Whether a completed selected carrier picks a chosen unit up by a targeted Load
/// (`TransportSpec::smart_load`), in the air or on the ground: a garrison (plan
/// `2026-12-09-bunker-garrison` D-12), a shared hold's exit (plan `2026-12-09-nydus-network` C-1)
/// and a unit that carries others.
fn smart_loads(model: &HudModel, facts: &[SelectedFact]) -> bool {
    facts
        .iter()
        .filter(|fact| !fact.foundation)
        .filter_map(|fact| model.catalog.archetype(fact.unit_type))
        .any(|archetype| archetype.carrier && archetype.smart_load)
}

/// Whether the viewer's carrier `id` passes a Stim to a passenger that can take it.
fn cargo_stims(view: &PlayerView, id: EntityId) -> bool {
    view.carriers
        .binary_search_by_key(&id, |carrier| carrier.entity)
        .is_ok_and(|index| view.carriers[index].cargo_stim)
}

/// What the selection has of an entry: who could make it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Offer {
    /// A producing unit with power offers it.
    Producing,
    /// Only units without power do; the simulation refuses them.
    Unpowered,
    /// Only structures changing form do. They keep their entries, locked, so that no other
    /// entry takes their keys.
    Changing,
}

impl Offer {
    /// The lock this puts on an entry that has no other.
    fn lock(self) -> Option<CardLock> {
        match self {
            Self::Producing => None,
            Self::Unpowered => Some(CardLock::Unpowered),
            Self::Changing => Some(CardLock::Transforming),
        }
    }
}

/// Who in the selection offers an entry `makes` accepts, if anyone does.
fn offer(
    model: &HudModel,
    facts: &[SelectedFact],
    makes: impl Fn(&ArchetypeCommands) -> bool,
) -> Option<Offer> {
    let (mut unpowered, mut changing) = (false, false);
    for fact in facts.iter().filter(|fact| !fact.foundation) {
        let Some(archetype) = model.catalog.archetype(fact.unit_type) else {
            continue;
        };
        if !makes(archetype) {
            continue;
        }
        if morphing(&model.view, fact.id) {
            changing |= archetype.structure;
        } else if model.is_unpowered(fact.id) {
            unpowered = true;
        } else {
            return Some(Offer::Producing);
        }
    }
    if unpowered {
        Some(Offer::Unpowered)
    } else {
        changing.then_some(Offer::Changing)
    }
}

/// What the modes of the selection's units put on a morph into `target`: the simulation morphs a
/// unit only in its default stance, so none while one source stands in it, else the mode to leave,
/// else the switch under way.
fn mode_lock(model: &HudModel, facts: &[SelectedFact], target: UnitTypeId) -> Option<CardLock> {
    let mut lock = None;
    for fact in facts.iter().filter(|fact| !fact.foundation) {
        let Some(archetype) = model.catalog.archetype(fact.unit_type) else {
            continue;
        };
        if !archetype.morphs.contains(&target)
            || morphing(&model.view, fact.id)
            || model.is_unpowered(fact.id)
        {
            continue;
        }
        let states = &model.view.mode_states;
        let state = states
            .binary_search_by_key(&fact.id, |state| state.entity)
            .ok()
            .map(|index| states[index])
            .filter(|state| state.channeling || state.settled_mode.is_some())?;
        let left = (!state.channeling)
            .then_some(state.settled_mode)
            .flatten()
            .and_then(|index| archetype.modes.iter().find(|m| m.mode_index == index));
        lock = match (lock, left) {
            (Some(CardLock::InMode(_)), _) => lock,
            (_, Some(command)) => Some(CardLock::InMode(command.mode)),
            (_, None) => Some(CardLock::Transforming),
        };
    }
    lock
}

/// Whether a selected foundation will offer an entry `makes` accepts, so the entry has its place
/// before the structure is finished.
fn promised(
    model: &HudModel,
    facts: &[SelectedFact],
    makes: impl Fn(&ArchetypeCommands) -> bool,
) -> bool {
    facts
        .iter()
        .filter(|fact| fact.foundation)
        .filter_map(|fact| model.catalog.archetype(fact.unit_type))
        .any(makes)
}

/// What a structure of `archetype` trains, researches, morphs into, hatches and warps in.
fn subjects(archetype: &ArchetypeCommands) -> impl Iterator<Item = CommandSubject> + '_ {
    let trains = archetype.trains.iter().copied().map(CommandSubject::Train);
    let researches = archetype.researches.iter().copied();
    let morphs = archetype.morphs.iter().chain(&archetype.larva_products);
    let warps = archetype.warps.iter().copied().map(CommandSubject::Warp);
    trains
        .chain(researches.map(CommandSubject::Research))
        .chain(morphs.copied().map(CommandSubject::Morph))
        .chain(warps)
}

/// Calls `emit` with an empty place for each `wanted` subject strictly between `after` and
/// `before` that a selected foundation will offer. The view's options lack the subjects of a type
/// the viewer has not finished yet, so these are read from the catalog, in the options' order.
fn promised_places(
    model: &HudModel,
    facts: &[SelectedFact],
    wanted: fn(CommandSubject) -> bool,
    (mut after, before): (Option<CommandSubject>, Option<CommandSubject>),
    emit: &mut impl FnMut(Place),
) {
    let next = |after: Option<CommandSubject>| {
        facts
            .iter()
            .filter(|fact| fact.foundation)
            .filter_map(|fact| model.catalog.archetype(fact.unit_type))
            .flat_map(subjects)
            .filter(|subject| {
                wanted(*subject)
                    && after.is_none_or(|after| *subject > after)
                    && before.is_none_or(|before| *subject < before)
            })
            .min()
    };
    while let Some(subject) = next(after) {
        emit(PlaceId::of_subject(subject).empty());
        after = Some(subject);
    }
}

/// Calls `emit` with the units the selection's producing structures make, by training or by
/// warp-in, from the view's priced and locked options. A structure that warps in what it trained
/// before a morph lists the same units in the same order, so each keeps its position.
fn made_entries(model: &HudModel, facts: &[SelectedFact], mut emit: impl FnMut(Place)) {
    // `options` sorts every train before every warp-in, and each list by catalog identity.
    let wanted: fn(CommandSubject) -> bool =
        |subject| matches!(subject, CommandSubject::Train(_) | CommandSubject::Warp(_));
    let mut last = None;
    for option in model.view.options.iter().filter(|o| wanted(o.subject)) {
        promised_places(
            model,
            facts,
            wanted,
            (last, Some(option.subject)),
            &mut emit,
        );
        last = Some(option.subject);
        match option.subject {
            CommandSubject::Train(unit_type) => {
                let Some(from) = offer(model, facts, |a| a.trains.contains(&unit_type)) else {
                    if promised(model, facts, |a| a.trains.contains(&unit_type)) {
                        emit(PlaceId::of_subject(option.subject).empty());
                    }
                    continue;
                };
                let warped = offer(model, facts, |a| a.warps.contains(&unit_type));
                // A finished structure's warp-in of the unit stands for the locked train.
                if from == Offer::Changing
                    && producing(model, facts).any(|a| a.warps.contains(&unit_type))
                {
                    continue;
                }
                let mut entry = option_entry(
                    model,
                    option,
                    CardAction::Train(unit_type),
                    CardLabel::Unit(unit_type),
                );
                entry.lock = entry.lock.or(from.lock());
                // A gate that is a trainer again trains on the keys of its warp-ins.
                let alone = warped.is_none_or(|warped| warped == Offer::Changing);
                emit(Place {
                    stand_in: alone.then_some(PlaceId::WarpIn(unit_type)),
                    ..PlaceId::Train(unit_type).with(entry)
                });
            }
            // A warp-in arms its targeting mode; the gate is chosen by the simulation (plan
            // D-13). Locked while no selected gate is free.
            CommandSubject::Warp(product) => {
                let Some(from) = offer(model, facts, |a| a.warps.contains(&product)) else {
                    if promised(model, facts, |a| a.warps.contains(&product)) {
                        emit(PlaceId::of_subject(option.subject).empty());
                    }
                    continue;
                };
                // A locked warp-in never doubles the train entry of the same unit.
                let trained = offer(model, facts, |a| a.trains.contains(&product));
                if from == Offer::Changing && trained.is_some() {
                    continue;
                }
                let mut entry = option_entry(
                    model,
                    option,
                    CardAction::Mode(CommandMode::WarpIn(product)),
                    CardLabel::WarpIn(product),
                );
                entry.lock = entry
                    .lock
                    .or(from.lock())
                    .or_else(|| warp_lock(model, facts, product));
                // While no train entry of the unit is shown, the warp-in keeps its key.
                let alone = trained.is_none_or(|trained| {
                    trained == Offer::Changing
                        && producing(model, facts).any(|a| a.warps.contains(&product))
                });
                emit(Place {
                    stand_in: alone.then_some(PlaceId::Train(product)),
                    ..PlaceId::WarpIn(product).with(entry)
                });
            }
            _ => {}
        }
    }
    promised_places(model, facts, wanted, (last, None), &mut emit);
}

/// Calls `emit` with the research and morph entries of the selection, from the view's priced and
/// locked options.
fn research_and_morph_entries(
    model: &HudModel,
    facts: &[SelectedFact],
    mut emit: impl FnMut(Place),
) {
    // `options` sorts every research before every morph, and each list by catalog identity.
    let wanted: fn(CommandSubject) -> bool = |subject| {
        matches!(
            subject,
            CommandSubject::Research(_) | CommandSubject::Morph(_)
        )
    };
    let mut last = None;
    for option in model.view.options.iter().filter(|o| wanted(o.subject)) {
        promised_places(
            model,
            facts,
            wanted,
            (last, Some(option.subject)),
            &mut emit,
        );
        last = Some(option.subject);
        match option.subject {
            CommandSubject::Research(upgrade) => {
                if let Some(from) = offer(model, facts, |a| a.researches.contains(&upgrade)) {
                    let mut entry = option_entry(
                        model,
                        option,
                        CardAction::Research(upgrade),
                        CardLabel::Upgrade(upgrade),
                    );
                    entry.lock = entry.lock.or(from.lock());
                    emit(PlaceId::Research(upgrade).with(entry));
                } else if promised(model, facts, |a| a.researches.contains(&upgrade)) {
                    emit(PlaceId::of_subject(option.subject).empty());
                }
            }
            CommandSubject::Morph(target) => morph_entry(model, facts, option, target, &mut emit),
            _ => {}
        }
    }
    promised_places(model, facts, wanted, (last, None), &mut emit);
}

/// Calls `emit` with the entry of the morph option `option` into `target`, if the selection can
/// make it, locked if only structures changing form could ([`offer`]): a larva product through a selected spawner (which keeps making them while it morphs
/// itself, V6) or through the living spawner of a selected larva (plan
/// `2026-12-15-swarm-playable` D-10), otherwise a selected source's own morph (a larva whose
/// spawner died morphs itself). One command per press: the simulation
/// morphs one selected source (Q0176's default (a)); the option's price is the morph's increment,
/// for a larva product the egg's, and `count` the units it hatches.
fn morph_entry(
    model: &HudModel,
    facts: &[SelectedFact],
    option: &CommandOptionView,
    target: UnitTypeId,
    emit: &mut impl FnMut(Place),
) {
    let hatch = CardLabel::Hatch {
        product: target,
        count: option.count,
    };
    if larva_sources(model, facts, target).next().is_some() {
        let mut entry = option_entry(model, option, CardAction::Hatch(target), hatch);
        if entry.lock.is_none() {
            entry.lock = larva_lock(model, facts, target);
        }
        emit(PlaceId::Morph(target).with(entry));
    } else if let Some(from) = offer(model, facts, |a| a.morphs.contains(&target)) {
        let label = if offer(model, facts, |a| a.hatching.contains(&target)).is_some() {
            hatch
        } else {
            CardLabel::Morph(target)
        };
        let mut entry = option_entry(
            model,
            option,
            CardAction::Order(UnitOrder::Morph { into: target }),
            label,
        );
        entry.lock = entry
            .lock
            .or(from.lock())
            .or_else(|| mode_lock(model, facts, target));
        // An automatic morph's switch rides on its entry's right click (plan
        // `2026-12-07-autocast-toggle` D-8).
        let key = AutocastKey::Morph { into: target };
        emit(
            PlaceId::Morph(target).with(match autocast_state(model, facts, key) {
                Some(state) => entry.with_switch(key, state),
                None => entry,
            }),
        );
    } else if promised(model, facts, |a| {
        a.morphs.contains(&target) || a.larva_products.contains(&target)
    }) {
        emit(PlaceId::Morph(target).empty());
    }
}

/// How many rally slots the selected structures have, foundations among them (5.0.14 rallies a
/// building under construction).
fn rally_slots(model: &HudModel, facts: &[SelectedFact]) -> usize {
    facts
        .iter()
        .filter_map(|fact| model.catalog.archetype(fact.unit_type))
        .map(|archetype| archetype.rally_labels.len())
        .max()
        .unwrap_or(0)
}

/// The entry of rally slot `slot`, if a selected structure has it: named by the first that does,
/// and arming [`CommandMode::Rally`] (plan `2026-11-25-rallies` D-8).
fn rally_entry(model: &HudModel, facts: &[SelectedFact], slot: u8) -> Option<CardEntry> {
    let named = facts.iter().find(|fact| {
        model
            .catalog
            .archetype(fact.unit_type)
            .is_some_and(|archetype| archetype.rally_labels.len() > usize::from(slot))
    })?;
    Some(CardEntry::free(
        CardAction::Mode(CommandMode::Rally { slot }),
        CardLabel::Rally {
            structure: named.unit_type,
            slot,
        },
    ))
}

/// Calls `emit` with a place per rally slot of the selected structures, after every other root
/// entry but a carrier's. The slots with a key of their own ([`RALLY_KEYS`]) are fixed entries and
/// leave these places empty: the entries behind them, and a hall's second page, keep the keys they
/// had when the rally stood in the list.
fn rally_entries(model: &HudModel, facts: &[SelectedFact], mut emit: impl FnMut(Place)) {
    for index in 0..rally_slots(model, facts) {
        let Ok(slot) = u8::try_from(index) else {
            return;
        };
        emit(Place {
            entry: rally_entry(model, facts, slot).filter(|_| index >= RALLY_KEYS.len()),
            ..PlaceId::Rally(slot).empty()
        });
    }
}

/// Calls `emit` with each structure the selected builders can raise, in catalog order.
fn build_entries(model: &HudModel, facts: &[SelectedFact], mut emit: impl FnMut(Place)) {
    for option in &model.view.options {
        if let CommandSubject::Raise(unit_type) = option.subject {
            if completed(model, facts).any(|a| a.raises.contains(&unit_type)) {
                emit(PlaceId::Raise(unit_type).with(option_entry(
                    model,
                    option,
                    CardAction::Mode(CommandMode::Place(unit_type)),
                    CardLabel::Unit(unit_type),
                )));
            }
        }
    }
}

pub(super) fn key_caption(key: KeyCode) -> &'static str {
    match key {
        STOP_KEY => STOP_KEY_LABEL,
        BUILD_KEY => BUILD_KEY_LABEL,
        HOLD_POSITION_KEY => HOLD_POSITION_KEY_LABEL,
        CANCEL_BUILD_KEY => CANCEL_BUILD_KEY_LABEL,
        CANCEL_MORPH_KEY => CANCEL_MORPH_KEY_LABEL,
        CANCEL_CHANNEL_KEY => CANCEL_CHANNEL_KEY_LABEL,
        _ => COMMAND_CARD_KEYS
            .iter()
            .zip(COMMAND_CARD_KEY_LABELS)
            .chain(RALLY_KEYS.iter().zip(RALLY_KEY_LABELS))
            .find(|(candidate, _)| **candidate == key)
            .map_or("", |(_, label)| label),
    }
}

/// What the button `label` is called.
pub(super) fn label_text(label: CardLabel, model: &HudModel) -> &str {
    match label {
        CardLabel::Attack => "Attack",
        CardLabel::ScanMove => "Scan Move",
        CardLabel::Build => "Build",
        CardLabel::ReturnCargo => "Return cargo",
        CardLabel::Overclock => "Overclock",
        CardLabel::Unload => "Unload",
        CardLabel::LoadAll | CardLabel::LoadUnit => "Load",
        CardLabel::CancelBuild => "Cancel build",
        CardLabel::CancelMorph => "Cancel morph",
        CardLabel::CancelChannel => "Cancel",
        CardLabel::Merge => "Merge",
        CardLabel::Mode { mode, direction } => {
            model
                .catalog
                .mode(mode)
                .map_or("", |labels| match direction {
                    ModeDirection::Enter => labels.enter.as_str(),
                    ModeDirection::Leave => labels.leave.as_str(),
                })
        }
        CardLabel::Cast(cast) => model
            .catalog
            .cast(cast)
            .map_or("", |labels| labels.name.as_str()),
        CardLabel::Stop => "Stop",
        CardLabel::Hold => "Hold",
        CardLabel::Unit(unit_type)
        | CardLabel::Morph(unit_type)
        | CardLabel::WarpIn(unit_type)
        | CardLabel::Hatch {
            product: unit_type, ..
        } => model.catalog.label(unit_type),
        CardLabel::Upgrade(upgrade) => model
            .catalog
            .upgrade(upgrade)
            .map_or("", |upgrade| upgrade.label.as_str()),
        CardLabel::Rally { structure, slot } => model
            .catalog
            .archetype(structure)
            .and_then(|archetype| archetype.rally_labels.get(usize::from(slot)))
            .map_or("", String::as_str),
        CardLabel::HangarBuild(member) => model.catalog.label(member),
        CardLabel::Autocast(key) => model.catalog.autocast_name(key),
        CardLabel::Toggle { key, on } => model.catalog.autocast_toggle(key).map_or("", |toggle| {
            if on {
                toggle.disable.as_str()
            } else {
                toggle.enable.as_str()
            }
        }),
        CardLabel::HangarCancel { .. } => "Cancel last build",
        CardLabel::HangarAutoBuild { on: true } => "Auto-build: On",
        CardLabel::HangarAutoBuild { on: false } => "Auto-build: Off",
        CardLabel::CreepGeneration { on: false } => "Generate Creep",
        CardLabel::CreepGeneration { on: true } => "Stop Creep",
        CardLabel::More => "More",
        CardLabel::Back => "Back",
    }
}

/// What the button `label` does, in one sentence of `card_words.ron`. Empty for a plain order and
/// for a product, which the product's own summary explains.
pub(super) fn sentence(label: CardLabel, model: &HudModel) -> &str {
    let catalog = &model.catalog;
    let words = catalog.command_words();
    match label {
        CardLabel::Cast(cast) => catalog.cast(cast).map_or("", |cast| cast.says.as_str()),
        CardLabel::Mode { mode, direction } => {
            catalog.mode(mode).map_or("", |labels| match direction {
                ModeDirection::Enter => labels.enter_says.as_str(),
                ModeDirection::Leave => labels.leave_says.as_str(),
            })
        }
        CardLabel::Upgrade(upgrade) => catalog
            .upgrade(upgrade)
            .map_or("", |upgrade| upgrade.says.as_str()),
        CardLabel::Autocast(key) | CardLabel::Toggle { key, .. } => catalog.autocast_says(key),
        CardLabel::ScanMove => &words.scan_move,
        CardLabel::Overclock => &words.overclock,
        CardLabel::Merge => &words.merge,
        CardLabel::LoadAll | CardLabel::LoadUnit => &words.load,
        CardLabel::Unload => &words.unload,
        CardLabel::HangarAutoBuild { .. } => &words.auto_build,
        CardLabel::CreepGeneration { on: false } => &words.start_creep,
        CardLabel::CreepGeneration { on: true } => &words.stop_creep,
        CardLabel::Attack
        | CardLabel::Build
        | CardLabel::ReturnCargo
        | CardLabel::CancelBuild
        | CardLabel::CancelMorph
        | CardLabel::CancelChannel
        | CardLabel::Stop
        | CardLabel::Hold
        | CardLabel::Unit(_)
        | CardLabel::Morph(_)
        | CardLabel::WarpIn(_)
        | CardLabel::Hatch { .. }
        | CardLabel::Rally { .. }
        | CardLabel::HangarBuild(_)
        | CardLabel::HangarCancel { .. }
        | CardLabel::More
        | CardLabel::Back => "",
    }
}

/// The authored short name of what `label` makes or researches, if it has one.
fn short_label(label: CardLabel, model: &HudModel) -> &str {
    if let CardLabel::Upgrade(upgrade) = label {
        return model
            .catalog
            .upgrade(upgrade)
            .map_or("", |upgrade| upgrade.short.as_str());
    }
    product_of(label)
        .and_then(|unit_type| model.catalog.archetype(unit_type))
        .map_or("", |archetype| archetype.short.as_str())
}

/// Appends why the entry `label` is locked by `lock`: a short first line, then what helps, if a
/// player may not know it.
fn write_lock(tooltip: &mut String, lock: CardLock, label: CardLabel, model: &HudModel) {
    let _ = match lock {
        CardLock::NoMedia => tooltip.write_str(NO_MEDIA_TEXT),
        CardLock::Transforming => tooltip.write_str(TRANSFORMING_TEXT),
        CardLock::Cooldown => tooltip.write_str(COOLDOWN_TEXT),
        CardLock::NeedsEnergy { need, have } => {
            write!(tooltip, "{NEEDS_ENERGY_TEXT} (need {need}, have {have})")
        }
        CardLock::HangarFull => tooltip.write_str(HANGAR_FULL_TEXT),
        CardLock::NothingQueued => tooltip.write_str(NOTHING_QUEUED_TEXT),
        CardLock::NoLarva => {
            let words = product_of(label).and_then(|unit| model.catalog.larva_words(unit));
            match words {
                Some(words) => write!(tooltip, "{NO_LARVA_TEXT}\n{}", words.help),
                None => tooltip.write_str(NO_LARVA_TEXT),
            }
        }
        CardLock::InMode(mode) => match model.catalog.mode(mode) {
            Some(labels) if !labels.leave.is_empty() => write!(tooltip, "{} first", labels.leave),
            Some(labels) => write!(tooltip, "{} must end first", labels.enter),
            None => tooltip.write_str(TRANSFORMING_TEXT),
        },
        CardLock::Recharging => tooltip.write_str(RECHARGING_TEXT),
        CardLock::Unpowered => tooltip.write_str(UNPOWERED_TEXT),
        CardLock::Arriving => tooltip.write_str(ARRIVING_TEXT),
        CardLock::Option(OptionLock::MissingStructure(unit_type)) => {
            write!(tooltip, "Requires {}", model.catalog.label(unit_type))
        }
        CardLock::Option(OptionLock::TierLocked) => {
            tooltip.write_str("Requires the previous level")
        }
        CardLock::Option(OptionLock::Researched) => tooltip.write_str("Researched"),
        CardLock::Option(OptionLock::Researching) => tooltip.write_str("In progress"),
        CardLock::NeedsResearch(upgrade) => {
            let name = upgrade.and_then(|upgrade| model.catalog.upgrade(upgrade));
            match name {
                Some(upgrade) => write!(
                    tooltip,
                    "Needs the research {} (at the {})",
                    upgrade.label, upgrade.researched_at
                ),
                None => tooltip.write_str("Needs a research"),
            }
        }
        CardLock::ResearchUnderWay(upgrade) => {
            let name = model.catalog.upgrade(upgrade);
            let label = name.map_or("", |upgrade| upgrade.label.as_str());
            write!(tooltip, "The research {label} is under way")
        }
    };
}

fn write_price(tooltip: &mut String, price: CardPrice) {
    let _ = write!(tooltip, "{} minerals", price.minerals);
    if price.gas > 0 {
        let _ = write!(tooltip, ", {} gas", price.gas);
    }
    if !price.supply.is_zero() {
        let _ = write!(tooltip, ", {} supply", price.supply);
    }
}

/// Appends "75 energy, 1 s cooldown", each part only where the ability has it and the energy
/// only while the lock does not say it already, on a line of its own.
fn write_spend(tooltip: &mut String, spend: AbilitySpend, lock: Option<CardLock>) {
    let energy = match lock {
        Some(CardLock::NeedsEnergy { .. }) => 0,
        _ => spend.energy,
    };
    // To the nearest whole second, as `StarCraft` II words a cooldown, and never none.
    let seconds = match spend.cooldown_ticks {
        0 => 0,
        ticks => ((u32::from(ticks) * SIM_TICK_PERIOD.subsec_millis() + 500) / 1_000).max(1),
    };
    if energy == 0 && seconds == 0 {
        return;
    }
    if !tooltip.is_empty() {
        tooltip.push('\n');
    }
    if energy > 0 {
        let _ = write!(tooltip, "{energy} energy");
    }
    if seconds > 0 {
        let comma = if energy > 0 { ", " } else { "" };
        let _ = write!(tooltip, "{comma}{seconds} s cooldown");
    }
}

/// Rewrites `text` for `slot`.
fn write_text(text: &mut SlotText, slot: &CardSlot, model: &HudModel) {
    text.caption.clear();
    text.name.clear();
    text.short_name.clear();
    text.tooltip.clear();
    text.minerals.clear();
    text.gas.clear();
    if let Some(price) = slot.price {
        let _ = write!(text.minerals, "{}", price.minerals);
        let _ = write!(text.gas, "{}", price.gas);
    }
    // A hangar build names its member by the catalog: "Build <member>"; a morph its target:
    // "Morph into <target>"; a warp-in its unit: "Warp in <unit>". A larva product is named
    // alone, with the count when an egg makes several: "<product> ×2".
    let verb = match slot.label {
        CardLabel::HangarBuild(_) => "Build ",
        CardLabel::Morph(_) => "Morph into ",
        CardLabel::WarpIn(_) => "Warp in ",
        _ => "",
    };
    let _ = write!(
        text.caption,
        "{}  {verb}{}",
        key_caption(slot.key),
        label_text(slot.label, model)
    );
    text.name.push_str(label_text(slot.label, model));
    text.short_name.push_str(short_label(slot.label, model));
    if let CardLabel::Hatch { count, .. } = slot.label {
        if count > 1 {
            let _ = write!(text.caption, " ×{count}");
            let _ = write!(text.name, " ×{count}");
            if !text.short_name.is_empty() {
                let _ = write!(text.short_name, " ×{count}");
            }
        }
    }
    // The hangar's build entry shows its switch by the stroke alone: its own "Auto-build" entry
    // names the state in words (plan `2026-12-07-autocast-toggle` D-9, C-4).
    if slot.autocast == Some(true) && !matches!(slot.label, CardLabel::HangarBuild(_)) {
        text.caption.push_str(AUTOCAST_SUFFIX);
    }
    if let Some(lock) = slot.lock {
        write_lock(&mut text.tooltip, lock, slot.label, model);
    } else if let Some(price) = slot.price {
        write_price(&mut text.tooltip, price);
    } else if slot.label == (CardLabel::HangarCancel { requeue: true }) {
        text.tooltip.push_str(REQUEUE_TEXT);
    }
    if let Some(spend) = slot.spend {
        write_spend(&mut text.tooltip, spend, slot.lock);
    }
    // Plan `2026-12-15-swarm-playable` D-6: a product shown with interim placeholder media says
    // so at the end of its tooltip.
    if let Some(placeholder) =
        product_of(slot.label).and_then(|unit| model.catalog.placeholder(unit))
    {
        if !text.tooltip.is_empty() {
            text.tooltip.push('\n');
        }
        text.tooltip.push_str(placeholder);
    }
}

/// The identity a slot makes or names, if it is a product entry (a unit to train or raise, a
/// morph, a warp-in, a hatch or a hangar build).
pub(super) const fn product_of(label: CardLabel) -> Option<UnitTypeId> {
    match label {
        CardLabel::Unit(unit_type)
        | CardLabel::Morph(unit_type)
        | CardLabel::WarpIn(unit_type)
        | CardLabel::HangarBuild(unit_type)
        | CardLabel::Hatch {
            product: unit_type, ..
        } => Some(unit_type),
        _ => None,
    }
}

/// Stores `slot` at a position, rewriting its words only if it changed.
fn store(
    position: &mut Option<CardSlot>,
    text: &mut SlotText,
    slot: Option<CardSlot>,
    model: &HudModel,
) {
    if *position == slot {
        return;
    }
    if let Some(slot) = &slot {
        write_text(text, slot, model);
    }
    *position = slot;
}

fn filled(entry: CardEntry, key: KeyCode) -> CardSlot {
    CardSlot {
        enabled: entry.lock.is_none(),
        action: entry.action,
        key,
        label: entry.label,
        lock: entry.lock,
        price: entry.price,
        spend: entry.spend,
        secondary: entry.secondary,
        // What is locked runs no more by itself than by a click.
        autocast: entry.autocast.map(|on| on && entry.lock.is_none()),
    }
}

/// Whether a completed selected unit can raise a structure.
fn raises(model: &HudModel, facts: &[SelectedFact]) -> bool {
    completed(model, facts).any(|archetype| !archetype.raises.is_empty())
}

/// Fills `card` for the selection described by `facts`, on `card.page`.
///
/// `facts` holds the viewer's selected units, as
/// [`HudModel::selected_facts`] gives them. Pure, so every case is tested without Bevy: the page and
/// the places the card has from before are part of the input, and a card without places is laid out
/// by the selection's types. A page past the last place is clamped to the last page.
// PERFORMANCE RATIONALE:
// Why: With units selected this runs on every tick, and a card can hold a dozen strings.
// What: Entries are visited twice through a callback, once to lay out and once to place, rather than
// collected, and a slot's text is rewritten only when that slot changed.
// Trade-off: Each list is walked twice, over small sets, in exchange for no allocation when warm.
pub fn derive_card(model: &HudModel, facts: &[SelectedFact], card: &mut CommandCard) {
    let usable = model.orders_open && !model.view.status.defeated && !facts.is_empty();
    if !usable {
        card.page = CardPage::HOME;
        card.slots = Default::default();
        card.fixed = Default::default();
        card.layout.clear();
        return;
    }
    if matches!(card.page, CardPage::Build { .. })
        && !raises(model, facts)
        && card.layout.build.is_empty()
    {
        card.page = CardPage::HOME;
    }
    let building = matches!(card.page, CardPage::Build { .. });
    let visit = |emit: &mut dyn FnMut(Place)| {
        if building {
            build_entries(model, facts, emit);
        } else {
            root_entries(model, facts, emit);
        }
    };

    // Whether the card is paged depends on its places alone; whether More leads on, on the last
    // place that holds an entry now.
    let mut layout = std::mem::take(&mut card.layout);
    let places = if building {
        &mut layout.build
    } else {
        &mut layout.root
    };
    if !building {
        settle_unit_morphs(model, facts, places);
    }
    let mut used = 0_usize;
    visit(&mut |place| {
        let index =
            index_of(places, &place).unwrap_or_else(|| settle(model, places, place.id, None));
        if place.entry.is_some() {
            used = used.max(index + 1);
        }
    });
    let paged = building || places.len() > COMMAND_CARD_SLOTS;
    let capacity = if paged {
        PAGED_ENTRIES
    } else {
        COMMAND_CARD_SLOTS
    };
    let last_place_page = places.len().saturating_sub(1) / capacity;
    let page = usize::from(card.page.index()).min(last_place_page);
    card.page = card.page.with_index(u8::try_from(page).unwrap_or(u8::MAX));
    let more = page < used.saturating_sub(1) / capacity;

    let first = page * capacity;
    let mut filled_positions = [false; COMMAND_CARD_SLOTS];
    visit(&mut |place| {
        let position = index_of(places, &place).and_then(|index| index.checked_sub(first));
        let (Some(position), Some(entry)) = (position.filter(|at| *at < capacity), place.entry)
        else {
            return;
        };
        filled_positions[position] = true;
        store(
            &mut card.slots[position],
            &mut card.text[position],
            Some(filled(entry, COMMAND_CARD_KEYS[position])),
            model,
        );
    });
    card.layout = layout;
    let positions = card.slots.iter_mut().zip(&mut card.text);
    for (position, (stored, text)) in positions.enumerate() {
        if filled_positions[position] {
            continue;
        }
        let control = if paged && position == MORE_POSITION && more {
            Some(CardEntry::free(CardAction::NextPage, CardLabel::More))
        } else if paged && position == BACK_POSITION && (building || page > 0) {
            Some(CardEntry::free(CardAction::Back, CardLabel::Back))
        } else {
            None
        };
        let slot = control.map(|entry| filled(entry, COMMAND_CARD_KEYS[position]));
        store(stored, text, slot, model);
    }
    derive_fixed(model, facts, card);
}

/// The fixed entries: Build while a selected unit [`raises`], the three Cancels ([`cancels`]), the
/// rally slots ([`rally_entry`]), and
/// Stop and Hold, each shown when a completed selected unit's settled stance accepts it (plan
/// `2026-11-23-anchored-commands` D-4). A slot whose order no selected unit takes stays empty:
/// the unit does not have the command, so it is hidden rather than locked. A unit rule M anchors
/// takes no Stop (plan `2026-12-08-zerg-burrow` D-5, admission's `takes_order`).
fn derive_fixed(model: &HudModel, facts: &[SelectedFact], card: &mut CommandCard) {
    let (mut stop, mut hold) = (false, false);
    for fact in facts.iter().filter(|fact| !fact.foundation) {
        if let Some(archetype) = model.catalog.archetype(fact.unit_type) {
            let orders = settled_orders(model, fact, archetype);
            stop |= orders.stop && !fact.stance_cannot_move;
            hold |= orders.hold_position;
        }
    }
    let [foundation, morph, channel] = cancels(model, facts);
    let order = CardAction::Order;
    let entries = [
        (order(UnitOrder::Stop), CardLabel::Stop, STOP_KEY, stop),
        (
            order(UnitOrder::HoldPosition),
            CardLabel::Hold,
            HOLD_POSITION_KEY,
            hold,
        ),
        (
            CardAction::OpenBuildMenu,
            CardLabel::Build,
            BUILD_KEY,
            raises(model, facts),
        ),
        (
            order(UnitOrder::CancelConstruction),
            CardLabel::CancelBuild,
            CANCEL_BUILD_KEY,
            foundation,
        ),
        (
            order(UnitOrder::CancelMorph),
            CardLabel::CancelMorph,
            CANCEL_MORPH_KEY,
            morph,
        ),
        (
            order(UnitOrder::CancelChannel),
            CardLabel::CancelChannel,
            CANCEL_CHANNEL_KEY,
            channel,
        ),
    ];
    for ((action, label, key, shown), (position, text)) in entries
        .into_iter()
        .zip(card.fixed.iter_mut().zip(&mut card.fixed_text))
    {
        let slot = shown.then(|| filled(CardEntry::free(action, label), key));
        store(position, text, slot, model);
    }
    let places = card.fixed.iter_mut().zip(&mut card.fixed_text);
    for ((slot, key), (position, text)) in (0_u8..).zip(RALLY_KEYS).zip(places.skip(RALLY_ENTRY)) {
        let entry = rally_entry(model, facts, slot).map(|entry| filled(entry, key));
        store(position, text, entry, model);
    }
}

/// The plain orders `fact`'s unit accepts in the stance it is in or is switching to: its
/// `ModeStateView`'s settled mode in `archetype`'s per-mode sets, or the default stance's set
/// when it has no state or settles in no mode. The same rule as admission's
/// `Entity::settled_stance_orders`, read from the viewer's `PlayerView`.
fn settled_orders(
    model: &HudModel,
    fact: &SelectedFact,
    archetype: &ArchetypeCommands,
) -> sim_types::StanceOrders {
    settled_mode(model, fact)
        .and_then(|mode| archetype.mode_orders.get(usize::from(mode)).copied())
        .unwrap_or(archetype.default_orders)
}

/// The A command of `fact`'s unit in the stance it is in or is switching to, by
/// [`settled_orders`]; the rule of admission's `Entity::settled_attack_command`. A unit whose
/// type the HUD catalog does not hold has none.
fn settled_attack(model: &HudModel, fact: &SelectedFact) -> AttackCommand {
    model
        .catalog
        .archetype(fact.unit_type)
        .map_or(AttackCommand::None, |archetype| {
            settled_orders(model, fact, archetype).attack
        })
}

/// The index of the mode `fact`'s unit is in or is switching to, from its `ModeStateView` in
/// the viewer's `PlayerView`; `None` for a unit without a state or settling in no mode.
fn settled_mode(model: &HudModel, fact: &SelectedFact) -> Option<u8> {
    let states = &model.view.mode_states;
    states
        .binary_search_by_key(&fact.id, |state| state.entity)
        .ok()
        .and_then(|index| states[index].settled_mode)
}

/// Keeps [`CommandCard`] in step with the model and the page.
///
/// A selection the player changed, or the end of a placement, returns the card to its root. A
/// placement that ended because the last builder was lost does not: the player pressed nothing, and
/// the root's commands would come under the keys of the build list.
/// Re-derives only when the model was rewritten or the page moved.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
pub fn refresh_command_card(
    model: Res<'_, HudModel>,
    selection: Res<'_, BattleSelection>,
    mode: Res<'_, CommandMode>,
    mut card: ResMut<'_, CommandCard>,
) {
    let card = card.bypass_change_detection();
    let placed =
        matches!(card.seen_mode, CommandMode::Place(_)) && !matches!(*mode, CommandMode::Place(_));
    card.seen_mode = *mode;
    // The model still lists a builder that went inside a structure on this very frame.
    let mut left = model.selected_facts().iter().filter(|fact| {
        let archetype = model.catalog.archetype(fact.unit_type);
        !fact.foundation
            && selection.contains(fact.id)
            && archetype.is_some_and(|archetype| !archetype.raises.is_empty())
    });
    if placed && left.next().is_some() {
        card.page = CardPage::HOME;
    }
    card.follow_selection(&model);
}

#[cfg(test)]
mod tests {
    /// Plan `2026-12-05-half-unit-supply` D-9: a price's supply is shown exactly, a half as
    /// `0.5`, and no supply is not mentioned.
    #[test]
    fn a_price_shows_half_supply_exactly() {
        let mut tooltip = String::new();
        write_price(
            &mut tooltip,
            CardPrice {
                minerals: 25,
                gas: 0,
                supply: Supply::HALF,
            },
        );
        assert_eq!(tooltip, "25 minerals, 0.5 supply");
        tooltip.clear();
        write_price(
            &mut tooltip,
            CardPrice {
                minerals: 25,
                gas: 25,
                supply: Supply::ZERO,
            },
        );
        assert_eq!(tooltip, "25 minerals, 25 gas");
    }

    use std::collections::BTreeMap;

    use super::super::catalog::CommandCatalog;
    use super::*;
    use crate::battle_pipeline::commands::ModeDirection;
    use sim_core::entity::Cargo;
    use sim_core::{SimWorld, UnitArchetype};
    use sim_map::{CliffLevel, GameMap, MapCell, ResourceKind};
    use sim_types::{FactionId, PeonRule, PlayerSlot};
    use sim_types::{MatchResult, PlayerId, ShapeKind, SimScalar, SimVec2, Tick};

    type TestResult = Result<(), Box<dyn std::error::Error>>;
    type Outcome<T> = Result<T, Box<dyn std::error::Error>>;

    const ME: PlayerId = PlayerId(0);

    fn flat_world() -> Outcome<SimWorld> {
        let map = GameMap::new(96, 96, MapCell::default_ground(CliffLevel(0)))?;
        Ok(sim_fixtures::world(map, 21))
    }

    fn is_dome(archetype: &UnitArchetype) -> bool {
        matches!(archetype.shape, ShapeKind::BuildingDome { .. })
    }

    fn type_where(
        world: &SimWorld,
        wanted: impl Fn(&UnitArchetype) -> bool,
    ) -> Outcome<UnitTypeId> {
        Ok(world
            .catalog
            .archetypes()
            .find(|archetype| wanted(archetype))
            .map(|archetype| archetype.unit_type_id)
            .ok_or("the catalog has no such role")?)
    }

    fn unit_where(
        world: &mut SimWorld,
        wanted: impl Fn(&UnitArchetype) -> bool,
    ) -> Outcome<EntityId> {
        let unit_type = type_where(world, |a| !is_dome(a) && wanted(a))?;
        let slot = i32::try_from(world.entities.len())?;
        let at = SimVec2::new(SimScalar::from_i32(4 + 3 * slot), SimScalar::from_i32(10));
        Ok(world.spawn_unit(unit_type, ME, at)?)
    }

    fn worker(world: &mut SimWorld) -> Outcome<EntityId> {
        unit_where(world, |a| {
            a.capabilities.harvester.is_some() && a.capabilities.can_construct()
        })
    }

    /// The first structure a worker's faction trains something at.
    fn factory(world: &mut SimWorld, corner: u32) -> Outcome<EntityId> {
        let builder = type_where(world, |a| {
            !is_dome(a) && a.capabilities.harvester.is_some() && a.capabilities.can_construct()
        })?;
        let faction = world.catalog.get(builder)?.faction;
        let unit_type = type_where(world, |a| {
            is_dome(a) && a.faction == faction && !a.trains_units.is_empty()
        })?;
        Ok(world.spawn_structure(unit_type, ME, corner, corner)?)
    }

    /// The model of `world` as `ME` sees it, with media refused for every type in `unpresentable`.
    fn model_of(world: &SimWorld, unpresentable: &[UnitTypeId]) -> HudModel {
        let mut model = HudModel::default();
        model.catalog =
            CommandCatalog::build(&world.catalog, &world.upgrade_catalog, |unit_type| {
                unpresentable
                    .contains(&unit_type)
                    .then(|| "no media".to_owned())
            });
        model.orders_open = !world.match_state.result.is_over();
        world.write_player_view(ME, &mut model.view);
        model
    }

    fn fact(world: &SimWorld, id: EntityId) -> SelectedFact {
        SelectedFact {
            id,
            unit_type: world.entities[&id].unit_type_id,
            foundation: !world.entities[&id].is_completed,
            build_progress: 0.0,
            paused: false,
            stance_cannot_move: super::super::model::stance_anchored(world, id),
        }
    }

    fn card_for(world: &SimWorld, selected: &[EntityId]) -> CommandCard {
        let facts: Vec<_> = selected.iter().map(|id| fact(world, *id)).collect();
        let mut card = CommandCard::default();
        derive_card(&model_of(world, &[]), &facts, &mut card);
        card
    }

    /// The labels of the list in key order, then those of the Cancels and the rally slots.
    fn labels(card: &CommandCard) -> Vec<CardLabel> {
        let cancels = card.fixed.iter().skip(3);
        let shown = card.slots.iter().chain(cancels).flatten();
        shown.map(|slot| slot.label).collect()
    }

    /// The position of the first entry whose label `wanted` accepts.
    fn place_of(card: &CommandCard, wanted: impl Fn(&CardLabel) -> bool) -> Option<usize> {
        let mut slots = card.slots.iter();
        slots.position(|slot| slot.as_ref().is_some_and(|slot| wanted(&slot.label)))
    }

    /// `labels` without the Load All of the command hall analogue (plan
    /// `2026-12-07-transport-unload-cadence` Amendment 1, D-A11).
    fn labels_without_load_all(card: &CommandCard) -> Vec<CardLabel> {
        let mut shown = labels(card);
        shown.retain(|label| *label != CardLabel::LoadAll);
        shown
    }

    fn slot_with(card: &CommandCard, label: CardLabel) -> Option<&CardSlot> {
        let mut slots = card.slots.iter().chain(&card.fixed).flatten();
        slots.find(|slot| slot.label == label)
    }

    /// Opens the build page for `selected`.
    fn build_page(world: &SimWorld, selected: &[EntityId], page: u8) -> CommandCard {
        let facts: Vec<_> = selected.iter().map(|id| fact(world, *id)).collect();
        let mut card = CommandCard {
            page: CardPage::Build { page },
            ..CommandCard::default()
        };
        derive_card(&model_of(world, &[]), &facts, &mut card);
        card
    }

    #[test]
    fn a_default_card_is_empty() {
        let card = CommandCard::default();
        assert!(card.slots.iter().all(Option::is_none));
        assert!(card.fixed.iter().all(Option::is_none));
        assert_eq!(card.page, CardPage::HOME);
    }

    #[test]
    fn a_worker_can_attack_build_stop_and_hold() -> TestResult {
        let mut world = flat_world()?;
        let unit = worker(&mut world)?;
        let card = card_for(&world, &[unit]);
        // The worker's Repair is a cast entry, between Attack and Build (plan
        // `2026-12-16-heal-and-repair` D-10).
        let shown = labels(&card);
        assert!(
            matches!(shown.as_slice(), [CardLabel::Attack, CardLabel::Cast(_)]),
            "{shown:?}"
        );
        let [Some(stop), Some(hold), Some(build), ..] = &card.fixed else {
            return Err("a worker shows Stop, Hold and Build".into());
        };
        assert_eq!(build.action, CardAction::OpenBuildMenu);
        assert_eq!(stop.key, STOP_KEY);
        assert_eq!(hold.key, HOLD_POSITION_KEY);
        Ok(())
    }

    /// The key of the build entry of the card for `selected`.
    fn key_of_build(world: &SimWorld, selected: &[EntityId]) -> Outcome<KeyCode> {
        let card = card_for(world, selected);
        let mut entries = card.slots.iter().chain(&card.fixed).flatten();
        let build = entries.find(|slot| slot.action == CardAction::OpenBuildMenu);
        Ok(build.ok_or("no build entry")?.key)
    }

    /// Playtest 6, fault 4: Build took its position's key, so it was another key for each
    /// faction's workers and changed when a caster joined them.
    #[test]
    fn build_has_one_key_for_every_faction_and_selection() -> TestResult {
        let catalog = flat_world()?.catalog.clone();
        let builds = |a: &UnitArchetype| !is_dome(a) && a.capabilities.builder.is_some();
        let mut factions: Vec<_> = catalog
            .archetypes()
            .filter(|a| builds(a))
            .map(|a| a.faction)
            .collect();
        factions.dedup();
        assert!(factions.len() >= 3, "a worker of each faction");
        let mut casters = 0;
        for faction in factions {
            let mut world = flat_world()?;
            let ours = |a: &UnitArchetype| a.faction == faction;
            let worker = unit_where(&mut world, |a| ours(a) && builds(a))?;
            let mut selections = vec![vec![worker]];
            let commands = model_of(&world, &[]).catalog;
            let casts = |a: &UnitArchetype| {
                let entry = commands.archetype(a.unit_type_id);
                entry.is_some_and(|entry| !entry.casts.is_empty())
            };
            let kinds: Vec<_> = catalog
                .archetypes()
                .filter(|a| ours(a) && !is_dome(a) && !builds(a) && casts(a))
                .map(|a| a.unit_type_id)
                .collect();
            for (kind, x) in kinds.into_iter().zip((8..).step_by(6)) {
                let caster = world.spawn_unit(kind, ME, SimVec2::from_i32(x, 60))?;
                selections.push(vec![worker, caster]);
                casters += 1;
            }
            let dome = type_where(&world, |a| ours(a) && is_dome(a))?;
            let foundation = world.spawn_structure(dome, ME, 40, 40)?;
            world
                .entities
                .get_mut(&foundation)
                .ok_or("foundation")?
                .is_completed = false;
            selections.push(vec![worker, foundation]);
            for selection in selections {
                assert_eq!(
                    key_of_build(&world, &selection)?,
                    BUILD_KEY,
                    "{faction:?} {selection:?}"
                );
            }
        }
        assert!(casters > 0, "a caster beside a worker");
        Ok(())
    }

    /// Playtest 9, F4: the rally took its position's key, so it was T on a hall, R on the hall it
    /// morphs into, and there T loaded workers and R had started another morph.
    #[test]
    fn a_rally_has_one_key_and_place_on_every_structure_and_no_card_has_a_key_twice() -> TestResult
    {
        let catalog = flat_world()?.catalog.clone();
        let mut factions = std::collections::BTreeSet::new();
        for archetype in catalog.archetypes() {
            let mut world = flat_world()?;
            let mate = type_where(&world, |a| {
                a.faction == archetype.faction && a.capabilities.builder.is_some()
            });
            let id = if !is_dome(archetype) {
                world.spawn_unit(archetype.unit_type_id, ME, SimVec2::from_i32(30, 30))?
            } else if archetype.capabilities.is_gas_extractor {
                continue;
            } else {
                world.spawn_structure(archetype.unit_type_id, ME, 30, 30)?
            };
            let mut selections = vec![vec![id]];
            if let Ok(mate) = mate {
                let mate = world.spawn_unit(mate, ME, SimVec2::from_i32(60, 60))?;
                selections.push(if id < mate {
                    vec![id, mate]
                } else {
                    vec![mate, id]
                });
            }
            for selection in selections {
                let card = card_for(&world, &selection);
                let shown = || card.slots.iter().chain(&card.fixed).flatten();
                let keys: Vec<_> = shown().map(|slot| slot.key).collect();
                for (index, key) in keys.iter().enumerate() {
                    assert!(
                        !keys[index + 1..].contains(key),
                        "{}: {key:?} twice",
                        archetype.slug
                    );
                }
                let slots = archetype
                    .rally
                    .as_ref()
                    .map_or(0, |rally| rally.slots.len());
                for (slot, rally_key) in RALLY_KEYS.into_iter().enumerate().take(slots) {
                    let action = CardAction::Mode(CommandMode::Rally {
                        slot: u8::try_from(slot)?,
                    });
                    let entries: Vec<_> = shown().filter(|slot| slot.action == action).collect();
                    assert_eq!(entries.len(), 1, "{}", archetype.slug);
                    assert_eq!(entries[0].key, rally_key, "{}", archetype.slug);
                    assert!(entries[0].enabled);
                }
                if slots > 0 && selection.len() == 1 {
                    factions.insert(archetype.faction);
                    let shown = std::array::from_fn(|entry| card.fixed[entry].is_some());
                    let (columns, _) = super::super::card_panel::fixed_columns(shown);
                    assert_eq!(columns[RALLY_ENTRY], 2, "{}", archetype.slug);
                }
            }
        }
        assert_eq!(factions.len(), 4, "every faction rallies");
        Ok(())
    }

    /// What stood behind the rally in the list keeps its key, although the rally left the list.
    #[test]
    fn the_load_of_a_hall_keeps_the_key_it_had_behind_the_rally() -> TestResult {
        let mut world = flat_world()?;
        let commands = model_of(&world, &[]).catalog;
        let hall = type_where(&world, |a| {
            let entry = commands.archetype(a.unit_type_id);
            a.rally.is_some() && entry.is_some_and(|entry| entry.load_all)
        })?;
        let hall = world.spawn_structure(hall, ME, 30, 30)?;
        let card = card_for(&world, &[hall]);
        let load = place_of(&card, |label| *label == CardLabel::LoadAll).ok_or("no load")?;
        assert_eq!(card.slots[load].as_ref().ok_or("slot")?.key, KeyCode::KeyY);
        assert!(
            card.slots[load - 1].is_none(),
            "the rally's old place is empty"
        );
        Ok(())
    }

    #[test]
    fn a_position_keeps_its_key_whatever_fills_it() -> TestResult {
        let mut world = flat_world()?;
        let unit = worker(&mut world)?;
        let card = card_for(&world, &[unit]);
        for (slot, key) in card.slots.iter().zip(COMMAND_CARD_KEYS) {
            if let Some(slot) = slot {
                assert_eq!(slot.key, key);
            }
        }
        Ok(())
    }

    #[test]
    fn a_structure_shows_what_it_trains_and_its_rally() -> TestResult {
        let mut world = flat_world()?;
        let structure = factory(&mut world, 30)?;
        let card = card_for(&world, &[structure]);
        let trained = world
            .catalog
            .get(world.entities[&structure].unit_type_id)?
            .trains_units
            .iter()
            .filter_map(|slug| world.catalog.get_by_slug(slug))
            .filter(|product| !is_dome(product))
            .count();
        assert!(trained > 0);
        let trains = card
            .slots
            .iter()
            .flatten()
            .filter(|slot| matches!(slot.action, CardAction::Train(_)))
            .count();
        assert_eq!(trains, trained);
        let fixed: Vec<_> = card.fixed.iter().flatten().map(|slot| slot.key).collect();
        assert_eq!(fixed, [RALLY_KEYS[0]]);
        Ok(())
    }

    /// A foundation of a structure with a rally offers its Cancel and the rally entry, and takes
    /// no train entry (5.0.14 rallies a building under construction); beside a finished one of
    /// its type the two share one rally entry, after the trains.
    #[test]
    fn a_foundation_offers_its_cancellation_and_its_rally() -> TestResult {
        let mut world = flat_world()?;
        // A producer that provides no supply, so unfinishing it leaves the ledger sound.
        let unit_type = type_where(&world, |a| {
            is_dome(a)
                && !a.trains_units.is_empty()
                && a.rally.is_some()
                && a.supply_provided.is_zero()
        })?;
        let structure = world.spawn_structure(unit_type, ME, 30, 30)?;
        world
            .entities
            .get_mut(&structure)
            .ok_or("absent")?
            .is_completed = false;
        let mut model = model_of(&world, &[]);
        model.view.options.clear();
        let mut card = CommandCard::default();
        derive_card(&model, &[fact(&world, structure)], &mut card);
        let shown = labels(&card);
        assert!(
            matches!(
                shown[..],
                [CardLabel::CancelBuild, CardLabel::Rally { slot: 0, .. }]
            ),
            "{shown:?}"
        );
        assert_eq!(
            slot_with(&card, CardLabel::CancelBuild)
                .ok_or("cancel")?
                .action,
            CardAction::Order(UnitOrder::CancelConstruction)
        );
        let rally = card.fixed[RALLY_ENTRY].as_ref().ok_or("no rally")?;
        assert_eq!(
            rally.action,
            CardAction::Mode(CommandMode::Rally { slot: 0 })
        );
        assert!(rally.enabled);

        let finished = world.spawn_structure(unit_type, ME, 10, 10)?;
        assert_eq!(
            card_for(&world, &[finished]).fixed[RALLY_ENTRY].as_ref(),
            Some(rally),
            "the rally has its key before the structure is finished"
        );
        let mixed = labels(&card_for(&world, &[structure, finished]));
        let rallies = mixed
            .iter()
            .filter(|label| matches!(label, CardLabel::Rally { .. }))
            .count();
        assert_eq!(rallies, 1, "{mixed:?}");
        Ok(())
    }

    /// Plan `2026-12-10-faction-construction` P-17 (D-11): the card of a foundation that raises
    /// itself, laid through the simulation by a released builder (the Probe analogue), lists
    /// Cancel and no `Construct`, alone and beside its builder.
    #[test]
    fn a_self_raising_foundation_offers_cancel_and_no_construct() -> TestResult {
        let mut world = flat_world()?;
        let probe = unit_where(&mut world, |a| {
            a.capabilities.harvester.is_some()
                && a.capabilities
                    .builder
                    .is_some_and(|spec| spec.peon == PeonRule::Released)
        })?;
        let faction = world
            .catalog
            .get(world.entities[&probe].unit_type_id)?
            .faction;
        let provider = type_where(&world, |a| {
            is_dome(a)
                && a.faction == faction
                && a.requires_structures.is_empty()
                && !a.supply_provided.is_zero()
                && !a.capabilities.is_resource_dropoff
                && a.placement_requires.is_empty()
        })?;
        world.player_resources[PlayerSlot::ALL[0]].minerals = 1000;
        let mut commands = vec![sim_types::PlayerCommand {
            player_id: ME,
            entities: vec![probe],
            order: UnitOrder::Build {
                structure_type: provider,
                cell_x: 30,
                cell_y: 30,
            },
            queue: false,
        }];
        let foundation = (0..800)
            .find_map(|_| {
                let tick = world.current_tick;
                world.step(&sim_types::TickBundle {
                    tick: Tick(tick),
                    commands: std::mem::take(&mut commands),
                    state_checksum: None,
                });
                world
                    .entities
                    .values()
                    .find(|e| e.unit_type_id == provider)
                    .map(|e| e.id)
            })
            .ok_or("the foundation was never laid")?;
        assert!(world.entities[&foundation]
            .construction
            .is_some_and(|record| record.raises_itself()));
        let construct = |card: &CommandCard| {
            card.slots
                .iter()
                .flatten()
                .any(|slot| matches!(slot.action, CardAction::Order(UnitOrder::Construct { .. })))
        };
        let card = card_for(&world, &[foundation]);
        assert_eq!(labels(&card), [CardLabel::CancelBuild]);
        assert!(!construct(&card));
        let both = card_for(&world, &[probe, foundation]);
        assert!(labels(&both).contains(&CardLabel::CancelBuild));
        assert!(!construct(&both));
        Ok(())
    }

    #[test]
    fn a_mixed_group_shows_the_union_without_repeats() -> TestResult {
        let mut world = flat_world()?;
        let unit = worker(&mut world)?;
        let other = worker(&mut world)?;
        let structure = factory(&mut world, 30)?;
        let card = card_for(&world, &[unit, other, structure]);
        let shown = labels_without_load_all(&card);
        // The workers' one Repair entry, not repeated (plan `2026-12-16-heal-and-repair` D-10).
        assert!(
            matches!(shown[..2], [CardLabel::Attack, CardLabel::Cast(_)]),
            "{shown:?}"
        );
        // The structure's trains, then its one rally entry last (plan `2026-11-25-rallies` D-8).
        let (rally, trains) = shown[2..].split_last().ok_or("entries")?;
        assert!(trains
            .iter()
            .all(|label| matches!(label, CardLabel::Unit(_) | CardLabel::Morph(_))));
        assert!(
            matches!(rally, CardLabel::Rally { slot: 0, .. }),
            "{rally:?}"
        );
        let mut distinct = shown.clone();
        distinct.dedup();
        assert_eq!(distinct, shown);
        assert!(card.fixed[..3].iter().all(Option::is_some));
        Ok(())
    }

    #[test]
    fn an_inspected_enemy_or_an_empty_selection_gives_an_empty_card() -> TestResult {
        let mut world = flat_world()?;
        worker(&mut world)?;
        let card = card_for(&world, &[]);
        assert!(card.slots.iter().all(Option::is_none));
        assert!(card.fixed.iter().all(Option::is_none));
        Ok(())
    }

    #[test]
    fn a_finished_match_empties_the_card_and_returns_home() -> TestResult {
        let mut world = flat_world()?;
        let unit = worker(&mut world)?;
        let mut card = build_page(&world, &[unit], 0);
        assert!(card.slots.iter().any(Option::is_some));

        world.match_state.result = MatchResult::Draw { tick: Tick(1) };
        derive_card(&model_of(&world, &[]), &[fact(&world, unit)], &mut card);

        assert!(card.slots.iter().all(Option::is_none));
        assert!(card.fixed.iter().all(Option::is_none));
        assert_eq!(card.page, CardPage::HOME);
        Ok(())
    }

    #[test]
    fn a_defeated_player_gets_no_card() -> TestResult {
        let mut world = flat_world()?;
        let unit = worker(&mut world)?;
        let mut model = model_of(&world, &[]);
        model.view.status.defeated = true;
        let mut card = CommandCard::default();
        derive_card(&model, &[fact(&world, unit)], &mut card);
        assert!(card.slots.iter().all(Option::is_none));
        Ok(())
    }

    #[test]
    fn a_laden_worker_can_return_its_cargo_and_an_unladen_one_cannot() -> TestResult {
        let mut world = flat_world()?;
        let unit = worker(&mut world)?;
        assert_eq!(
            slot_with(&card_for(&world, &[unit]), CardLabel::ReturnCargo),
            None
        );

        world.entities.get_mut(&unit).ok_or("absent")?.cargo = Some(Cargo {
            kind: ResourceKind::Mineral,
            amount: 5,
        });
        let card = card_for(&world, &[unit]);
        let slot = slot_with(&card, CardLabel::ReturnCargo).ok_or("no entry")?;
        assert_eq!(slot.action, CardAction::Order(UnitOrder::ReturnCargo));
        Ok(())
    }

    #[test]
    fn a_unit_carrier_offers_load_always_and_unload_only_with_passengers() -> TestResult {
        let mut world = flat_world()?;
        let carrier = unit_where(&mut world, |a| a.capabilities.transport.is_some())?;
        let empty = card_for(&world, &[carrier]);
        assert_eq!(slot_with(&empty, CardLabel::Unload), None);
        let load = slot_with(&empty, CardLabel::LoadUnit).ok_or("no Load")?;
        assert_eq!(load.action, CardAction::Mode(CommandMode::LoadUnit));

        let mut model = model_of(&world, &[]);
        model.view.carriers[0].slots_used = 2;
        let mut card = CommandCard::default();
        derive_card(&model, &[fact(&world, carrier)], &mut card);
        let slot = slot_with(&card, CardLabel::Unload).ok_or("no entry")?;
        assert_eq!(slot.action, CardAction::Mode(CommandMode::UnloadAt));
        Ok(())
    }

    /// C-1 (plan `2026-12-09-nydus-network` D-11): an exit of a shared hold that an ability
    /// does not lay (the Network analogue) shows its Summon as a point cast that lays the other
    /// exit, Load (the targeted Load mode), Set Rally Point and, while the hold has anyone, the
    /// direct Unload All; the laid exit (the Worm analogue) shows Load, Set Rally Point and
    /// Unload All alike; both show Stop (B-349), and while the Worm emerges no Cancel (its
    /// row is not cancelable). Every role is found by capability, never by name.
    #[test]
    fn a_shared_hold_exit_offers_summon_load_rally_and_unload() -> TestResult {
        let mut world = flat_world()?;
        let exit = |a: &UnitArchetype| {
            is_dome(a)
                && a.capabilities
                    .transport
                    .as_ref()
                    .is_some_and(|spec| spec.hold.is_some())
        };
        let network_type = type_where(&world, |a| exit(a) && !a.placed_by_ability)?;
        let worm_type = type_where(&world, |a| exit(a) && a.placed_by_ability)?;
        let worm_slug = world.catalog.get(worm_type)?.slug.clone();
        let network = world.spawn_structure(network_type, ME, 20, 20)?;
        let worm = world.spawn_structure(worm_type, ME, 40, 40)?;

        let card = card_for(&world, &[network]);
        let shown = labels(&card);
        let summon = card
            .slots
            .iter()
            .flatten()
            .find_map(|slot| match slot.action {
                CardAction::Mode(CommandMode::CastAtPoint(key)) => Some(key),
                _ => None,
            })
            .ok_or("the Summon point cast")?;
        let (ability, _) = summon.ability(&world).ok_or("the Summon resolves")?;
        let sim_types::AbilityEffectSpec::PlaceStructure(spec) = &ability.effect else {
            return Err(format!("the Summon lays a structure: {:?}", ability.effect).into());
        };
        assert_eq!(spec.structure, worm_slug, "it lays the other exit");
        let load = slot_with(&card, CardLabel::LoadUnit).ok_or("Load")?;
        assert_eq!(load.action, CardAction::Mode(CommandMode::LoadUnit));
        assert!(
            shown
                .iter()
                .any(|label| matches!(label, CardLabel::Rally { slot: 0, .. })),
            "Set Rally Point: {shown:?}"
        );
        assert_eq!(
            slot_with(&card, CardLabel::Unload),
            None,
            "the hold is empty"
        );
        assert_eq!(
            slot_with(&card, CardLabel::LoadAll),
            None,
            "5.0.14 hides it"
        );

        // One passenger in the hold: every exit reports it, and both show Unload All.
        let mut model = model_of(&world, &[]);
        for carrier in &mut model.view.carriers {
            carrier.slots_used = 1;
            carrier.passengers = 1;
        }
        for id in [network, worm] {
            let mut loaded = CommandCard::default();
            derive_card(&model, &[fact(&world, id)], &mut loaded);
            let unload = slot_with(&loaded, CardLabel::Unload).ok_or("Unload All")?;
            assert_eq!(unload.action, CardAction::Order(UnitOrder::UnloadAll));
            assert!(slot_with(&loaded, CardLabel::LoadUnit).is_some(), "Load");
            assert!(
                labels(&loaded)
                    .iter()
                    .any(|label| matches!(label, CardLabel::Rally { slot: 0, .. })),
                "Set Rally Point"
            );
            // B-349 (Amendment 3): both exits carry 5.0.14's `stop`, from their rows' authored
            // default stance; a structure never takes Hold Position.
            let [Some(stop), None, ..] = &loaded.fixed else {
                return Err(format!("Stop and no Hold Position: {:?}", loaded.fixed).into());
            };
            assert_eq!(stop.label, CardLabel::Stop);
            assert_eq!(stop.key, STOP_KEY);
            assert_eq!(stop.action, CardAction::Order(UnitOrder::Stop));
        }

        // An emerging Worm analogue offers no Cancel; an ordinary foundation still does.
        world
            .entities
            .get_mut(&worm)
            .ok_or("the Worm")?
            .is_completed = false;
        let emerging = card_for(&world, &[worm]);
        assert_eq!(slot_with(&emerging, CardLabel::CancelBuild), None);
        world
            .entities
            .get_mut(&network)
            .ok_or("the Network")?
            .is_completed = false;
        let raised = card_for(&world, &[network]);
        assert!(slot_with(&raised, CardLabel::CancelBuild).is_some());
        Ok(())
    }

    /// P-16 (plan `2026-12-09-bunker-garrison` D-12): a garrison carrier's card ends with Attack
    /// (the A mode), Stop, Stim while a passenger has an unlocked overclock, Load (the Load
    /// mode) and, while it holds anyone, the direct Unload All, in that order; the Stim entry
    /// appears once the passenger's overclock is researched.
    #[test]
    fn a_garrison_carrier_offers_attack_stop_stim_load_and_unload() -> TestResult {
        let mut world = flat_world()?;
        let kind = type_where(&world, |a| {
            a.capabilities
                .transport
                .as_ref()
                .is_some_and(|spec| spec.garrison.is_some())
        })?;
        let spec = world
            .catalog
            .get(kind)?
            .capabilities
            .transport
            .clone()
            .ok_or("a carrier")?;
        let bunker = world.spawn_structure(kind, ME, 30, 30)?;
        let tail = |card: &CommandCard, count: usize| {
            let shown: Vec<_> = card.slots.iter().flatten().map(|slot| slot.label).collect();
            shown[shown.len().saturating_sub(count)..].to_vec()
        };
        let empty = card_for(&world, &[bunker]);
        assert_eq!(
            tail(&empty, 3),
            [CardLabel::Attack, CardLabel::Stop, CardLabel::LoadUnit],
            "{:?}",
            labels(&empty)
        );
        let attack = slot_with(&empty, CardLabel::Attack).ok_or("Attack")?;
        assert_eq!(attack.action, CardAction::Mode(CommandMode::AttackMove));
        let load = slot_with(&empty, CardLabel::LoadUnit).ok_or("Load")?;
        assert_eq!(load.action, CardAction::Mode(CommandMode::LoadUnit));

        let passenger_type = type_where(&world, |a| {
            a.overclock.is_some()
                && a.cargo_size > 0
                && spec.admits(a.unit_type_id, a.faction, a.attributes)
        })?;
        let passenger = world.spawn_unit(passenger_type, ME, SimVec2::from_i32(31, 27))?;
        world.try_load_unit_into_transport(passenger, bunker)?;
        assert_eq!(
            tail(&card_for(&world, &[bunker]), 4),
            [
                CardLabel::Attack,
                CardLabel::Stop,
                CardLabel::LoadUnit,
                CardLabel::Unload
            ],
            "no Stim before the research"
        );
        let slug = world.catalog.get(passenger_type)?.slug.clone();
        let research = world
            .upgrade_catalog
            .upgrades()
            .find(|upgrade| {
                upgrade.effects.iter().any(|effect| {
                    matches!(effect, sim_types::UpgradeEffect::UnlockAbility { target_slug, .. }
                        if *target_slug == slug)
                })
            })
            .map(|upgrade| upgrade.slug.clone())
            .ok_or("the research that unlocks its overclock")?;
        world.research_upgrade(ME, &research)?;
        let card = card_for(&world, &[bunker]);
        assert_eq!(
            tail(&card, 5),
            [
                CardLabel::Attack,
                CardLabel::Stop,
                CardLabel::Overclock,
                CardLabel::LoadUnit,
                CardLabel::Unload
            ]
        );
        let stim = slot_with(&card, CardLabel::Overclock).ok_or("Stim")?;
        assert_eq!(stim.action, CardAction::Order(UnitOrder::UseStim));
        let unload = slot_with(&card, CardLabel::Unload).ok_or("Unload All")?;
        assert_eq!(unload.action, CardAction::Order(UnitOrder::UnloadAll));
        Ok(())
    }

    /// Plan `2026-12-07-transport-unload-cadence` Amendment 1, C-A1, S-A8: a command hall shows
    /// Load as a direct `LoadAll`, and, while it holds passengers, Unload as a direct
    /// `UnloadAll` (no mode), both last, so its train entries keep their positions; a
    /// unit carrier keeps the targeted mode (above).
    #[test]
    fn a_command_hall_offers_load_all_and_a_direct_unload_all() -> TestResult {
        let mut world = flat_world()?;
        let hall = factory(&mut world, 30)?;
        let card = card_for(&world, &[hall]);
        let listed = |card: &CommandCard| -> Vec<CardLabel> {
            card.slots.iter().flatten().map(|slot| slot.label).collect()
        };
        let empty = listed(&card);
        assert_eq!(empty.last(), Some(&CardLabel::LoadAll), "{empty:?}");
        let load = slot_with(&card, CardLabel::LoadAll).ok_or("a Load entry")?;
        assert_eq!(load.action, CardAction::Order(UnitOrder::LoadAll));
        assert_eq!(slot_with(&card, CardLabel::Unload), None, "nobody aboard");

        let mut model = model_of(&world, &[]);
        model
            .view
            .carriers
            .iter_mut()
            .find(|carrier| carrier.entity == hall)
            .ok_or("the hall is a carrier")?
            .slots_used = 2;
        let mut loaded = CommandCard::default();
        derive_card(&model, &[fact(&world, hall)], &mut loaded);
        let shown = listed(&loaded);
        assert_eq!(
            shown[..empty.len()],
            empty[..],
            "the earlier entries keep their positions"
        );
        assert_eq!(shown.last(), Some(&CardLabel::Unload));
        let unload = slot_with(&loaded, CardLabel::Unload).ok_or("an Unload entry")?;
        assert_eq!(unload.action, CardAction::Order(UnitOrder::UnloadAll));
        Ok(())
    }

    #[test]
    fn overclock_is_disabled_until_researched_and_names_what_to_research() -> TestResult {
        let mut world = flat_world()?;
        let unit = unit_where(&mut world, |a| a.overclock.is_some())?;
        let unit_type = world.entities[&unit].unit_type_id;
        let mut model = model_of(&world, &[]);
        assert_eq!(model.view.overclock_ready, []);
        let mut card = CommandCard::default();
        derive_card(&model, &[fact(&world, unit)], &mut card);
        let (position, slot) = card
            .slots
            .iter()
            .flatten()
            .enumerate()
            .find(|(_, slot)| slot.label == CardLabel::Overclock)
            .ok_or("no entry")?;
        assert!(!slot.enabled);
        assert!(matches!(slot.lock, Some(CardLock::NeedsResearch(Some(_)))));
        let needed = world
            .upgrade_catalog
            .upgrades()
            .find(|upgrade| {
                Some(upgrade.upgrade_id)
                    == model
                        .catalog
                        .archetype(unit_type)
                        .and_then(|a| a.overclock_unlock)
            })
            .ok_or("no upgrade unlocks it")?;
        let tooltip = &card.text[position].tooltip;
        let line = format!("Needs the research {} (at the ", needed.display_name);
        assert!(tooltip.starts_with(&line), "{tooltip}");

        model.view.overclock_ready.push(unit_type);
        derive_card(&model, &[fact(&world, unit)], &mut card);
        let slot = slot_with(&card, CardLabel::Overclock).ok_or("no entry")?;
        assert!(slot.enabled);
        assert_eq!(slot.action, CardAction::Order(UnitOrder::UseStim));
        Ok(())
    }

    #[test]
    fn the_build_page_lists_every_raisable_structure_across_pages() -> TestResult {
        let mut world = flat_world()?;
        let unit = worker(&mut world)?;
        let unit_type = world.entities[&unit].unit_type_id;
        let raisable = model_of(&world, &[])
            .catalog
            .archetype(unit_type)
            .ok_or("no entry")?
            .raises
            .clone();
        assert!(
            raisable.len() > PAGED_ENTRIES,
            "the test needs a list that pages"
        );

        let first = build_page(&world, &[unit], 0);
        let second = build_page(&world, &[unit], 1);
        let shown: Vec<_> = [&first, &second]
            .into_iter()
            .flat_map(|card| card.slots.iter().flatten())
            .filter_map(|slot| match slot.action {
                CardAction::Mode(CommandMode::Place(structure)) => Some(structure),
                _ => None,
            })
            .collect();
        assert_eq!(shown, raisable);

        assert_eq!(
            first.slots[MORE_POSITION].as_ref().ok_or("More")?.action,
            CardAction::NextPage
        );
        assert_eq!(
            first.slots[BACK_POSITION].as_ref().ok_or("Back")?.action,
            CardAction::Back
        );
        assert_eq!(second.slots[MORE_POSITION], None);
        assert_eq!(
            second.slots[BACK_POSITION].as_ref().ok_or("Back")?.action,
            CardAction::Back
        );
        Ok(())
    }

    #[test]
    fn a_page_past_the_end_is_clamped() -> TestResult {
        let mut world = flat_world()?;
        let unit = worker(&mut world)?;
        let card = build_page(&world, &[unit], 200);
        assert_eq!(card.page, CardPage::Build { page: 1 });
        assert!(card.slots.iter().any(Option::is_some));
        Ok(())
    }

    #[test]
    fn a_build_page_with_no_builder_left_falls_back_to_the_root() -> TestResult {
        let mut world = flat_world()?;
        let structure = factory(&mut world, 30)?;
        let card = build_page(&world, &[structure], 0);
        assert_eq!(card.page, CardPage::HOME);
        Ok(())
    }

    #[test]
    fn a_tech_lock_is_shown_disabled_with_what_is_missing() -> TestResult {
        let mut world = flat_world()?;
        let unit = worker(&mut world)?;
        let card = build_page(&world, &[unit], 0);
        let (position, slot) = card
            .slots
            .iter()
            .enumerate()
            .find_map(|(position, slot)| {
                let slot = slot.as_ref()?;
                matches!(
                    slot.lock,
                    Some(CardLock::Option(OptionLock::MissingStructure(_)))
                )
                .then_some((position, slot))
            })
            .ok_or("nothing on the first page is tech locked")?;
        assert!(!slot.enabled);
        let Some(CardLock::Option(OptionLock::MissingStructure(needed))) = slot.lock else {
            return Err("the lock changed".into());
        };
        let name = &world.catalog.get(needed)?.display_name;
        assert_eq!(card.text[position].tooltip, format!("Requires {name}"));
        Ok(())
    }

    #[test]
    fn an_unpresentable_product_is_disabled_and_outranks_a_tech_lock() -> TestResult {
        let mut world = flat_world()?;
        let unit = worker(&mut world)?;
        let raised = world.entities[&unit].unit_type_id;
        let everything = model_of(&world, &[])
            .catalog
            .archetype(raised)
            .ok_or("no entry")?
            .raises
            .clone();
        let mut card = CommandCard {
            page: CardPage::Build { page: 0 },
            ..CommandCard::default()
        };
        derive_card(
            &model_of(&world, &everything),
            &[fact(&world, unit)],
            &mut card,
        );
        for (slot, text) in card.slots.iter().zip(&card.text).take(PAGED_ENTRIES) {
            let slot = slot.as_ref().ok_or("a full page")?;
            assert_eq!(slot.lock, Some(CardLock::NoMedia));
            assert!(!slot.enabled);
            assert_eq!(text.tooltip, NO_MEDIA_TEXT);
        }
        Ok(())
    }

    /// Plan `2026-12-15-swarm-playable` D-6: a product shown with interim placeholder media ends
    /// its tooltip with its placeholder line, after its price; a product without one does not.
    #[test]
    fn a_placeholder_product_ends_its_tooltip_with_its_line() -> TestResult {
        let mut world = flat_world()?;
        let unit = worker(&mut world)?;
        let raised = world.entities[&unit].unit_type_id;
        let mut model = model_of(&world, &[]);
        let first = *model
            .catalog
            .archetype(raised)
            .ok_or("no entry")?
            .raises
            .first()
            .ok_or("a raised structure")?;
        let line = "Interim placeholder media: shows a donor";
        model
            .catalog
            .label_placeholders(|unit_type| (unit_type == first).then(|| line.to_string()));
        let mut card = CommandCard {
            page: CardPage::Build { page: 0 },
            ..CommandCard::default()
        };
        derive_card(&model, &[fact(&world, unit)], &mut card);
        let mut labelled = 0;
        for (slot, text) in card.slots.iter().zip(&card.text) {
            let Some(slot) = slot else {
                continue;
            };
            if slot.label == CardLabel::Unit(first) {
                assert!(text.tooltip.ends_with(line), "{:?}", text.tooltip);
                assert!(text.tooltip.len() > line.len(), "the price comes first");
                labelled += 1;
            } else {
                assert!(!text.tooltip.contains(line), "{:?}", text.tooltip);
            }
        }
        assert_eq!(labelled, 1);
        Ok(())
    }

    #[test]
    fn a_price_is_a_tooltip_and_shortage_is_not_a_lock() -> TestResult {
        let mut world = flat_world()?;
        let structure = factory(&mut world, 30)?;
        world.player_resources[PlayerSlot::ALL[0]].minerals = 0;
        let card = card_for(&world, &[structure]);
        let (position, slot) = card
            .slots
            .iter()
            .enumerate()
            .find_map(|(position, slot)| Some((position, slot.as_ref()?)))
            .ok_or("no entry")?;
        assert!(slot.enabled, "income can change between frames");
        let price = slot.price.ok_or("a train entry has a price")?;
        assert!(card.text[position]
            .tooltip
            .contains(&format!("{} minerals", price.minerals)));
        Ok(())
    }

    /// A model in which one type of structure researches more than a card holds, with that structure
    /// and its upgrades.
    fn wide_researcher() -> Outcome<(SimWorld, HudModel, SelectedFact, Vec<u32>)> {
        let mut world = flat_world()?;
        // One structure that researches everything stands for several that research a part each.
        let researcher = type_where(&world, |a| is_dome(a) && a.trains_units.is_empty())?;
        world.catalog.get_mut(researcher)?.researches_upgrades = world
            .upgrade_catalog
            .upgrades()
            .map(|upgrade| upgrade.slug.clone())
            .collect();
        let mut model = model_of(&world, &[]);
        let upgrades: Vec<u32> = (1_u32..)
            .take(COMMAND_CARD_SLOTS + 2)
            .inspect(|upgrade| {
                assert!(model.catalog.upgrade(*upgrade).is_some());
            })
            .collect();
        model.view.options = upgrades
            .iter()
            .map(|upgrade| CommandOptionView {
                subject: CommandSubject::Research(*upgrade),
                lock: None,
                minerals: 1,
                gas: 1,
                supply: Supply::ZERO,
                count: 1,
            })
            .collect();
        let structure = SelectedFact {
            id: EntityId(1),
            unit_type: researcher,
            foundation: false,
            build_progress: 0.0,
            paused: false,
            stance_cannot_move: false,
        };
        Ok((world, model, structure, upgrades))
    }

    #[test]
    fn a_selection_too_wide_for_one_card_pages_instead_of_dropping_entries() -> TestResult {
        let (_, model, structure, upgrades) = wide_researcher()?;
        let mut seen = Vec::new();
        let mut card = CommandCard::default();
        loop {
            derive_card(&model, &[structure], &mut card);
            seen.extend(
                card.slots
                    .iter()
                    .flatten()
                    .filter_map(|slot| match slot.action {
                        CardAction::Research(upgrade) => Some(upgrade),
                        _ => None,
                    }),
            );
            if card.slots[MORE_POSITION].is_none() {
                break;
            }
            card.page = card.page.next();
        }
        assert_eq!(seen, upgrades);
        assert_eq!(
            card.slots[BACK_POSITION].as_ref().ok_or("Back")?.action,
            CardAction::Back
        );
        Ok(())
    }

    /// Losing the type whose entries fill the second page empties that page and leaves it open, so
    /// that no command of the first one comes under its keys; the first page keeps its places.
    #[test]
    fn a_page_whose_type_died_out_stays_open_and_empty() -> TestResult {
        let (mut world, model, mut structure, _) = wide_researcher()?;
        let unit = worker(&mut world)?;
        let survivor = [fact(&world, unit)];
        structure.id = EntityId(unit.0 + 1);
        let both = [survivor[0], structure];
        let mut card = CommandCard::default();
        derive_card(&model, &both, &mut card);
        let attack = place_of(&card, |label| *label == CardLabel::Attack).ok_or("no Attack")?;
        assert!(card.slots[MORE_POSITION].is_some());
        card.page = card.page.next();
        derive_card(&model, &both, &mut card);

        derive_card(&model, &survivor, &mut card);

        assert_eq!(card.page, CardPage::Root { page: 1 });
        let shown: Vec<_> = card.slots.iter().flatten().map(|slot| slot.label).collect();
        assert_eq!(shown, [CardLabel::Back]);
        card.page = card.page.previous();
        derive_card(&model, &survivor, &mut card);
        let left = place_of(&card, |label| *label == CardLabel::Attack);
        assert_eq!(left, Some(attack));
        assert_eq!(card.slots[MORE_POSITION], None, "nothing is left behind it");
        Ok(())
    }

    #[test]
    fn back_walks_pages_and_stops_at_home() {
        let page = CardPage::Build { page: 1 };
        assert_eq!(page.previous(), CardPage::Build { page: 0 });
        assert_eq!(page.previous().previous(), CardPage::HOME);
        assert_eq!(CardPage::HOME.previous(), CardPage::HOME);
        assert_eq!(
            CardPage::Root { page: 2 }.previous(),
            CardPage::Root { page: 1 }
        );
    }

    #[test]
    fn a_warm_card_rewrites_no_text_when_nothing_changed() -> TestResult {
        let mut world = flat_world()?;
        let unit = worker(&mut world)?;
        let model = model_of(&world, &[]);
        let facts = [fact(&world, unit)];
        let mut card = CommandCard::default();
        derive_card(&model, &facts, &mut card);
        let pointer = card.text[0].caption.as_ptr();
        card.text[0].caption.push('!');

        derive_card(&model, &facts, &mut card);

        assert_eq!(card.text[0].caption.as_ptr(), pointer);
        assert!(
            card.text[0].caption.ends_with('!'),
            "an unchanged slot keeps its text"
        );
        Ok(())
    }
    // --- Mode entries (plan `2026-11-09-client-mode-commands` D-8) ------------------------------

    /// A unit of `ME` whose archetype holds a mode command that needs no research (the Burrow
    /// research gates the Swarm burrows, plan `2026-12-08-zerg-burrow` D-6) and is armed by
    /// default exactly when `armed`; an unarmed one is armed in one of its modes (the Lurker
    /// analogue, not an unarmed detector's stance); found by capability.
    fn mode_unit(world: &mut SimWorld, armed: bool) -> Outcome<EntityId> {
        let research = world.upgrade_catalog.clone();
        unit_where(world, |a| {
            let switches = || {
                a.abilities.iter().filter(|ability| {
                    crate::battle_pipeline::commands::mode_of_ability(a, ability).is_some()
                })
            };
            crate::battle_pipeline::commands::is_armed(a) == armed
                && (armed || a.modes.iter().any(|mode| a.stance_armed(Some(mode))))
                && switches().next().is_some()
                && switches().all(|ability| !research.unlocks_ability(&a.slug, &ability.name))
        })
    }

    /// The mode command of `unit`'s archetype.
    fn command_of(model: &HudModel, world: &SimWorld, unit: EntityId) -> Outcome<ModeCommand> {
        Ok(*model
            .catalog
            .archetype(world.entities[&unit].unit_type_id)
            .and_then(|archetype| archetype.modes.first())
            .ok_or("a mode command")?)
    }

    /// Switches `unit` with its ability 0 (the shipped mode units' only ability) and steps until
    /// the channel ends.
    fn switch(world: &mut SimWorld, unit: EntityId) {
        let direction = if world.entities[&unit].active_mode.is_some() {
            sim_types::ModeDirection::Leave
        } else {
            sim_types::ModeDirection::Enter
        };
        assert!(world.switch_mode(unit, 0, direction, None));
        while world.entities[&unit].channeling_remaining_ticks > 0 {
            let tick = world.current_tick;
            world.step(&sim_types::TickBundle {
                tick: Tick(tick),
                commands: Vec::new(),
                state_checksum: None,
            });
        }
    }

    fn mode_label(mode: ModeId, direction: ModeDirection) -> CardLabel {
        CardLabel::Mode { mode, direction }
    }

    #[test]
    fn a_tank_shows_siege_mode_after_attack_then_tank_mode_on_the_next_key() -> TestResult {
        let mut world = flat_world()?;
        let tank = mode_unit(&mut world, true)?;
        let model = model_of(&world, &[]);
        let mode = command_of(&model, &world, tank)?.mode;
        let card = card_for(&world, &[tank]);
        assert_eq!(
            labels(&card),
            [CardLabel::Attack, mode_label(mode, ModeDirection::Enter)]
        );
        let enter = card.slots[1].as_ref().ok_or("slot")?;
        assert_eq!(enter.key, COMMAND_CARD_KEYS[1]);
        assert_eq!(
            enter.action,
            CardAction::SwitchMode {
                mode,
                direction: ModeDirection::Enter
            }
        );
        let ability = world
            .catalog
            .get(world.entities[&tank].unit_type_id)?
            .abilities[0]
            .clone();
        assert!(card.text[1].caption.ends_with(ability.name.as_str()));

        switch(&mut world, tank);
        let card = card_for(&world, &[tank]);
        assert_eq!(
            labels(&card),
            [CardLabel::Attack, mode_label(mode, ModeDirection::Leave)]
        );
        assert_eq!(
            card.slots[2].as_ref().ok_or("slot")?.key,
            COMMAND_CARD_KEYS[2]
        );
        let leave = ability.leave_name.ok_or("a leave name")?;
        assert!(
            card.text[2].caption.ends_with(leave.as_str()),
            "labels from data"
        );
        Ok(())
    }

    #[test]
    fn a_mixed_selection_shows_both_directions_in_order() -> TestResult {
        let mut world = flat_world()?;
        let sieged = mode_unit(&mut world, true)?;
        let fresh = mode_unit(&mut world, true)?;
        switch(&mut world, sieged);
        let mode = command_of(&model_of(&world, &[]), &world, sieged)?.mode;
        let card = card_for(&world, &[sieged, fresh]);
        assert_eq!(
            labels(&card),
            [
                CardLabel::Attack,
                mode_label(mode, ModeDirection::Enter),
                mode_label(mode, ModeDirection::Leave)
            ]
        );
        assert_eq!(
            card.slots[2].as_ref().ok_or("slot")?.key,
            COMMAND_CARD_KEYS[2]
        );
        Ok(())
    }

    /// Plan `2026-11-24-attack-orders` D-4 (B-174): the unit armed only in its mode authors
    /// Attack in its default stance (5.0.14's unburrowed Lurker carries `attack`), so it shows
    /// Attack first in both stances, then its switch.
    #[test]
    fn a_unit_armed_only_in_its_mode_shows_attack_in_both_stances() -> TestResult {
        let mut world = flat_world()?;
        let lurker = mode_unit(&mut world, false)?;
        let mode = command_of(&model_of(&world, &[]), &world, lurker)?.mode;
        let card = card_for(&world, &[lurker]);
        assert_eq!(
            labels(&card),
            [CardLabel::Attack, mode_label(mode, ModeDirection::Enter)]
        );
        assert_eq!(
            card.slots[0].as_ref().ok_or("slot")?.key,
            COMMAND_CARD_KEYS[0]
        );
        switch(&mut world, lurker);
        let card = card_for(&world, &[lurker]);
        assert_eq!(
            labels(&card),
            [CardLabel::Attack, mode_label(mode, ModeDirection::Leave)]
        );
        Ok(())
    }

    #[test]
    fn a_switching_unit_shows_its_entry_locked_as_transforming() -> TestResult {
        let mut world = flat_world()?;
        let tank = mode_unit(&mut world, true)?;
        assert!(world.switch_mode(tank, 0, sim_types::ModeDirection::Enter, None));
        let model = model_of(&world, &[]);
        let mode = command_of(&model, &world, tank)?.mode;
        let mut card = CommandCard::default();
        derive_card(&model, &[fact(&world, tank)], &mut card);
        let slot = slot_with(&card, mode_label(mode, ModeDirection::Leave)).ok_or("entry")?;
        assert!(
            !slot.enabled,
            "the settled direction, locked while it switches"
        );
        assert_eq!(slot.lock, Some(CardLock::Transforming));
        assert_eq!(card.text[2].tooltip, TRANSFORMING_TEXT);

        // One unlocked contributor that is not switching unlocks the entry.
        let other = mode_unit(&mut world, true)?;
        switch(&mut world, other);
        let model = model_of(&world, &[]);
        derive_card(
            &model,
            &[fact(&world, tank), fact(&world, other)],
            &mut card,
        );
        let slot = slot_with(&card, mode_label(mode, ModeDirection::Leave)).ok_or("entry")?;
        assert!(slot.enabled);
        Ok(())
    }

    #[test]
    fn a_mode_ability_needing_research_is_locked_and_names_the_upgrade() -> TestResult {
        let mut world = flat_world()?;
        let tank = mode_unit(&mut world, true)?;
        let mut model = model_of(&world, &[]);
        let command = command_of(&model, &world, tank)?;
        model.view.ability_locks.push(sim_types::AbilityLockView {
            unit_type: world.entities[&tank].unit_type_id,
            ability_index: command.ability_index,
        });
        let mut card = CommandCard::default();
        derive_card(&model, &[fact(&world, tank)], &mut card);
        let slot =
            slot_with(&card, mode_label(command.mode, ModeDirection::Enter)).ok_or("entry")?;
        assert_eq!(slot.lock, Some(CardLock::NeedsResearch(command.unlock)));
        assert!(!slot.enabled);
        Ok(())
    }

    #[test]
    fn a_closed_match_shows_no_mode_entry() -> TestResult {
        let mut world = flat_world()?;
        let tank = mode_unit(&mut world, true)?;
        world.match_state.result = MatchResult::Draw { tick: Tick(1) };
        let card = card_for(&world, &[tank]);
        assert!(card.slots.iter().all(Option::is_none));
        Ok(())
    }

    #[test]
    fn a_warm_card_with_mode_entries_allocates_no_new_text() -> TestResult {
        let mut world = flat_world()?;
        let tank = mode_unit(&mut world, true)?;
        let model = model_of(&world, &[]);
        let facts = [fact(&world, tank)];
        let mut card = CommandCard::default();
        derive_card(&model, &facts, &mut card);
        let pointer = card.text[1].caption.as_ptr();
        derive_card(&model, &facts, &mut card);
        assert_eq!(card.text[1].caption.as_ptr(), pointer);
        Ok(())
    }

    // --- Stop and Hold by stance (plan `2026-11-23-anchored-commands` D-4) -----------------------

    /// A unit of `ME` whose archetype anchors in a mode that accepts Stop and accepts Hold
    /// Position exactly when `hold`; found by the mode's data, never by name.
    fn anchoring_unit(world: &mut SimWorld, hold: bool) -> Outcome<EntityId> {
        unit_where(world, |a| {
            a.abilities.iter().any(|ability| {
                crate::battle_pipeline::commands::mode_of_ability(a, ability)
                    .and_then(|mode| a.get_mode(mode))
                    .is_some_and(|mode| {
                        mode.is_immobile && mode.orders.stop && mode.orders.hold_position == hold
                    })
            })
        })
    }

    /// Whether the card shows Stop and whether it shows Hold.
    fn fixed_shown(card: &CommandCard) -> (bool, bool) {
        (card.fixed[0].is_some(), card.fixed[1].is_some())
    }

    /// C-2 of plan `2026-12-08-liberator-defender-viking-landing`: a unit holding a zoned mode
    /// shows its enter entry as a targeted entry (the zone command mode, which aims a point);
    /// defending, it shows the leave entry, sent at once, with Stop, Attack and no Hold Position.
    #[test]
    fn a_zoned_mode_is_entered_by_aiming_and_left_at_once() -> TestResult {
        let mut world = flat_world()?;
        let defender = unit_where(&mut world, |a| a.modes.iter().any(|m| m.zone.is_some()))?;
        let model = model_of(&world, &[]);
        let command = command_of(&model, &world, defender)?;
        let key = command.zone.ok_or("a zone key")?;
        let card = card_for(&world, &[defender]);
        let enter =
            slot_with(&card, mode_label(command.mode, ModeDirection::Enter)).ok_or("enter")?;
        assert_eq!(
            enter.action,
            CardAction::Mode(CommandMode::ZoneAtPoint(key))
        );
        let point = world.entities[&defender].position;
        assert!(world.switch_mode(
            defender,
            command.ability_index,
            sim_types::ModeDirection::Enter,
            Some(point)
        ));
        while world.entities[&defender].channeling_remaining_ticks > 0 {
            let tick = world.current_tick;
            world.step(&sim_types::TickBundle {
                tick: Tick(tick),
                commands: Vec::new(),
                state_checksum: None,
            });
        }
        let card = card_for(&world, &[defender]);
        let leave =
            slot_with(&card, mode_label(command.mode, ModeDirection::Leave)).ok_or("leave")?;
        assert_eq!(
            leave.action,
            CardAction::SwitchMode {
                mode: command.mode,
                direction: ModeDirection::Leave
            }
        );
        assert!(slot_with(&card, mode_label(command.mode, ModeDirection::Enter)).is_none());
        assert!(slot_with(&card, CardLabel::Attack).is_some(), "Attack");
        assert_eq!(fixed_shown(&card), (true, false), "Stop and no Hold");
        Ok(())
    }

    /// C-1 of plan `2026-12-08-liberator-defender-viking-landing`: a unit whose mode lands shows
    /// its enter entry in the air ("Assault Mode", sent at once with no aim); landed, the leave
    /// entry ("Fighter Mode") with Attack, Stop and Hold Position (Move and Patrol are the
    /// card's implicit orders).
    #[test]
    fn a_landing_mode_shows_assault_in_the_air_and_fighter_on_the_ground() -> TestResult {
        let mut world = flat_world()?;
        // A flyer's landing leads into a locomotion; a burrow's placement is not a landing, even
        // where the burrowed stance moves (the Roach and Infestor analogues).
        let viking = unit_where(&mut world, |a| {
            a.modes
                .iter()
                .any(|m| m.landing.is_some() && m.locomotion.is_some() && !m.burrowed)
        })?;
        let model = model_of(&world, &[]);
        let command = command_of(&model, &world, viking)?;
        assert!(command.zone.is_none(), "no aim");
        let ability = world
            .catalog
            .get(world.entities[&viking].unit_type_id)?
            .abilities[usize::from(command.ability_index)]
        .clone();
        let card = card_for(&world, &[viking]);
        let enter =
            slot_with(&card, mode_label(command.mode, ModeDirection::Enter)).ok_or("enter")?;
        assert_eq!(
            enter.action,
            CardAction::SwitchMode {
                mode: command.mode,
                direction: ModeDirection::Enter
            }
        );
        assert!(slot_with(&card, mode_label(command.mode, ModeDirection::Leave)).is_none());
        assert!(slot_with(&card, CardLabel::Attack).is_some(), "air Attack");
        assert!(card
            .text
            .iter()
            .any(|text| text.caption.ends_with(ability.name.as_str())));
        switch(&mut world, viking);
        assert!(world.entities[&viking].active_mode.is_some(), "landed");
        let card = card_for(&world, &[viking]);
        let leave =
            slot_with(&card, mode_label(command.mode, ModeDirection::Leave)).ok_or("leave")?;
        assert_eq!(
            leave.action,
            CardAction::SwitchMode {
                mode: command.mode,
                direction: ModeDirection::Leave
            }
        );
        assert!(slot_with(&card, mode_label(command.mode, ModeDirection::Enter)).is_none());
        assert!(
            slot_with(&card, CardLabel::Attack).is_some(),
            "landed Attack"
        );
        assert_eq!(fixed_shown(&card), (true, true), "Stop and Hold Position");
        let leave_name = ability.leave_name.ok_or("a leave name")?;
        assert!(card
            .text
            .iter()
            .any(|text| text.caption.ends_with(leave_name.as_str())));
        Ok(())
    }

    /// Plan `2026-12-09-permanent-cloak-and-thor-modes` §10 (WP5), the Thor analogue's switch:
    /// a mobile, channelled, non-zoned, non-landing mode that replaces the air weapon shows its
    /// enter entry sent at once with the ability's name, and in the stance the leave entry with
    /// its `leave_name`; Attack, Stop and Hold Position show in both stances. Found by the mode's
    /// data, never by name.
    #[test]
    fn a_payload_stance_switch_shows_enter_then_leave_with_attack_in_both() -> TestResult {
        let mut world = flat_world()?;
        let walker = unit_where(&mut world, |a| {
            a.modes.iter().any(|m| {
                matches!(m.air_weapon_override, Some(Some(_)))
                    && m.zone.is_none()
                    && m.landing.is_none()
                    && !m.is_immobile
            })
        })?;
        let model = model_of(&world, &[]);
        let command = command_of(&model, &world, walker)?;
        assert!(command.zone.is_none(), "no aim");
        let ability = world
            .catalog
            .get(world.entities[&walker].unit_type_id)?
            .abilities[usize::from(command.ability_index)]
        .clone();
        let card = card_for(&world, &[walker]);
        let enter =
            slot_with(&card, mode_label(command.mode, ModeDirection::Enter)).ok_or("enter")?;
        assert_eq!(
            enter.action,
            CardAction::SwitchMode {
                mode: command.mode,
                direction: ModeDirection::Enter
            }
        );
        assert!(slot_with(&card, mode_label(command.mode, ModeDirection::Leave)).is_none());
        assert!(slot_with(&card, CardLabel::Attack).is_some(), "Attack");
        assert_eq!(fixed_shown(&card), (true, true), "Stop and Hold Position");
        assert!(card
            .text
            .iter()
            .any(|text| text.caption.ends_with(ability.name.as_str())));

        switch(&mut world, walker);
        assert!(
            world.entities[&walker].active_mode.is_some(),
            "in the stance"
        );
        assert!(!world.entities[&walker].is_immobile, "mobile in the stance");
        let card = card_for(&world, &[walker]);
        let leave =
            slot_with(&card, mode_label(command.mode, ModeDirection::Leave)).ok_or("leave")?;
        assert_eq!(
            leave.action,
            CardAction::SwitchMode {
                mode: command.mode,
                direction: ModeDirection::Leave
            }
        );
        assert!(slot_with(&card, mode_label(command.mode, ModeDirection::Enter)).is_none());
        assert!(
            slot_with(&card, CardLabel::Attack).is_some(),
            "Attack in the stance"
        );
        assert_eq!(fixed_shown(&card), (true, true), "Stop and Hold Position");
        let leave_name = ability.leave_name.ok_or("a leave name")?;
        assert!(card
            .text
            .iter()
            .any(|text| text.caption.ends_with(leave_name.as_str())));
        Ok(())
    }

    /// Plan `2026-12-09-permanent-cloak-and-thor-modes` §10 (WP5), the Observer analogue's switch:
    /// an unarmed mobile detector shows Scan Move first and its enter entry, sent at once; in its
    /// anchored detection stance (`attack: None`) it shows the leave entry with its `leave_name`,
    /// no A command, and Stop and Hold Position. Found by the mode's data, never by name.
    #[test]
    fn a_detection_stance_switch_shows_enter_then_leave_with_no_a_command() -> TestResult {
        let mut world = flat_world()?;
        let orb = unit_where(&mut world, |a| {
            a.modes
                .iter()
                .any(|m| m.detection_radius_override.is_some())
        })?;
        let model = model_of(&world, &[]);
        let command = command_of(&model, &world, orb)?;
        assert!(command.zone.is_none(), "no aim");
        let ability = world
            .catalog
            .get(world.entities[&orb].unit_type_id)?
            .abilities[usize::from(command.ability_index)]
        .clone();
        let card = card_for(&world, &[orb]);
        assert_eq!(
            labels(&card),
            [
                CardLabel::ScanMove,
                mode_label(command.mode, ModeDirection::Enter)
            ]
        );
        let enter =
            slot_with(&card, mode_label(command.mode, ModeDirection::Enter)).ok_or("enter")?;
        assert_eq!(
            enter.action,
            CardAction::SwitchMode {
                mode: command.mode,
                direction: ModeDirection::Enter
            }
        );
        assert!(card
            .text
            .iter()
            .any(|text| text.caption.ends_with(ability.name.as_str())));

        switch(&mut world, orb);
        assert!(world.entities[&orb].is_immobile, "anchored in the stance");
        let card = card_for(&world, &[orb]);
        assert_eq!(
            labels(&card),
            [mode_label(command.mode, ModeDirection::Leave)]
        );
        let leave =
            slot_with(&card, mode_label(command.mode, ModeDirection::Leave)).ok_or("leave")?;
        assert_eq!(
            leave.action,
            CardAction::SwitchMode {
                mode: command.mode,
                direction: ModeDirection::Leave
            }
        );
        assert!(!shows_attack(&card));
        assert_eq!(fixed_shown(&card), (true, true), "Stop and Hold Position");
        let leave_name = ability.leave_name.ok_or("a leave name")?;
        assert!(card
            .text
            .iter()
            .any(|text| text.caption.ends_with(leave_name.as_str())));
        Ok(())
    }

    #[test]
    fn a_sieged_tank_shows_stop_and_no_hold() -> TestResult {
        let mut world = flat_world()?;
        let tank = anchoring_unit(&mut world, false)?;
        assert_eq!(fixed_shown(&card_for(&world, &[tank])), (true, true));
        switch(&mut world, tank);
        let card = card_for(&world, &[tank]);
        assert_eq!(fixed_shown(&card), (true, false));
        assert_eq!(card.fixed[0].as_ref().ok_or("Stop")?.key, STOP_KEY);
        assert!(card.fixed_text[1].caption.is_empty(), "an empty slot");
        Ok(())
    }

    #[test]
    fn a_burrowed_unit_whose_stance_keeps_hold_shows_both() -> TestResult {
        let mut world = flat_world()?;
        let lurker = anchoring_unit(&mut world, true)?;
        switch(&mut world, lurker);
        assert!(world.entities[&lurker].is_immobile);
        assert_eq!(fixed_shown(&card_for(&world, &[lurker])), (true, true));
        Ok(())
    }

    #[test]
    fn a_sieging_tank_answers_for_the_stance_it_settles_in() -> TestResult {
        let mut world = flat_world()?;
        let tank = anchoring_unit(&mut world, false)?;
        assert!(world.switch_mode(tank, 0, sim_types::ModeDirection::Enter, None));
        assert!(world.entities[&tank].channeling_remaining_ticks > 0);
        assert_eq!(fixed_shown(&card_for(&world, &[tank])), (true, false));
        Ok(())
    }

    #[test]
    fn an_unsieging_tank_shows_both() -> TestResult {
        let mut world = flat_world()?;
        let tank = anchoring_unit(&mut world, false)?;
        switch(&mut world, tank);
        assert!(world.switch_mode(tank, 0, sim_types::ModeDirection::Leave, None));
        assert!(
            world.entities[&tank].is_immobile,
            "anchored while it leaves"
        );
        assert_eq!(fixed_shown(&card_for(&world, &[tank])), (true, true));
        Ok(())
    }

    #[test]
    fn a_sieged_tank_with_a_worker_shows_both() -> TestResult {
        let mut world = flat_world()?;
        let tank = anchoring_unit(&mut world, false)?;
        let unit = worker(&mut world)?;
        switch(&mut world, tank);
        assert_eq!(fixed_shown(&card_for(&world, &[tank, unit])), (true, true));
        assert_eq!(fixed_shown(&card_for(&world, &[unit, tank])), (true, true));
        Ok(())
    }

    #[test]
    fn a_structure_shows_neither_stop_nor_hold() -> TestResult {
        let mut world = flat_world()?;
        let structure = factory(&mut world, 30)?;
        assert_eq!(fixed_shown(&card_for(&world, &[structure])), (false, false));
        Ok(())
    }

    /// A completed armed structure of `ME` at cells (`corner`, `corner`), found by capability.
    fn armed_structure(world: &mut SimWorld, corner: u32) -> Outcome<EntityId> {
        let unit_type = type_where(world, |a| {
            is_dome(a) && crate::battle_pipeline::commands::is_armed(a)
        })?;
        Ok(world.spawn_structure(unit_type, ME, corner, corner)?)
    }

    /// Plan `2026-11-23-stance-checked-orders` D-2 (B-171): an armed structure takes Stop, as
    /// 5.0.14's armed structures carry `stop`, and no Hold Position, since none has `move`.
    #[test]
    fn an_armed_structure_shows_stop_and_no_hold() -> TestResult {
        let mut world = flat_world()?;
        let structure = armed_structure(&mut world, 30)?;
        let card = card_for(&world, &[structure]);
        assert_eq!(fixed_shown(&card), (true, false));
        assert_eq!(card.fixed[0].as_ref().ok_or("Stop")?.key, STOP_KEY);
        Ok(())
    }

    // --- Attack by stance (plan `2026-11-23-stance-checked-orders` D-4, B-173) ----------------

    /// Whether the card shows the Attack entry.
    fn shows_attack(card: &CommandCard) -> bool {
        labels(card).contains(&CardLabel::Attack)
    }

    #[test]
    fn a_sieged_tank_shows_attack() -> TestResult {
        let mut world = flat_world()?;
        let tank = anchoring_unit(&mut world, false)?;
        switch(&mut world, tank);
        assert!(world.entities[&tank].is_immobile);
        let card = card_for(&world, &[tank]);
        assert_eq!(labels(&card).first(), Some(&CardLabel::Attack));
        Ok(())
    }

    /// Plan `2026-11-24-attack-orders` D-4 (B-174): the unit armed only when burrowed shows
    /// Attack in every stance it settles in, since its default stance authors Attack (5.0.14's
    /// unburrowed and unburrowing Lurker carry `attack`).
    #[test]
    fn a_burrowed_unit_armed_only_when_burrowed_shows_attack_in_every_stance() -> TestResult {
        let mut world = flat_world()?;
        let lurker = mode_unit(&mut world, false)?;
        assert!(
            shows_attack(&card_for(&world, &[lurker])),
            "unburrowed: Attack without a weapon"
        );
        assert!(world.switch_mode(lurker, 0, sim_types::ModeDirection::Enter, None));
        assert!(
            shows_attack(&card_for(&world, &[lurker])),
            "burrowing: armed in the stance it settles in"
        );
        while world.entities[&lurker].channeling_remaining_ticks > 0 {
            let tick = world.current_tick;
            world.step(&sim_types::TickBundle {
                tick: Tick(tick),
                commands: Vec::new(),
                state_checksum: None,
            });
        }
        assert!(world.entities[&lurker].active_mode.is_some());
        assert!(shows_attack(&card_for(&world, &[lurker])), "burrowed");
        assert!(world.switch_mode(lurker, 0, sim_types::ModeDirection::Leave, None));
        assert!(world.entities[&lurker].channeling_remaining_ticks > 0);
        assert!(
            shows_attack(&card_for(&world, &[lurker])),
            "unburrowing: Attack in the stance it settles in"
        );
        Ok(())
    }

    // --- The A command by stance (plan `2026-11-24-attack-orders` D-4, B-174, B-186) --------

    /// A unit of `ME` that is mobile, unarmed and has Scan Move in its default stance (the
    /// Medivac class); found by capability.
    fn scan_mover(world: &mut SimWorld) -> Outcome<EntityId> {
        unit_where(world, |a| {
            !a.is_immobile_by_default() && a.stance_orders(None).attack == AttackCommand::ScanMove
        })
    }

    #[test]
    fn an_unarmed_mobile_unit_shows_scan_move_first() -> TestResult {
        let mut world = flat_world()?;
        let medivac = scan_mover(&mut world)?;
        let card = card_for(&world, &[medivac]);
        let first = card.slots[0].as_ref().ok_or("slot")?;
        assert_eq!(first.label, CardLabel::ScanMove);
        assert_eq!(first.key, COMMAND_CARD_KEYS[0]);
        assert_eq!(first.action, CardAction::Mode(CommandMode::AttackMove));
        assert!(
            card.text[0].caption.ends_with("Scan Move"),
            "{}",
            card.text[0].caption
        );
        assert!(!shows_attack(&card));
        Ok(())
    }

    #[test]
    fn a_selection_with_any_attack_member_shows_attack_and_no_scan_move() -> TestResult {
        let mut world = flat_world()?;
        let medivac = scan_mover(&mut world)?;
        let lurker = mode_unit(&mut world, false)?;
        let marine = unit_where(&mut world, |a| {
            crate::battle_pipeline::commands::is_armed(a) && a.modes.is_empty()
        })?;
        for selection in [[medivac, lurker], [medivac, marine]] {
            let shown = labels(&card_for(&world, &selection));
            assert_eq!(shown.first(), Some(&CardLabel::Attack), "{selection:?}");
            assert!(!shown.contains(&CardLabel::ScanMove), "{selection:?}");
        }
        Ok(())
    }

    /// B-298: a unit that takes only its morphs (the larva) shows no A slot, Stop or Hold.
    #[test]
    fn a_unit_that_takes_only_its_morphs_shows_no_a_slot_stop_or_hold() -> TestResult {
        let mut world = flat_world()?;
        let kind = type_where(&world, |a| a.capabilities.morph_orders_only)?;
        let unit = world.spawn_unit(kind, ME, SimVec2::from_i32(40, 40))?;
        let card = card_for(&world, &[unit]);
        assert!(
            !labels(&card)
                .iter()
                .any(|label| matches!(label, CardLabel::Attack | CardLabel::ScanMove)),
            "{:?}",
            labels(&card)
        );
        assert!(card.fixed.iter().all(Option::is_none));
        Ok(())
    }

    /// R-2: every unarmed mobile archetype gains the A slot as its first root entry, on the first
    /// key, and shows it once; its other entries follow in their own order. A unit that takes
    /// only its morphs has none (B-298).
    #[test]
    fn every_unarmed_mobile_unit_has_its_a_slot_first() -> TestResult {
        let mut world = flat_world()?;
        let kinds: Vec<_> = world
            .catalog
            .archetypes()
            .filter(|a| {
                !is_dome(a)
                    && !a.is_immobile_by_default()
                    && !a.stance_armed(None)
                    && !a.capabilities.morph_orders_only
            })
            .map(|a| (a.unit_type_id, a.stance_orders(None).attack))
            .collect();
        assert!(
            kinds.len() >= 8,
            "{} unarmed mobile archetypes",
            kinds.len()
        );
        for (index, (kind, attack)) in kinds.into_iter().enumerate() {
            let at = SimVec2::new(
                SimScalar::from_i32(6 + 4 * i32::try_from(index)?),
                SimScalar::from_i32(40),
            );
            let unit = world.spawn_unit(kind, ME, at)?;
            let card = card_for(&world, &[unit]);
            let expected = match attack {
                AttackCommand::Attack => CardLabel::Attack,
                AttackCommand::ScanMove => CardLabel::ScanMove,
                AttackCommand::None => return Err("an unarmed walker has an A command".into()),
            };
            let shown = labels(&card);
            assert_eq!(shown.first(), Some(&expected), "{kind:?}");
            assert_eq!(
                card.slots[0].as_ref().ok_or("slot")?.key,
                COMMAND_CARD_KEYS[0]
            );
            assert!(
                !shown[1..]
                    .iter()
                    .any(|label| matches!(label, CardLabel::Attack | CardLabel::ScanMove)),
                "{kind:?}: {shown:?}"
            );
        }
        Ok(())
    }

    /// P-12: a warm card of a Medivac-class unit and the unburrowed Lurker analogue rewrites no
    /// text.
    #[test]
    fn a_warm_card_of_a_scan_mover_and_an_unburrowed_lurker_allocates_no_new_text() -> TestResult {
        let mut world = flat_world()?;
        let medivac = scan_mover(&mut world)?;
        let lurker = mode_unit(&mut world, false)?;
        let model = model_of(&world, &[]);
        for facts in [
            vec![fact(&world, medivac)],
            vec![fact(&world, lurker)],
            vec![fact(&world, medivac), fact(&world, lurker)],
        ] {
            let mut card = CommandCard::default();
            derive_card(&model, &facts, &mut card);
            let slots = card.text.each_ref().map(|text| text.caption.as_ptr());
            derive_card(&model, &facts, &mut card);
            assert_eq!(
                card.text.each_ref().map(|text| text.caption.as_ptr()),
                slots
            );
        }
        Ok(())
    }

    #[test]
    fn an_armed_structure_shows_attack_and_an_unarmed_one_does_not() -> TestResult {
        let mut world = flat_world()?;
        let armed = armed_structure(&mut world, 30)?;
        let unarmed = factory(&mut world, 60)?;
        assert!(!crate::battle_pipeline::commands::is_armed(
            world.catalog.get(world.entities[&unarmed].unit_type_id)?
        ));
        assert_eq!(
            labels(&card_for(&world, &[armed])).first(),
            Some(&CardLabel::Attack)
        );
        assert!(!shows_attack(&card_for(&world, &[unarmed])));
        assert!(shows_attack(&card_for(&world, &[unarmed, armed])));
        Ok(())
    }

    /// P-11: a warm card of a selection with an armed structure and anchored units rewrites no
    /// text.
    #[test]
    fn a_warm_card_of_an_armed_structure_and_anchored_units_allocates_no_new_text() -> TestResult {
        let mut world = flat_world()?;
        let structure = armed_structure(&mut world, 30)?;
        let tank = anchoring_unit(&mut world, false)?;
        let lurker = anchoring_unit(&mut world, true)?;
        switch(&mut world, tank);
        switch(&mut world, lurker);
        let model = model_of(&world, &[]);
        let facts = [
            fact(&world, structure),
            fact(&world, tank),
            fact(&world, lurker),
        ];
        let mut card = CommandCard::default();
        derive_card(&model, &facts, &mut card);
        assert!(shows_attack(&card));
        let slots = card.text.each_ref().map(|text| text.caption.as_ptr());
        let fixed = card.fixed_text.each_ref().map(|text| text.caption.as_ptr());
        derive_card(&model, &facts, &mut card);
        assert_eq!(
            card.text.each_ref().map(|text| text.caption.as_ptr()),
            slots
        );
        assert_eq!(
            card.fixed_text.each_ref().map(|text| text.caption.as_ptr()),
            fixed
        );
        Ok(())
    }

    /// P-3, the client half: the HUD catalog reads a stance's orders from the catalog it is
    /// built from, so an edited catalog changes the card without a rebuild.
    #[test]
    fn an_edited_stance_changes_the_fixed_slots() -> TestResult {
        let mut world = flat_world()?;
        let tank = anchoring_unit(&mut world, false)?;
        switch(&mut world, tank);
        let unit_type = world.entities[&tank].unit_type_id;
        let mode = world.entities[&tank]
            .active_mode
            .clone()
            .ok_or("in its mode")?;
        let set = |world: &mut SimWorld, stop, hold_position| -> TestResult {
            let archetype = world.catalog.get_mut(unit_type)?;
            let spec = archetype
                .modes
                .iter_mut()
                .find(|spec| spec.mode_name == mode)
                .ok_or("the mode")?;
            spec.orders = sim_types::StanceOrders {
                stop,
                hold_position,
                ..spec.orders
            };
            Ok(())
        };
        set(&mut world, true, true)?;
        assert_eq!(fixed_shown(&card_for(&world, &[tank])), (true, true));
        set(&mut world, false, false)?;
        assert_eq!(fixed_shown(&card_for(&world, &[tank])), (false, false));
        Ok(())
    }

    #[test]
    fn a_warm_card_of_an_anchored_selection_allocates_no_new_text() -> TestResult {
        let mut world = flat_world()?;
        let tank = anchoring_unit(&mut world, false)?;
        let lurker = anchoring_unit(&mut world, true)?;
        switch(&mut world, tank);
        switch(&mut world, lurker);
        let model = model_of(&world, &[]);
        let facts = [fact(&world, tank), fact(&world, lurker)];
        let mut card = CommandCard::default();
        derive_card(&model, &facts, &mut card);
        assert_eq!(fixed_shown(&card), (true, true));
        let pointers = card.fixed_text.each_ref().map(|text| text.caption.as_ptr());
        derive_card(&model, &facts, &mut card);
        assert_eq!(
            card.fixed_text.each_ref().map(|text| text.caption.as_ptr()),
            pointers
        );
        Ok(())
    }

    // Plan `2026-12-01-death-spawns-and-hangar-commands` §6.5: the hangar's entries.

    /// A hangar unit of `ME` (the shipped one, found by property) at `x`, and its member's cost.
    fn hangar_unit(world: &mut SimWorld, x: i32) -> Outcome<(EntityId, UnitTypeId, u32)> {
        let host = type_where(world, |a| a.capabilities.hangar.is_some())?;
        let member = world
            .catalog
            .get(host)?
            .capabilities
            .hangar
            .ok_or("a hangar")?
            .member;
        let cost = world.catalog.get(member)?.mineral_cost;
        let at = SimVec2::new(SimScalar::from_i32(x), SimScalar::from_i32(40));
        Ok((world.spawn_unit(host, ME, at)?, member, cost))
    }

    /// Steps `world` one tick with `orders` of `ME`.
    fn order(world: &mut SimWorld, orders: Vec<(Vec<EntityId>, UnitOrder)>) {
        let commands = orders
            .into_iter()
            .map(|(entities, order)| sim_types::PlayerCommand {
                player_id: ME,
                entities,
                order,
                queue: false,
            })
            .collect();
        let tick = world.current_tick;
        world.step(&sim_types::TickBundle {
            tick: Tick(tick),
            commands,
            state_checksum: None,
        });
    }

    fn fund(world: &mut SimWorld, minerals: u32) -> TestResult {
        world.player_resources[ME.slot().ok_or("slot")?].minerals = minerals;
        Ok(())
    }

    /// Plan `2026-12-15-hellbat-archon-battlecruiser` §10: a selection with two units that merge
    /// shows Merge as the instant pairing order; one such unit shows it as the targeted merge's
    /// mode; a unit that does not merge shows no Merge. The units are found by their catalog
    /// merge, not by name.
    #[test]
    fn units_that_merge_offer_merge_alone_targeted_and_together_paired() -> TestResult {
        let mut world = flat_world()?;
        let first = unit_where(&mut world, |a| a.capabilities.merge.is_some())?;
        let second = unit_where(&mut world, |a| a.capabilities.merge.is_some())?;
        let other = worker(&mut world)?;
        let alone = card_for(&world, &[first]);
        let merge = slot_with(&alone, CardLabel::Merge).ok_or("Merge alone")?;
        assert_eq!(merge.action, CardAction::Mode(CommandMode::MergeWith));
        let together = card_for(&world, &[first, second]);
        let merge = slot_with(&together, CardLabel::Merge).ok_or("Merge together")?;
        assert_eq!(
            merge.action,
            CardAction::Order(UnitOrder::Merge { partner: None })
        );
        assert!(!labels(&card_for(&world, &[other])).contains(&CardLabel::Merge));
        Ok(())
    }

    /// Plan `2026-12-08-control-spells` D-10: a unit channelling a cancelable ability shows a
    /// Cancel entry that sends `CancelChannel`, its target does not, and once the order ends the
    /// channel the entry is gone. The caster is found by its catalog channel, not by name.
    #[test]
    fn a_channelling_unit_offers_cancel_until_its_channel_ends() -> TestResult {
        let mut world = flat_world()?;
        let target = worker(&mut world)?;
        let caster = unit_where(&mut world, |a| {
            a.abilities.iter().any(|ability| {
                ability.channel.is_some_and(|channel| channel.cancelable)
                    && ability
                        .target_filter
                        .as_ref()
                        .is_some_and(|filter| filter.alliance != sim_types::FilterAlliance::Enemy)
            })
        })?;
        let index = world
            .catalog
            .get(world.entities[&caster].unit_type_id)?
            .abilities
            .iter()
            .position(|ability| ability.channel.is_some_and(|channel| channel.cancelable))
            .ok_or("a channelled ability")?;
        world.entities.get_mut(&caster).ok_or("caster")?.energy = SimScalar::from_i32(200);
        assert!(
            world.execute_ability(caster, u8::try_from(index)?, None, Some(target)),
            "the channel starts"
        );
        assert!(world.entities[&caster].channel.is_some());
        let card = card_for(&world, &[caster]);
        let cancel = slot_with(&card, CardLabel::CancelChannel).ok_or("cancel")?;
        assert_eq!(cancel.action, CardAction::Order(UnitOrder::CancelChannel));
        assert_eq!(cancel.lock, None);
        assert!(!labels(&card_for(&world, &[target])).contains(&CardLabel::CancelChannel));
        assert!(
            labels(&card_for(&world, &[caster, target])).contains(&CardLabel::CancelChannel),
            "the union of the selection"
        );
        order(&mut world, vec![(vec![caster], UnitOrder::CancelChannel)]);
        assert!(world.entities[&caster].channel.is_none(), "cancelled");
        assert!(!labels(&card_for(&world, &[caster])).contains(&CardLabel::CancelChannel));
        Ok(())
    }

    /// Plan `2026-12-12-sc2-mechanic-gaps` D-11, evidence V-8: a structure with a Salvage and a
    /// unit with an Explode (abilities that are neither effect trees nor mode switches) each show
    /// one cast that acts at once. Found by their effects, never by name.
    #[test]
    fn salvage_and_explode_are_instant_casts() -> TestResult {
        let mut world = flat_world()?;
        let salvager = type_where(&world, |a| {
            is_dome(a)
                && a.abilities.iter().any(|ability| {
                    matches!(ability.effect, sim_types::AbilityEffectSpec::Salvage(_))
                })
        })?;
        let structure = world.spawn_structure(salvager, ME, 30, 30)?;
        let bursting = unit_where(&mut world, |a| {
            a.abilities
                .iter()
                .any(|ability| matches!(ability.effect, sim_types::AbilityEffectSpec::Detonate))
        })?;
        for selected in [structure, bursting] {
            let card = card_for(&world, &[selected]);
            let casts: Vec<_> = card
                .slots
                .iter()
                .flatten()
                .filter(|slot| matches!(slot.label, CardLabel::Cast(_)))
                .map(|slot| (slot.action.clone(), slot.lock))
                .collect();
            let [(CardAction::CastNow(_), None)] = casts.as_slice() else {
                return Err(format!("one free instant cast: {casts:?}").into());
            };
        }
        Ok(())
    }

    /// Plan `2026-12-12-sc2-mechanic-gaps` D-11, V-8: a unit channelling an interruptible mode
    /// switch (a Thor analogue's, interruptible both ways) shows Cancel, which ends the channel;
    /// then the entry is gone.
    #[test]
    fn an_interruptible_mode_channel_offers_cancel() -> TestResult {
        let mut world = flat_world()?;
        let unit = unit_where(&mut world, |a| {
            a.modes
                .iter()
                .any(|mode| mode.interruptible_enter && mode.interruptible_leave)
        })?;
        let arch = world.catalog.get(world.entities[&unit].unit_type_id)?;
        let index = arch
            .abilities
            .iter()
            .position(|ability| {
                matches!(&ability.effect, sim_types::AbilityEffectSpec::SwitchMode { mode_name }
                    if arch.get_mode(mode_name).is_some_and(|mode| mode.interruptible_enter))
            })
            .ok_or("its switch")?;
        assert!(
            world.switch_mode(
                unit,
                u8::try_from(index)?,
                sim_types::ModeDirection::Enter,
                None
            ),
            "the switch starts"
        );
        assert!(world.entities[&unit].channeling_remaining_ticks > 0);
        let card = card_for(&world, &[unit]);
        let cancel = slot_with(&card, CardLabel::CancelChannel).ok_or("cancel")?;
        assert_eq!(cancel.action, CardAction::Order(UnitOrder::CancelChannel));
        order(&mut world, vec![(vec![unit], UnitOrder::CancelChannel)]);
        assert_eq!(
            world.entities[&unit].channeling_remaining_ticks, 0,
            "cancelled"
        );
        assert!(!labels(&card_for(&world, &[unit])).contains(&CardLabel::CancelChannel));
        Ok(())
    }

    /// HC-11: a hangar unit alone shows Attack, Build, Cancel and Auto-build at positions 0 to 3
    /// with the first four keys; Build is priced at the member's cost and named by it; Cancel is
    /// locked until a build is queued; Build is locked when the hangar is full; Auto-build
    /// reads On.
    #[test]
    fn hc11_a_hangar_unit_shows_build_cancel_and_auto_build() -> TestResult {
        let mut world = flat_world()?;
        let (carrier, member, cost) = hangar_unit(&mut world, 30)?;
        let card = card_for(&world, &[carrier]);
        assert_eq!(
            labels(&card),
            [
                CardLabel::Attack,
                CardLabel::HangarBuild(member),
                CardLabel::HangarCancel { requeue: false },
                CardLabel::HangarAutoBuild { on: true },
            ]
        );
        for (slot, key) in card.slots.iter().zip(COMMAND_CARD_KEYS) {
            let Some(slot) = slot else { continue };
            assert_eq!(slot.key, key);
        }
        let build = slot_with(&card, CardLabel::HangarBuild(member)).ok_or("build")?;
        assert_eq!(build.action, CardAction::Order(UnitOrder::HangarBuild));
        assert_eq!(
            build.price,
            Some(CardPrice {
                minerals: cost,
                gas: 0,
                supply: Supply::ZERO
            })
        );
        assert_eq!(build.lock, None);
        assert!(card.text[1].caption.ends_with(&format!(
            "Build {}",
            world.catalog.get(member)?.display_name
        )));
        let cancel =
            slot_with(&card, CardLabel::HangarCancel { requeue: false }).ok_or("cancel")?;
        assert_eq!(cancel.lock, Some(CardLock::NothingQueued));
        assert_eq!(card.text[2].tooltip, NOTHING_QUEUED_TEXT);
        let switch = slot_with(&card, CardLabel::HangarAutoBuild { on: true }).ok_or("switch")?;
        assert_eq!(
            switch.action,
            CardAction::Order(UnitOrder::SetHangarAutoBuild { enabled: false })
        );
        assert!(card.text[3].caption.ends_with("Auto-build: On"));

        // Auto-build fills the hangar: Build is locked, Cancel enabled and warns of the re-queue.
        fund(&mut world, 1000)?;
        order(&mut world, Vec::new());
        let card = card_for(&world, &[carrier]);
        let build = slot_with(&card, CardLabel::HangarBuild(member)).ok_or("build")?;
        assert_eq!(build.lock, Some(CardLock::HangarFull));
        assert_eq!(card.text[1].tooltip, HANGAR_FULL_TEXT);
        let cancel = slot_with(&card, CardLabel::HangarCancel { requeue: true }).ok_or("cancel")?;
        assert_eq!(cancel.lock, None);
        assert_eq!(card.text[2].tooltip, REQUEUE_TEXT);

        // Switched off, the entry reads Off and offers to switch on; Cancel no longer warns.
        order(
            &mut world,
            vec![(
                vec![carrier],
                UnitOrder::SetHangarAutoBuild { enabled: false },
            )],
        );
        let card = card_for(&world, &[carrier]);
        let switch = slot_with(&card, CardLabel::HangarAutoBuild { on: false }).ok_or("off")?;
        assert_eq!(
            switch.action,
            CardAction::Order(UnitOrder::SetHangarAutoBuild { enabled: true })
        );
        assert!(card.text[3].caption.ends_with("Auto-build: Off"));
        assert!(slot_with(&card, CardLabel::HangarCancel { requeue: false }).is_some());
        assert_eq!(card.text[2].tooltip, "");
        Ok(())
    }

    /// Creep plan WP6: a unit with a creep generation switch shows "Generate Creep", locked
    /// with "Requires" and the first required structure until the player has one; with it the
    /// entry turns the switch on, and once on it reads "Stop Creep" and turns it off.
    #[test]
    fn a_creep_generator_shows_its_switch_locked_until_a_required_structure() -> TestResult {
        let mut world = flat_world()?;
        let generator = type_where(&world, |a| a.capabilities.creep_generation.is_some())?;
        let spec = world
            .catalog
            .get(generator)?
            .capabilities
            .creep_generation
            .clone()
            .ok_or("a switch")?;
        let required = world
            .catalog
            .get_by_slug(spec.requires_any_structure.first().ok_or("a requirement")?)
            .ok_or("a structure")?
            .unit_type_id;
        let at = SimVec2::new(SimScalar::from_i32(70), SimScalar::from_i32(70));
        let unit = world.spawn_unit(generator, ME, at)?;
        let card = card_for(&world, &[unit]);
        let entry = slot_with(&card, CardLabel::CreepGeneration { on: false }).ok_or("entry")?;
        assert_eq!(
            entry.action,
            CardAction::Order(UnitOrder::SetCreepGeneration { on: true })
        );
        assert_eq!(
            entry.lock,
            Some(CardLock::Option(OptionLock::MissingStructure(required)))
        );
        let index = place_of(&card, |label| {
            *label == CardLabel::CreepGeneration { on: false }
        })
        .ok_or("position")?;
        assert!(card.text[index].caption.ends_with("Generate Creep"));
        assert_eq!(
            card.text[index].tooltip,
            format!("Requires {}", world.catalog.get(required)?.display_name)
        );

        world.spawn_structure(required, ME, 10, 10)?;
        order(&mut world, Vec::new());
        let card = card_for(&world, &[unit]);
        let entry = slot_with(&card, CardLabel::CreepGeneration { on: false }).ok_or("entry")?;
        assert_eq!(entry.lock, None);
        order(
            &mut world,
            vec![(vec![unit], UnitOrder::SetCreepGeneration { on: true })],
        );
        let card = card_for(&world, &[unit]);
        let entry = slot_with(&card, CardLabel::CreepGeneration { on: true }).ok_or("on")?;
        assert_eq!(
            entry.action,
            CardAction::Order(UnitOrder::SetCreepGeneration { on: false })
        );
        assert_eq!(entry.lock, None);
        let index = place_of(&card, |label| {
            *label == CardLabel::CreepGeneration { on: true }
        })
        .ok_or("position")?;
        assert!(card.text[index].caption.ends_with("Stop Creep"));
        Ok(())
    }

    /// Plan `2026-12-02-creep` WP-T: the Queen analogue shows its Spawn Creep Tumor as a point
    /// cast; the tumor never shows its automatic burrow, shows its own spawn only once burrowed,
    /// and none once its one charge is spent.
    #[test]
    fn spawn_creep_tumor_shows_on_the_queen_and_on_a_burrowed_unspent_tumor() -> TestResult {
        let mut world = flat_world()?;
        let places = |ability: &sim_types::AbilitySpec| {
            matches!(
                ability.effect,
                sim_types::AbilityEffectSpec::PlaceStructure(_)
            )
        };
        let queen = unit_where(&mut world, |a| a.abilities.iter().any(places))?;
        let tumor_type = type_where(&world, |a| a.placed_by_ability)?;
        let tumor = world.spawn_structure(tumor_type, ME, 40, 40)?;
        let casts = |card: &CommandCard| {
            card.slots
                .iter()
                .flatten()
                .filter(|slot| matches!(slot.label, CardLabel::Cast(_)))
                .map(|slot| (slot.action.clone(), slot.lock))
                .collect::<Vec<_>>()
        };
        let modes = |card: &CommandCard| {
            labels(card)
                .into_iter()
                .filter(|label| matches!(label, CardLabel::Mode { .. }))
                .count()
        };

        // The Queen analogue's one point cast; its other casts (the inject on a unit, plan
        // `2026-12-02-morphs-larva-warpin-power` WP7) target units.
        let card = card_for(&world, &[queen]);
        let point_casts: Vec<_> = casts(&card)
            .into_iter()
            .filter(|(action, _)| matches!(action, CardAction::Mode(CommandMode::CastAtPoint(_))))
            .collect();
        let [(CardAction::Mode(CommandMode::CastAtPoint(_)), None)] = point_casts.as_slice() else {
            return Err(format!("the Queen analogue's point cast: {:?}", casts(&card)).into());
        };

        let card = card_for(&world, &[tumor]);
        assert_eq!(modes(&card), 0, "the automatic burrow has no command");
        assert!(casts(&card).is_empty(), "not burrowed yet");

        let arch = world.catalog.get(tumor_type)?;
        let mode = arch.modes.first().ok_or("the burrow")?.mode_name.clone();
        let index = arch.abilities.iter().position(places).ok_or("the spawn")?;
        let entity = world.entities.get_mut(&tumor).ok_or("the tumor")?;
        entity.active_mode = Some(mode);
        entity.ability_cooldowns[index] = 0;
        let card = card_for(&world, &[tumor]);
        assert_eq!(
            casts(&card).len(),
            1,
            "burrowed and unspent: {:?}",
            casts(&card)
        );
        assert_eq!(modes(&card), 0);

        world
            .entities
            .get_mut(&tumor)
            .ok_or("the tumor")?
            .ability_uses[index] = 1;
        let card = card_for(&world, &[tumor]);
        assert!(casts(&card).is_empty(), "spent");
        Ok(())
    }

    /// Plan `2026-12-13-sc2-ability-mode-and-slop-gaps` WP8 (D-4, D-11): a unit whose burrowed
    /// stance keeps a targeted cast (the Infestor analogue's Neural Parasite, 5.0.14's
    /// `InfestorBurrowed` card) shows exactly the casts its stance lists once burrowed, read
    /// from data; unburrowed it shows all of them.
    #[test]
    fn a_burrowed_caster_shows_the_casts_its_stance_keeps() -> TestResult {
        let mut world = flat_world()?;
        let kept = |a: &UnitArchetype| {
            a.modes
                .iter()
                .find(|mode| mode.burrowed)
                .and_then(|mode| match &mode.abilities {
                    sim_types::StanceAbilities::Only(names) => Some(names.clone()),
                    sim_types::StanceAbilities::All => None,
                })
        };
        let casts_kept = |a: &UnitArchetype| {
            kept(a).is_some_and(|names| {
                names.iter().any(|name| {
                    a.abilities.iter().any(|ability| {
                        ability.name == *name
                            && ability.target_kind == sim_types::AbilityTargetKind::TargetEntity
                    })
                })
            })
        };
        let caster = unit_where(&mut world, casts_kept)?;
        let arch = world.catalog.get(world.entities[&caster].unit_type_id)?;
        let names = kept(arch).ok_or("a kept list")?;
        let mode = arch
            .modes
            .iter()
            .find(|mode| mode.burrowed)
            .ok_or("the burrow")?
            .mode_name
            .clone();
        let casts = |card: &CommandCard| {
            card.slots
                .iter()
                .zip(&card.text)
                .filter(|(slot, _)| {
                    slot.as_ref()
                        .is_some_and(|slot| matches!(slot.label, CardLabel::Cast(_)))
                })
                .map(|(_, text)| text.caption.clone())
                .collect::<Vec<_>>()
        };
        let unburrowed = casts(&card_for(&world, &[caster]));
        assert!(
            unburrowed.len() > names.len(),
            "unburrowed it shows every cast: {unburrowed:?}"
        );
        world
            .entities
            .get_mut(&caster)
            .ok_or("the caster")?
            .active_mode = Some(mode);
        let burrowed = casts(&card_for(&world, &[caster]));
        assert_eq!(burrowed.len(), names.len(), "{burrowed:?}");
        for name in &names {
            assert!(
                burrowed
                    .iter()
                    .any(|caption| caption.ends_with(name.as_str())),
                "{name} in {burrowed:?}"
            );
        }
        Ok(())
    }

    /// Plan `2026-11-05-sc2-deviation-fixes` Amendment 31, D-31-5: an ability that runs its
    /// effect tree on its caster (the Hydralisk analogue's Lunge) shows as a cast that acts at
    /// once, locked by its research until the research completes, then by its cooldown.
    #[test]
    fn an_instant_effect_cast_acts_at_once_and_is_locked_until_researched() -> TestResult {
        let mut world = flat_world()?;
        // Not every such ability has a research: take one that does.
        let unlocked: Vec<(String, String)> = world
            .upgrade_catalog
            .upgrades()
            .flat_map(|upgrade| &upgrade.effects)
            .filter_map(|effect| match effect {
                sim_types::UpgradeEffect::UnlockAbility {
                    target_slug,
                    ability_slug,
                } => Some((target_slug.clone(), ability_slug.clone())),
                _ => None,
            })
            .collect();
        let instant = |slug: &str, ability: &sim_types::AbilitySpec| {
            ability.is_self_effect()
                && unlocked
                    .iter()
                    .any(|(unit, name)| unit == slug && *name == ability.name)
        };
        let unit = unit_where(&mut world, |a| {
            a.abilities.iter().any(|ability| instant(&a.slug, ability))
        })?;
        let casts = |card: &CommandCard| {
            card.slots
                .iter()
                .flatten()
                .filter(|slot| matches!(slot.label, CardLabel::Cast(_)))
                .map(|slot| (slot.action.clone(), slot.lock))
                .collect::<Vec<_>>()
        };
        let card = card_for(&world, &[unit]);
        let [(CardAction::CastNow(_), Some(CardLock::NeedsResearch(Some(_))))] =
            casts(&card).as_slice()
        else {
            return Err(format!("one instant cast, locked by research: {:?}", casts(&card)).into());
        };

        let unit_type = world.entities[&unit].unit_type_id;
        let arch = world.catalog.get(unit_type)?;
        let (index, name) = arch
            .abilities
            .iter()
            .enumerate()
            .find(|(_, ability)| instant(&arch.slug, ability))
            .map(|(index, ability)| (index, ability.name.clone()))
            .ok_or("the instant cast")?;
        let slug = arch.slug.clone();
        let research = world
            .upgrade_catalog
            .upgrades()
            .find(|upgrade| {
                upgrade.effects.iter().any(|effect| {
                    matches!(effect, sim_types::UpgradeEffect::UnlockAbility { target_slug, ability_slug }
                        if *target_slug == slug && *ability_slug == name)
                })
            })
            .map(|upgrade| upgrade.slug.clone())
            .ok_or("the research that unlocks it")?;
        world.research_upgrade(ME, &research)?;
        let card = card_for(&world, &[unit]);
        let [(CardAction::CastNow(_), None)] = casts(&card).as_slice() else {
            return Err(format!("researched, it is free: {:?}", casts(&card)).into());
        };

        world
            .entities
            .get_mut(&unit)
            .ok_or("the unit")?
            .ability_cooldowns[index] = 10;
        let card = card_for(&world, &[unit]);
        let [(CardAction::CastNow(_), Some(CardLock::Cooldown))] = casts(&card).as_slice() else {
            return Err(format!("then locked by its cooldown: {:?}", casts(&card)).into());
        };
        Ok(())
    }

    /// HC-13: a hangar unit with other units shows the hangar entries once, at the positions
    /// that follow; a selection without a hangar unit shows none.
    #[test]
    fn hc13_a_mixed_selection_shows_the_hangar_entries_once() -> TestResult {
        let mut world = flat_world()?;
        let (a, member, _) = hangar_unit(&mut world, 30)?;
        let (b, _, _) = hangar_unit(&mut world, 40)?;
        let unit = worker(&mut world)?;
        let card = card_for(&world, &[unit, a, b]);
        let hangar_labels: Vec<CardLabel> = labels(&card)
            .into_iter()
            .filter(|label| {
                matches!(
                    label,
                    CardLabel::HangarBuild(_)
                        | CardLabel::HangarCancel { .. }
                        | CardLabel::HangarAutoBuild { .. }
                )
            })
            .collect();
        assert_eq!(
            hangar_labels,
            [
                CardLabel::HangarBuild(member),
                CardLabel::HangarCancel { requeue: false },
                CardLabel::HangarAutoBuild { on: true },
            ]
        );
        for (slot, key) in card.slots.iter().zip(COMMAND_CARD_KEYS) {
            let Some(slot) = slot else { continue };
            assert_eq!(slot.key, key, "keys by position");
        }
        let card = card_for(&world, &[unit]);
        assert!(labels(&card).iter().all(|label| !matches!(
            label,
            CardLabel::HangarBuild(_)
                | CardLabel::HangarCancel { .. }
                | CardLabel::HangarAutoBuild { .. }
        )));
        Ok(())
    }

    /// HC-12 (the rule): a cancel goes to the selected hangar unit with the most builds queued,
    /// the lowest ID on a tie; a hangar that cannot build more keeps Build enabled while another
    /// selected one has room.
    #[test]
    fn hc12_a_cancel_goes_to_the_hangar_with_the_most_queued() -> TestResult {
        let mut world = flat_world()?;
        let (a, member, _) = hangar_unit(&mut world, 30)?;
        let (b, _, _) = hangar_unit(&mut world, 40)?;
        fund(&mut world, 1000)?;
        order(
            &mut world,
            vec![(vec![a, b], UnitOrder::SetHangarAutoBuild { enabled: false })],
        );
        order(&mut world, vec![(vec![a, b], UnitOrder::HangarBuild)]);
        order(&mut world, vec![(vec![b], UnitOrder::HangarBuild)]);
        let model = model_of(&world, &[]);
        let facts = [fact(&world, a), fact(&world, b)];
        assert_eq!(
            hangar_cancel_recipient(&model, &facts).map(|hangar| hangar.entity),
            Some(b)
        );
        order(&mut world, vec![(vec![b], UnitOrder::HangarCancelLast)]);
        let model = model_of(&world, &[]);
        assert_eq!(
            hangar_cancel_recipient(&model, &facts).map(|hangar| hangar.entity),
            Some(a.min(b)),
            "a tie goes to the lower ID"
        );
        for _ in 0..3 {
            order(&mut world, vec![(vec![a], UnitOrder::HangarBuild)]);
        }
        let card = card_for(&world, &[a, b]);
        let build = slot_with(&card, CardLabel::HangarBuild(member)).ok_or("build")?;
        assert_eq!(build.lock, None, "b still has room");
        Ok(())
    }

    // --- Morphs (plan `2026-12-02-morphs-larva-warpin-power` WP3) ------------------------------

    /// A completed structure that authors morphs, of a worker's faction, spawned at `corner`.
    fn morph_source(world: &mut SimWorld, corner: u32) -> Outcome<EntityId> {
        let unit_type = type_where(world, |a| is_dome(a) && !a.capabilities.morphs.is_empty())?;
        Ok(world.spawn_structure(unit_type, ME, corner, corner)?)
    }

    /// The source's morph targets with each one's increment and first required structure.
    fn morphs_of(
        world: &SimWorld,
        source: EntityId,
    ) -> Outcome<Vec<(UnitTypeId, CardPrice, Option<UnitTypeId>)>> {
        let arch = world.catalog.get(world.entities[&source].unit_type_id)?;
        let mut out = Vec::new();
        for spec in &arch.capabilities.morphs {
            let target = world.catalog.get_by_slug(&spec.into).ok_or("a target")?;
            let increment = sim_core::UnitCatalog::morph_increment(arch, target, spec.count)
                .ok_or("an increment")?;
            let required = spec
                .requires_structures
                .first()
                .and_then(|slug| world.catalog.get_by_slug(slug))
                .map(|a| a.unit_type_id);
            out.push((
                target.unit_type_id,
                CardPrice {
                    minerals: increment.minerals,
                    gas: increment.gas,
                    supply: increment.supply,
                },
                required,
            ));
        }
        out.sort_by_key(|(target, ..)| *target);
        Ok(out)
    }

    /// WP3: a structure that morphs shows one entry per target after its train entries and
    /// before its rally entry, each sending one `Morph` order, priced at the increment and
    /// locked by the morph's missing structure until that stands; positions keep their keys.
    #[test]
    fn a_morph_source_offers_each_morph_priced_and_locked_by_its_structure() -> TestResult {
        let mut world = flat_world()?;
        let source = morph_source(&mut world, 30)?;
        let morphs = morphs_of(&world, source)?;
        assert_ne!(morphs.len(), 0);
        let card = card_for(&world, &[source]);
        let shown = labels_without_load_all(&card);
        let first = shown
            .iter()
            .position(|label| matches!(label, CardLabel::Morph(_)))
            .ok_or("a morph entry")?;
        assert!(shown[..first]
            .iter()
            .all(|label| matches!(label, CardLabel::Unit(_))));
        assert!(matches!(shown.last(), Some(CardLabel::Rally { .. })));
        for (offset, (target, price, required)) in morphs.iter().enumerate() {
            let position = first + offset;
            let slot = card.slots[position].as_ref().ok_or("a slot")?;
            assert_eq!(slot.label, CardLabel::Morph(*target));
            assert_eq!(
                slot.action,
                CardAction::Order(UnitOrder::Morph { into: *target })
            );
            assert_eq!(slot.key, COMMAND_CARD_KEYS[position]);
            assert_eq!(slot.price, Some(*price));
            assert_eq!(
                slot.lock,
                required.map(|required| CardLock::Option(OptionLock::MissingStructure(required)))
            );
            assert_eq!(slot.enabled, required.is_none());
            let model = model_of(&world, &[]);
            let caption = &card.text[position].caption;
            assert!(
                caption.ends_with(&format!("Morph into {}", model.catalog.label(*target))),
                "{caption}"
            );
            assert_eq!(card.text[position].name, model.catalog.label(*target));
        }
        // With every required structure standing, every morph entry is enabled.
        for (index, (_, _, required)) in morphs.iter().enumerate() {
            if let Some(required) = required {
                let corner = 50 + 8 * u32::try_from(index)?;
                world.spawn_structure(*required, ME, corner, corner)?;
            }
        }
        let card = card_for(&world, &[source]);
        for (target, ..) in &morphs {
            let slot = slot_with(&card, CardLabel::Morph(*target)).ok_or("a morph entry")?;
            assert!(slot.enabled && slot.lock.is_none());
        }
        Ok(())
    }

    /// WP3, D-6: a structure whose queue ends in a morph trains, researches and morphs nothing
    /// more, so its card keeps those entries locked, with its cancel and rally entries usable; a
    /// twin that is not morphing offers them again.
    #[test]
    fn a_morphing_structure_keeps_its_entries_locked_beside_its_cancel() -> TestResult {
        let mut world = flat_world()?;
        let source = morph_source(&mut world, 30)?;
        let morphs = morphs_of(&world, source)?;
        let (target, _, required) = morphs.first().copied().ok_or("a morph")?;
        if let Some(required) = required {
            world.spawn_structure(required, ME, 60, 60)?;
        }
        fund(&mut world, 5000)?;
        world.player_resources[ME.slot().ok_or("slot")?].gas = 5000;
        order(
            &mut world,
            vec![(vec![source], UnitOrder::Morph { into: target })],
        );
        assert!(world.entities[&source]
            .production_queue
            .back()
            .is_some_and(|job| matches!(job.item, sim_core::production::ProductionItem::Morph(_))));
        let card = card_for(&world, &[source]);
        for slot in card.slots.iter().flatten() {
            let usable = matches!(slot.label, CardLabel::Rally { .. } | CardLabel::CancelMorph);
            assert_eq!(slot.enabled, usable, "{slot:?}");
            assert_eq!(slot.lock.is_none(), usable, "{slot:?}");
        }
        assert!(slot_with(&card, CardLabel::Morph(target)).is_some());
        let cancel = slot_with(&card, CardLabel::CancelMorph).ok_or("cancel")?;
        assert_eq!(cancel.action, CardAction::Order(UnitOrder::CancelMorph));
        assert!(cancel.enabled);
        let twin = morph_source(&mut world, 10)?;
        let card = card_for(&world, &[source, twin]);
        let shown = labels(&card);
        assert!(shown.contains(&CardLabel::CancelMorph));
        let slot = slot_with(&card, CardLabel::Morph(target)).ok_or("a morph entry")?;
        assert!(slot.enabled, "the twin can still morph");
        Ok(())
    }

    /// D-3: a builder's structure list never offers a morph-only row, and still offers the
    /// morphs' source.
    #[test]
    fn a_builder_never_offers_a_morph_only_row() -> TestResult {
        let mut world = flat_world()?;
        let unit = worker(&mut world)?;
        let mut offered = Vec::new();
        for page in 0..8 {
            let card = build_page(&world, &[unit], page);
            offered.extend(labels(&card).into_iter().filter_map(|label| match label {
                CardLabel::Unit(unit_type) => Some(unit_type),
                _ => None,
            }));
        }
        assert_ne!(offered.len(), 0);
        for unit_type in &offered {
            assert!(!world.catalog.get(*unit_type)?.morph_only);
        }
        let faction = world
            .catalog
            .get(world.entities[&unit].unit_type_id)?
            .faction;
        let source = type_where(&world, |a| {
            is_dome(a) && a.faction == faction && !a.capabilities.morphs.is_empty()
        })?;
        assert!(offered.contains(&source), "the source is raised");
        Ok(())
    }

    /// Playtest 11, F5: a morph the unit's mode forbids is locked and names the way out; a second
    /// unit in its default stance lifts the lock.
    #[test]
    fn a_morph_is_locked_while_every_source_stands_in_a_mode() -> TestResult {
        let mut world = flat_world()?;
        let morphs = |a: &UnitArchetype| {
            !a.modes.is_empty()
                && a.capabilities
                    .morphs
                    .iter()
                    .any(|m| m.hatch_range.is_none())
        };
        let held = unit_where(&mut world, morphs)?;
        let kind = world
            .catalog
            .get(world.entities[&held].unit_type_id)?
            .clone();
        let spec = &kind.capabilities.morphs[0];
        let target = world.catalog.get_by_slug(&spec.into).ok_or("a target")?;
        let label = CardLabel::Morph(target.unit_type_id);
        for (index, slug) in (0..).zip(&spec.requires_structures) {
            let required = world.catalog.get_by_slug(slug).ok_or("a structure")?;
            let corner = 30 + 8 * index;
            world.spawn_structure(required.unit_type_id, ME, corner, corner)?;
        }
        world.entities.get_mut(&held).ok_or("held")?.active_mode =
            Some(kind.modes[0].mode_name.clone());
        let command = command_of(&model_of(&world, &[]), &world, held)?;
        let card = card_for(&world, &[held]);
        let place = card
            .slots
            .iter()
            .position(|slot| slot.as_ref().is_some_and(|slot| slot.label == label));
        let place = place.ok_or("the morph entry")?;
        let slot = card.slots[place].as_ref().ok_or("a slot")?;
        assert_eq!(slot.lock, Some(CardLock::InMode(command.mode)));
        let leave = kind.abilities[usize::from(command.ability_index)]
            .leave_name
            .as_ref();
        assert_eq!(
            card.text[place].tooltip,
            format!("{} first", leave.ok_or("a leave name")?)
        );
        let free = unit_where(&mut world, morphs)?;
        let card = card_for(&world, &[held, free]);
        assert_eq!(slot_with(&card, label).ok_or("entry")?.lock, None);
        Ok(())
    }

    /// Plan `2026-12-02-morphs-larva-warpin-power` WP8: a completed larva spawner with the
    /// shipped rows, found by capability.
    fn spawner(world: &mut SimWorld, corner: u32) -> Outcome<EntityId> {
        let unit_type = type_where(world, |a| a.capabilities.larva.is_some() && !a.morph_only)?;
        Ok(world.spawn_structure(unit_type, ME, corner, corner)?)
    }

    /// A larva product: its unit, its egg's price, its count and its first required structure.
    type LarvaProduct = (UnitTypeId, CardPrice, u8, Option<UnitTypeId>);

    /// The products of `spawner`'s larva, each with its egg's price, count and first required
    /// structure, in subject order.
    fn larva_products(world: &SimWorld, spawner: EntityId) -> Outcome<Vec<LarvaProduct>> {
        let arch = world.catalog.get(world.entities[&spawner].unit_type_id)?;
        let larva = world
            .catalog
            .get(arch.capabilities.larva.as_ref().ok_or("a spawner")?.larva)?;
        let mut out = Vec::new();
        for spec in &larva.capabilities.morphs {
            let target = world.catalog.get_by_slug(&spec.into).ok_or("a target")?;
            let increment = sim_core::UnitCatalog::morph_increment(larva, target, spec.count)
                .ok_or("an increment")?;
            let required = spec
                .requires_structures
                .first()
                .and_then(|slug| world.catalog.get_by_slug(slug))
                .map(|a| a.unit_type_id);
            out.push((
                target.unit_type_id,
                CardPrice {
                    minerals: increment.minerals,
                    gas: increment.gas,
                    supply: increment.supply,
                },
                spec.count,
                required,
            ));
        }
        out.sort_by_key(|(target, ..)| *target);
        Ok(out)
    }

    /// WP8: a spawner offers every product of its larva, priced at the egg, captioned with the
    /// count an egg hatches and sending `Produce` through the spawner; locked by a missing
    /// structure first, then while no larva stands; a larva standing unlocks the rest.
    #[test]
    fn a_spawner_offers_its_larva_products_locked_until_a_larva_stands() -> TestResult {
        let mut world = flat_world()?;
        let hatchery = spawner(&mut world, 30)?;
        let products = larva_products(&world, hatchery)?;
        assert_ne!(products.len(), 0);
        assert!(products.iter().any(|(.., count, _)| *count > 1), "a pair");
        let model = model_of(&world, &[]);
        let card = card_for(&world, &[hatchery]);
        for (product, price, count, required) in &products {
            let label = CardLabel::Hatch {
                product: *product,
                count: *count,
            };
            let slot = slot_with(&card, label).ok_or("a larva product entry")?;
            assert_eq!(slot.action, CardAction::Hatch(*product));
            assert_eq!(slot.price, Some(*price));
            let lock = required.map_or(CardLock::NoLarva, |required| {
                CardLock::Option(OptionLock::MissingStructure(required))
            });
            assert_eq!(slot.lock, Some(lock), "{product:?}");
            let position = card
                .slots
                .iter()
                .position(|candidate| candidate.as_ref() == Some(slot))
                .ok_or("its position")?;
            let caption = &card.text[position].caption;
            let name = model.catalog.label(*product);
            let expected = if *count > 1 {
                format!("{name} ×{count}")
            } else {
                name.to_owned()
            };
            assert!(caption.ends_with(&expected), "{caption}");
            if required.is_none() {
                let mut lines = card.text[position].tooltip.lines();
                assert_eq!(lines.next(), Some(NO_LARVA_TEXT));
                let help: String = lines.collect();
                let hall = world.catalog.get(world.entities[&hatchery].unit_type_id)?;
                assert!(help.contains(&hall.display_name), "{help}");
                assert!(help.contains("every 11 s while fewer than 3"), "{help}");
                assert!(help.contains("Inject Larva"), "{help}");
            }
        }
        world.spawn_larva(hatchery)?.ok_or("a place for a larva")?;
        let card = card_for(&world, &[hatchery]);
        for (product, _, count, required) in &products {
            let label = CardLabel::Hatch {
                product: *product,
                count: *count,
            };
            let slot = slot_with(&card, label).ok_or("a larva product entry")?;
            assert_eq!(slot.enabled, required.is_none(), "{product:?}");
        }
        Ok(())
    }

    /// WP8 and plan `2026-12-15-swarm-playable` D-10: a selected larva offers the same products
    /// as its own morphs, named as products; while its spawner lives each trains through that
    /// spawner (`Hatch`, the hatchery's own command), and once the spawner is dead the larva
    /// morphs itself.
    #[test]
    fn a_selected_larva_morphs_into_its_products() -> TestResult {
        let mut world = flat_world()?;
        let hatchery = spawner(&mut world, 30)?;
        let larva = world.spawn_larva(hatchery)?.ok_or("a place for a larva")?;
        let products = larva_products(&world, hatchery)?;
        let check = |world: &SimWorld, through_spawner: bool| -> TestResult {
            let card = card_for(world, &[larva]);
            for (product, price, count, _) in &products {
                let slot = slot_with(
                    &card,
                    CardLabel::Hatch {
                        product: *product,
                        count: *count,
                    },
                )
                .ok_or("a larva product entry")?;
                let action = if through_spawner {
                    CardAction::Hatch(*product)
                } else {
                    CardAction::Order(UnitOrder::Morph { into: *product })
                };
                assert_eq!(slot.action, action);
                assert_eq!(slot.price, Some(*price));
            }
            assert!(!labels(&card)
                .iter()
                .any(|label| matches!(label, CardLabel::Morph(_))));
            Ok(())
        };
        check(&world, true)?;
        let model = model_of(&world, &[]);
        let (product, ..) = products.first().copied().ok_or("a product")?;
        assert_eq!(
            hatch_recipient(&model, &[fact(&world, larva)], product, |_| 0),
            Some(hatchery),
            "a press from the larva goes to its hatchery"
        );
        world.entities.get_mut(&hatchery).ok_or("the hatchery")?.hp = SimScalar::ZERO;
        order(&mut world, Vec::new());
        assert!(world.entities.contains_key(&larva), "the larva outlives it");
        check(&world, false)
    }

    /// P-13 (plan `2026-12-15-swarm-playable` D-10, Q0227 U-64): a press from larva of two
    /// hatcheries goes to the hatchery with the most standing larva not yet ordered, the lowest ID
    /// on a tie, as a press from the hatcheries themselves does; the larva lock lifts while one
    /// of them has a larva.
    #[test]
    fn a_press_from_conjoined_larva_goes_to_their_hatchery() -> TestResult {
        let mut world = flat_world()?;
        let first = spawner(&mut world, 20)?;
        let second = spawner(&mut world, 50)?;
        let one = world.spawn_larva(first)?.ok_or("a larva")?;
        let mut two = Vec::new();
        for _ in 0..2 {
            two.push(world.spawn_larva(second)?.ok_or("a larva")?);
        }
        let (product, ..) = larva_products(&world, first)?
            .into_iter()
            .find(|(.., required)| required.is_none())
            .ok_or("a product without a requirement")?;
        let model = model_of(&world, &[]);
        let facts: Vec<_> = std::iter::once(one)
            .chain(two.iter().copied())
            .map(|id| fact(&world, id))
            .collect();
        assert_eq!(
            hatch_recipient(&model, &facts, product, |_| 0),
            Some(second)
        );
        let one_on_its_way = |id| usize::from(id == second);
        assert_eq!(
            hatch_recipient(&model, &facts, product, one_on_its_way),
            Some(first),
            "a tie goes to the lowest ID"
        );
        assert_eq!(
            hatch_recipient(&model, &facts[..1], product, |_| 0),
            Some(first),
            "one larva's hatchery"
        );
        let card = card_for(&world, &[one]);
        let count = larva_products(&world, first)?
            .into_iter()
            .find(|(candidate, ..)| *candidate == product)
            .map(|(_, _, count, _)| count)
            .ok_or("the product")?;
        let slot = slot_with(&card, CardLabel::Hatch { product, count }).ok_or("the entry")?;
        assert_eq!(slot.lock, None, "a larva stands");
        Ok(())
    }

    /// WP8: a product goes to the selected spawner with the most larva left after the orders
    /// still on their way, lowest ID first; none when no spawner makes it.
    #[test]
    fn a_product_goes_to_the_spawner_with_the_most_larva_left() -> TestResult {
        let mut world = flat_world()?;
        let first = spawner(&mut world, 20)?;
        let second = spawner(&mut world, 50)?;
        world.spawn_larva(first)?.ok_or("a larva")?;
        for _ in 0..2 {
            world.spawn_larva(second)?.ok_or("a larva")?;
        }
        let (product, ..) = larva_products(&world, first)?
            .first()
            .copied()
            .ok_or("a product")?;
        let model = model_of(&world, &[]);
        let facts = [fact(&world, first), fact(&world, second)];
        assert_eq!(
            hatch_recipient(&model, &facts, product, |_| 0),
            Some(second)
        );
        let one_on_its_way = |id| usize::from(id == second);
        assert_eq!(
            hatch_recipient(&model, &facts, product, one_on_its_way),
            Some(first),
            "a tie goes to the lowest ID"
        );
        let worker = worker(&mut world)?;
        assert_eq!(
            hatch_recipient(&model, &[fact(&world, worker)], product, |_| 0),
            None
        );
        Ok(())
    }

    /// WP8 (AB3-1): an egg and a cocoon offer the cancel of their morph and nothing it made
    /// them able to do before.
    #[test]
    fn an_egg_and_a_cocoon_offer_their_cancel() -> TestResult {
        let mut world = flat_world()?;
        fund(&mut world, 5000)?;
        world.player_resources[ME.slot().ok_or("slot")?].gas = 5000;
        let hatchery = spawner(&mut world, 30)?;
        let larva = world.spawn_larva(hatchery)?.ok_or("a place for a larva")?;
        let (product, ..) = larva_products(&world, hatchery)?
            .into_iter()
            .find(|(.., required)| required.is_none())
            .ok_or("a product without a requirement")?;
        order(
            &mut world,
            vec![(vec![hatchery], UnitOrder::Produce { unit_type: product })],
        );
        assert!(world.entities[&larva].is_morphing(), "the larva is an egg");
        let card = card_for(&world, &[larva]);
        assert_eq!(labels(&card), vec![CardLabel::CancelMorph]);
        let cancel = slot_with(&card, CardLabel::CancelMorph).ok_or("cancel")?;
        assert_eq!(cancel.action, CardAction::Order(UnitOrder::CancelMorph));

        let source = type_where(&world, |a| {
            a.capabilities
                .morphs
                .iter()
                .any(|spec| spec.via.is_some() && spec.hatch_range.is_none())
        })?;
        let spec = world
            .catalog
            .get(source)?
            .capabilities
            .morphs
            .iter()
            .find(|spec| spec.via.is_some())
            .cloned()
            .ok_or("its morph")?;
        for (index, slug) in spec.requires_structures.iter().enumerate() {
            let required = world.catalog.get_by_slug(slug).ok_or("a structure")?;
            let corner = 60 + 6 * u32::try_from(index)?;
            world.spawn_structure(required.unit_type_id, ME, corner, 10)?;
        }
        let unit = world.spawn_unit(source, ME, SimVec2::from_i32(12, 70))?;
        let target = world
            .catalog
            .get_by_slug(&spec.into)
            .ok_or("a target")?
            .unit_type_id;
        order(
            &mut world,
            vec![(vec![unit], UnitOrder::Morph { into: target })],
        );
        assert!(world.entities[&unit].is_morphing(), "the unit is a cocoon");
        let shown = labels(&card_for(&world, &[unit]));
        assert!(shown.contains(&CardLabel::CancelMorph), "{shown:?}");
        assert!(!shown
            .iter()
            .any(|label| matches!(label, CardLabel::Morph(_) | CardLabel::Hatch { .. })));
        Ok(())
    }

    /// A gate with a warp ability and a structure whose plain field powers its network, both
    /// completed: the gate at `(20, 20)`, the source beside it unless `powered` is false.
    fn warp_gate(world: &mut SimWorld, powered: bool) -> Outcome<(EntityId, Vec<UnitTypeId>)> {
        let gate_type = type_where(world, |a| a.capabilities.warp_train.is_some())?;
        let gate_arch = world.catalog.get(gate_type)?;
        let network = gate_arch
            .capabilities
            .warp_train
            .as_ref()
            .ok_or("a warp ability")?
            .network;
        let products: Vec<UnitTypeId> = gate_arch
            .capabilities
            .warp_train
            .iter()
            .flat_map(|spec| spec.products.iter().map(|product| product.unit))
            .collect();
        let source = type_where(world, |a| {
            is_dome(a)
                && a.capabilities
                    .power_sources
                    .iter()
                    .any(|spec| spec.network == network && spec.requires.is_none())
        })?;
        let gate = world.spawn_structure(gate_type, ME, 20, 20)?;
        if powered {
            world.spawn_structure(source, ME, 26, 20)?;
        }
        // One tick derives the power and the gate's sight.
        order(world, Vec::new());
        Ok((gate, products))
    }

    /// WP8: a gate offers one warp-in per product, arming the warp-in mode, captioned "Warp in",
    /// priced at the unit and locked by its missing structure; after a warp the entries are
    /// locked while it recharges, and an unpowered gate's are locked as unpowered.
    #[test]
    fn a_gate_offers_its_warp_ins_locked_while_recharging_or_unpowered() -> TestResult {
        let mut world = flat_world()?;
        fund(&mut world, 5000)?;
        world.player_resources[ME.slot().ok_or("slot")?].gas = 5000;
        let (gate, products) = warp_gate(&mut world, true)?;
        assert_ne!(products.len(), 0);
        let model = model_of(&world, &[]);
        let card = card_for(&world, &[gate]);
        let mut free = None;
        for product in &products {
            let slot = slot_with(&card, CardLabel::WarpIn(*product)).ok_or("a warp-in")?;
            assert_eq!(slot.action, CardAction::Mode(CommandMode::WarpIn(*product)));
            let arch = world.catalog.get(*product)?;
            assert_eq!(
                slot.price,
                Some(CardPrice {
                    minerals: arch.mineral_cost,
                    gas: arch.gas_cost,
                    supply: arch.supply_cost,
                })
            );
            let required = arch
                .requires_structures
                .first()
                .and_then(|slug| world.catalog.get_by_slug(slug))
                .map(|a| a.unit_type_id);
            assert_eq!(
                slot.lock,
                required.map(|r| CardLock::Option(OptionLock::MissingStructure(r)))
            );
            if required.is_none() {
                free = Some(*product);
            }
            let position = card
                .slots
                .iter()
                .position(|candidate| candidate.as_ref() == Some(slot))
                .ok_or("its position")?;
            let caption = &card.text[position].caption;
            let expected = format!("Warp in {}", model.catalog.label(*product));
            assert!(caption.ends_with(&expected), "{caption}");
        }
        let free = free.ok_or("a product without a requirement")?;
        order(
            &mut world,
            vec![(
                vec![gate],
                UnitOrder::WarpIn {
                    product: free,
                    point: SimVec2::from_i32(28, 26),
                },
            )],
        );
        let view = model_of(&world, &[]).view;
        let charge = view.warp_gate(gate).ok_or("the gate's view")?;
        assert!(charge.charge_ticks > 0 && !charge.unpowered, "{charge:?}");
        let card = card_for(&world, &[gate]);
        let slot = slot_with(&card, CardLabel::WarpIn(free)).ok_or("a warp-in")?;
        assert_eq!(slot.lock, Some(CardLock::Recharging));

        let mut bare = flat_world()?;
        let (gate, _) = warp_gate(&mut bare, false)?;
        let card = card_for(&bare, &[gate]);
        let slot = slot_with(&card, CardLabel::WarpIn(free)).ok_or("a warp-in")?;
        assert_eq!(slot.lock, Some(CardLock::Unpowered));
        Ok(())
    }

    // --- Autocast switches (plan `2026-12-07-autocast-toggle` D-8, D-9) -------------------------

    /// The first archetype with an autocast whose source `wanted` accepts, by capability.
    fn autocaster(
        world: &SimWorld,
        wanted: fn(&sim_types::AutocastSource) -> bool,
    ) -> Outcome<UnitTypeId> {
        type_where(world, |a| {
            a.capabilities
                .autocasts
                .iter()
                .any(|spec| wanted(&spec.source))
        })
    }

    fn dash_source(source: &sim_types::AutocastSource) -> bool {
        matches!(source, sim_types::AutocastSource::AttackDash)
    }

    fn morph_autocast(source: &sim_types::AutocastSource) -> bool {
        matches!(source, sim_types::AutocastSource::Morph(_))
    }

    fn toggle_source(source: &sim_types::AutocastSource) -> bool {
        matches!(source, sim_types::AutocastSource::AcquireExcluded)
    }

    /// Researches every upgrade that unlocks an ability of `unit_type` for `ME`.
    fn research_unlocks(world: &mut SimWorld, unit_type: UnitTypeId) -> TestResult {
        let slug = world.catalog.get(unit_type)?.slug.clone();
        let upgrades: Vec<String> = world
            .upgrade_catalog
            .upgrades()
            .filter(|upgrade| {
                upgrade.effects.iter().any(|effect| {
                    matches!(effect, sim_types::UpgradeEffect::UnlockAbility { target_slug, .. }
                        if *target_slug == slug)
                })
            })
            .map(|upgrade| upgrade.slug.clone())
            .collect();
        for upgrade in upgrades {
            world.research_upgrade(ME, &upgrade)?;
        }
        Ok(())
    }

    fn healer_source(source: &sim_types::AutocastSource) -> bool {
        matches!(source, sim_types::AutocastSource::Ability(_))
    }

    /// The switch a healer's cast entry carries: its autocast key, from the archetype's list.
    fn healer_key(world: &SimWorld, unit_type: UnitTypeId) -> Outcome<AutocastKey> {
        let archetype = world.catalog.get(unit_type)?;
        let spec = archetype
            .capabilities
            .autocasts
            .iter()
            .find(|spec| healer_source(&spec.source))
            .ok_or("a healer autocast")?;
        Ok(world
            .catalog
            .autocast_key(archetype, spec)
            .ok_or("a resolved key")?)
    }

    /// Plan `2026-12-16-heal-and-repair` §10, D-10: each healer's cast entry (Heal, Repair)
    /// carries its own autocast switch on the right click, shown on when its catalog entry is
    /// on at creation; in a selection holding both, each entry switches only its own key, so
    /// Heal and Repair never switch each other.
    #[test]
    fn a_healer_cast_entry_carries_its_own_autocast_switch() -> TestResult {
        let mut world = flat_world()?;
        let mut healers: Vec<UnitTypeId> = world
            .catalog
            .archetypes()
            .filter(|a| {
                a.capabilities
                    .autocasts
                    .iter()
                    .any(|s| healer_source(&s.source))
            })
            .map(|a| a.unit_type_id)
            .collect();
        healers.truncate(2);
        assert_eq!(healers.len(), 2, "the shipped Heal and Repair");
        let mut units = Vec::new();
        for (slot, &kind) in (0..).zip(&healers) {
            units.push(world.spawn_unit(kind, ME, SimVec2::from_i32(20 + 4 * slot, 30))?);
        }
        order(&mut world, Vec::new());
        let mut keys = Vec::new();
        for (&unit, &kind) in units.iter().zip(&healers) {
            let key = healer_key(&world, kind)?;
            let on = world.catalog.get(kind)?.capabilities.autocasts[0].on_at_creation;
            let card = card_for(&world, &[unit]);
            let entry = card
                .slots
                .iter()
                .flatten()
                .find(|slot| matches!(slot.label, CardLabel::Cast(_)))
                .ok_or("the healer's cast entry")?;
            assert_eq!(entry.autocast, Some(on));
            assert_eq!(
                entry.secondary,
                Some(CardAction::Order(UnitOrder::SetAutocast {
                    ability: key,
                    on: !on
                }))
            );
            keys.push(key);
        }
        assert_ne!(keys[0], keys[1], "each healer has its own key");
        let both = card_for(&world, &units);
        let switches: Vec<_> = both
            .slots
            .iter()
            .flatten()
            .filter_map(|slot| match slot.secondary {
                Some(CardAction::Order(UnitOrder::SetAutocast { ability, .. })) => Some(ability),
                _ => None,
            })
            .collect();
        assert_eq!(switches, keys, "one switch per cast entry, each its own");
        Ok(())
    }

    /// C-1: a researched dasher shows its autocast entry on, with "(auto)" and both clicks
    /// switching it off; unresearched, the entry is locked by research and issues nothing.
    #[test]
    fn c1_a_dasher_shows_its_autocast_entry() -> TestResult {
        let mut world = flat_world()?;
        let dasher = autocaster(&world, dash_source)?;
        let at = SimVec2::new(SimScalar::from_i32(30), SimScalar::from_i32(30));
        let unit = world.spawn_unit(dasher, ME, at)?;
        let key = AutocastKey::AttackDash;
        let card = card_for(&world, &[unit]);
        let entry = slot_with(&card, CardLabel::Autocast(key)).ok_or("the entry")?;
        assert!(matches!(entry.lock, Some(CardLock::NeedsResearch(_))));
        assert!(
            !entry.enabled,
            "a locked entry issues nothing by either button"
        );
        assert_eq!(entry.autocast, Some(false), "nor does it look switched on");
        let text = card.text.iter().zip(&card.slots);
        let mut captions = text
            .filter(|(_, slot)| slot.is_some())
            .map(|(text, _)| text);
        assert!(captions.all(|text| !text.caption.ends_with(AUTOCAST_SUFFIX)));
        research_unlocks(&mut world, dasher)?;
        order(&mut world, Vec::new());
        let card = card_for(&world, &[unit]);
        let index =
            place_of(&card, |label| *label == CardLabel::Autocast(key)).ok_or("position")?;
        let entry = card.slots[index].as_ref().ok_or("slot")?;
        let off = CardAction::Order(UnitOrder::SetAutocast {
            ability: key,
            on: false,
        });
        assert_eq!(entry.lock, None);
        assert_eq!(entry.autocast, Some(true));
        assert_eq!(entry.action, off);
        assert_eq!(entry.secondary, Some(off));
        let name = &world.catalog.get(dasher)?.capabilities.autocasts[0].name;
        assert!(card.text[index]
            .caption
            .ends_with(&format!("{name}{AUTOCAST_SUFFIX}")));
        Ok(())
    }

    /// C-2: a mixed selection where one unit is off shows the entry off, without "(auto)", and
    /// sends `on: true` to the whole selection.
    #[test]
    fn c2_a_mixed_selection_shows_off_and_switches_all_on() -> TestResult {
        let mut world = flat_world()?;
        let dasher = autocaster(&world, dash_source)?;
        research_unlocks(&mut world, dasher)?;
        let a = world.spawn_unit(dasher, ME, SimVec2::from_i32(30, 30))?;
        let b = world.spawn_unit(dasher, ME, SimVec2::from_i32(34, 30))?;
        let key = AutocastKey::AttackDash;
        order(
            &mut world,
            vec![(
                vec![b],
                UnitOrder::SetAutocast {
                    ability: key,
                    on: false,
                },
            )],
        );
        let card = card_for(&world, &[a, b]);
        let index =
            place_of(&card, |label| *label == CardLabel::Autocast(key)).ok_or("position")?;
        let entry = card.slots[index].as_ref().ok_or("slot")?;
        let on = CardAction::Order(UnitOrder::SetAutocast {
            ability: key,
            on: true,
        });
        assert_eq!(entry.autocast, Some(false));
        assert_eq!((&entry.action, entry.secondary.as_ref()), (&on, Some(&on)));
        assert!(!card.text[index].caption.ends_with(AUTOCAST_SUFFIX));
        Ok(())
    }

    /// C-3: a structure with an automatic morph keeps the morph as its entry's left click and
    /// switches the automatic morph by the right click, showing the state.
    #[test]
    fn c3_a_morph_entry_carries_its_switch() -> TestResult {
        let mut world = flat_world()?;
        let gate = autocaster(&world, morph_autocast)?;
        let structure = world.spawn_structure(gate, ME, 20, 20)?;
        order(&mut world, Vec::new());
        let into = world
            .catalog
            .autocast_key(
                world.catalog.get(gate)?,
                &world.catalog.get(gate)?.capabilities.autocasts[0],
            )
            .and_then(|key| match key {
                AutocastKey::Morph { into } => Some(into),
                AutocastKey::AttackDash
                | AutocastKey::AcquireExcluded
                | AutocastKey::LeaveMode { .. }
                | AutocastKey::Ability { .. } => None,
            })
            .ok_or("a morph autocast")?;
        let card = card_for(&world, &[structure]);
        let entry = slot_with(&card, CardLabel::Morph(into)).ok_or("the morph entry")?;
        assert_eq!(entry.action, CardAction::Order(UnitOrder::Morph { into }));
        let key = AutocastKey::Morph { into };
        assert_eq!(entry.autocast, Some(true));
        assert_eq!(
            entry.secondary,
            Some(CardAction::Order(UnitOrder::SetAutocast {
                ability: key,
                on: false
            }))
        );
        assert!(
            slot_with(&card, CardLabel::Autocast(key)).is_none(),
            "no entry of its own"
        );
        order(
            &mut world,
            vec![(
                vec![structure],
                UnitOrder::SetAutocast {
                    ability: key,
                    on: false,
                },
            )],
        );
        let card = card_for(&world, &[structure]);
        let entry = slot_with(&card, CardLabel::Morph(into)).ok_or("the morph entry")?;
        assert_eq!(entry.autocast, Some(false));
        assert_eq!(
            entry.secondary,
            Some(CardAction::Order(UnitOrder::SetAutocast {
                ability: key,
                on: true
            }))
        );
        Ok(())
    }

    /// C-4: the hangar's build entry switches automatic builds by a right click, showing the
    /// state; its left click still builds.
    #[test]
    fn c4_the_hangar_build_entry_switches_auto_build() -> TestResult {
        let mut world = flat_world()?;
        let (carrier, member, _) = hangar_unit(&mut world, 30)?;
        let card = card_for(&world, &[carrier]);
        let build = slot_with(&card, CardLabel::HangarBuild(member)).ok_or("build")?;
        assert_eq!(build.action, CardAction::Order(UnitOrder::HangarBuild));
        assert_eq!(build.autocast, Some(true));
        assert_eq!(
            build.secondary,
            Some(CardAction::Order(UnitOrder::SetHangarAutoBuild {
                enabled: false
            }))
        );
        order(
            &mut world,
            vec![(
                vec![carrier],
                UnitOrder::SetHangarAutoBuild { enabled: false },
            )],
        );
        let card = card_for(&world, &[carrier]);
        let build = slot_with(&card, CardLabel::HangarBuild(member)).ok_or("build")?;
        assert_eq!(build.autocast, Some(false));
        assert_eq!(
            build.secondary,
            Some(CardAction::Order(UnitOrder::SetHangarAutoBuild {
                enabled: true
            }))
        );
        Ok(())
    }

    /// C-6: a warm card with autocast entries rewrites no text when nothing changed.
    #[test]
    fn c6_a_warm_card_with_autocast_entries_allocates_no_new_text() -> TestResult {
        let mut world = flat_world()?;
        let dasher = autocaster(&world, dash_source)?;
        research_unlocks(&mut world, dasher)?;
        let unit = world.spawn_unit(dasher, ME, SimVec2::from_i32(30, 30))?;
        let model = model_of(&world, &[]);
        let facts = [fact(&world, unit)];
        let mut card = CommandCard::default();
        derive_card(&model, &facts, &mut card);
        let index = place_of(&card, |label| matches!(label, CardLabel::Autocast(_)))
            .ok_or("an autocast entry")?;
        let pointer = card.text[index].caption.as_ptr();
        derive_card(&model, &facts, &mut card);
        assert_eq!(card.text[index].caption.as_ptr(), pointer);
        Ok(())
    }

    // --- Toggles (plan `2026-12-07-autocast-toggle` Amendment 1, D-A7) ------------------------

    /// The first archetype with a toggle autocast, its key and its captions.
    fn toggler(world: &SimWorld) -> Outcome<(UnitTypeId, AutocastKey, sim_types::ToggleNames)> {
        let kind = autocaster(world, toggle_source)?;
        let spec = world
            .catalog
            .get(kind)?
            .capabilities
            .autocasts
            .iter()
            .find(|spec| toggle_source(&spec.source))
            .ok_or("the toggle")?
            .clone();
        let key = world
            .catalog
            .autocast_key(world.catalog.get(kind)?, &spec)
            .ok_or("its key")?;
        Ok((kind, key, spec.toggle.ok_or("toggle captions")?))
    }

    /// The toggle entry of `card` and its caption.
    fn toggle_entry(card: &CommandCard, key: AutocastKey) -> Outcome<(&CardSlot, &str)> {
        let index = place_of(
            card,
            |label| matches!(label, CardLabel::Toggle { key: k, .. } if *k == key),
        )
        .ok_or("the toggle entry")?;
        let slot = card.slots[index].as_ref().ok_or("slot")?;
        Ok((slot, card.text[index].caption.as_str()))
    }

    /// C-A1, C-A4: a selection of the toggle's units shows the enable caption with the primary
    /// action switching on and no secondary action (a right click asks nothing); switched on, the
    /// disable caption switching off. No "(auto)" look either way.
    #[test]
    fn ca1_a_toggle_names_its_action() -> TestResult {
        let mut world = flat_world()?;
        let (kind, key, names) = toggler(&world)?;
        let unit = world.spawn_unit(kind, ME, SimVec2::from_i32(30, 30))?;
        order(&mut world, Vec::new());
        let card = card_for(&world, &[unit]);
        let (slot, caption) = toggle_entry(&card, key)?;
        assert_eq!(slot.label, CardLabel::Toggle { key, on: false });
        assert_eq!(
            slot.action,
            CardAction::Order(UnitOrder::SetAutocast {
                ability: key,
                on: true
            })
        );
        assert_eq!(slot.secondary, None, "C-A4: a right click issues nothing");
        assert_eq!(slot.autocast, None);
        assert!(slot.enabled);
        assert!(caption.ends_with(&names.enable), "{caption}");
        assert!(!caption.ends_with(AUTOCAST_SUFFIX));
        order(
            &mut world,
            vec![(
                vec![unit],
                UnitOrder::SetAutocast {
                    ability: key,
                    on: true,
                },
            )],
        );
        let card = card_for(&world, &[unit]);
        let (slot, caption) = toggle_entry(&card, key)?;
        assert_eq!(slot.label, CardLabel::Toggle { key, on: true });
        assert_eq!(
            slot.action,
            CardAction::Order(UnitOrder::SetAutocast {
                ability: key,
                on: false
            })
        );
        assert_eq!(slot.secondary, None);
        assert!(caption.ends_with(&names.disable), "{caption}");
        assert!(
            slot_with(&card, CardLabel::Autocast(key)).is_none(),
            "no autocast-style entry"
        );
        Ok(())
    }

    /// C-A2: a mixed selection (one unit on) shows the enable caption and sends `on: true` to
    /// all.
    #[test]
    fn ca2_a_mixed_toggle_selection_enables_all() -> TestResult {
        let mut world = flat_world()?;
        let (kind, key, names) = toggler(&world)?;
        let a = world.spawn_unit(kind, ME, SimVec2::from_i32(30, 30))?;
        let b = world.spawn_unit(kind, ME, SimVec2::from_i32(34, 30))?;
        order(
            &mut world,
            vec![(
                vec![b],
                UnitOrder::SetAutocast {
                    ability: key,
                    on: true,
                },
            )],
        );
        let card = card_for(&world, &[a, b]);
        let (slot, caption) = toggle_entry(&card, key)?;
        assert_eq!(slot.label, CardLabel::Toggle { key, on: false });
        assert_eq!(
            slot.action,
            CardAction::Order(UnitOrder::SetAutocast {
                ability: key,
                on: true
            })
        );
        assert!(caption.ends_with(&names.enable), "{caption}");
        Ok(())
    }

    /// C-A3: a warm card with the toggle entry rewrites no text when nothing changed.
    #[test]
    fn ca3_a_warm_card_with_a_toggle_allocates_no_new_text() -> TestResult {
        let mut world = flat_world()?;
        let (kind, key, _) = toggler(&world)?;
        let unit = world.spawn_unit(kind, ME, SimVec2::from_i32(30, 30))?;
        order(&mut world, Vec::new());
        let model = model_of(&world, &[]);
        let facts = [fact(&world, unit)];
        let mut card = CommandCard::default();
        derive_card(&model, &facts, &mut card);
        let index = place_of(
            &card,
            |label| matches!(label, CardLabel::Toggle { key: k, .. } if *k == key),
        )
        .ok_or("the toggle entry")?;
        let pointer = card.text[index].caption.as_ptr();
        derive_card(&model, &facts, &mut card);
        assert_eq!(card.text[index].caption.as_ptr(), pointer);
        Ok(())
    }

    // --- Burrowed stances (plan `2026-12-08-zerg-burrow` §10 C-1, C-2, C-5) -----------------

    /// The index of `archetype`'s switch into a burrowed stance, and whether a research unlocks
    /// it, if it has one.
    fn burrow_switch(
        archetype: &UnitArchetype,
        research: &sim_core::UpgradeCatalog,
    ) -> Option<(u8, bool)> {
        archetype
            .abilities
            .iter()
            .enumerate()
            .find_map(|(index, ability)| {
                crate::battle_pipeline::commands::mode_of_ability(archetype, ability)
                    .and_then(|mode| archetype.get_mode(mode))
                    .filter(|mode| mode.burrowed)
                    .and_then(|_| u8::try_from(index).ok())
                    .map(|index| {
                        (
                            index,
                            research.unlocks_ability(&archetype.slug, &ability.name),
                        )
                    })
            })
    }

    /// Whether `archetype`'s burrowed stance may move at an authored speed of zero, so only
    /// research lets it (rule M, D-5).
    fn moves_by_research(archetype: &UnitArchetype) -> bool {
        archetype.modes.iter().any(|mode| {
            mode.burrowed
                && !mode.is_immobile
                && mode
                    .locomotion
                    .is_some_and(|locomotion| locomotion.max_speed == SimScalar::ZERO)
        })
    }

    /// A unit of `ME` with a burrow switch that research unlocks (`locked`) or that needs none,
    /// accepted by `wanted`.
    fn burrower(
        world: &mut SimWorld,
        locked: bool,
        wanted: impl Fn(&UnitArchetype) -> bool,
    ) -> Outcome<EntityId> {
        let research = world.upgrade_catalog.clone();
        unit_where(world, |a| {
            burrow_switch(a, &research).is_some_and(|(_, needs)| needs == locked) && wanted(a)
        })
    }

    /// Switches `unit` through its burrow and steps until the channel ends.
    fn burrow(world: &mut SimWorld, unit: EntityId) -> TestResult {
        let arch = world.catalog.get(world.entities[&unit].unit_type_id)?;
        let (index, _) = burrow_switch(arch, &world.upgrade_catalog).ok_or("a burrow")?;
        let direction = if world.entities[&unit].active_mode.is_some() {
            sim_types::ModeDirection::Leave
        } else {
            sim_types::ModeDirection::Enter
        };
        assert!(world.switch_mode(unit, index, direction, None));
        while world.entities[&unit].channeling_remaining_ticks > 0 {
            order(world, Vec::new());
        }
        Ok(())
    }

    /// Researches for `ME` every upgrade that changes `unit_type`'s stance motion.
    fn research_motion(world: &mut SimWorld, unit_type: UnitTypeId) -> TestResult {
        let slug = world.catalog.get(unit_type)?.slug.clone();
        let upgrades: Vec<String> = world
            .upgrade_catalog
            .upgrades()
            .filter(|upgrade| {
                upgrade.effects.iter().any(|effect| {
                    matches!(effect, sim_types::UpgradeEffect::ModifyModeMotion { target_slug, .. }
                        if *target_slug == slug)
                })
            })
            .map(|upgrade| upgrade.slug.clone())
            .collect();
        assert!(!upgrades.is_empty(), "a research moves the stance");
        for upgrade in upgrades {
            world.research_upgrade(ME, &upgrade)?;
        }
        Ok(())
    }

    /// The burrow's mode entries `card` shows: (direction, lock) of each.
    fn burrow_entries(
        card: &CommandCard,
        mode: ModeId,
    ) -> Vec<(ModeDirection, Option<CardLock>, bool)> {
        card.slots
            .iter()
            .flatten()
            .filter_map(|slot| match slot.label {
                CardLabel::Mode {
                    mode: shown,
                    direction,
                } if shown == mode => Some((direction, slot.lock, slot.enabled)),
                _ => None,
            })
            .collect()
    }

    /// The burrow's mode command of `unit`'s archetype on the card's catalog.
    fn burrow_command(world: &SimWorld, unit: EntityId) -> Outcome<ModeCommand> {
        let model = model_of(world, &[]);
        let arch = world.catalog.get(world.entities[&unit].unit_type_id)?;
        let (index, _) = burrow_switch(arch, &world.upgrade_catalog).ok_or("a burrow")?;
        Ok(*model
            .catalog
            .archetype(arch.unit_type_id)
            .and_then(|commands| commands.modes.iter().find(|c| c.ability_index == index))
            .ok_or("the burrow's command")?)
    }

    /// C-1: burrowing units of two types share one Burrow entry, locked and naming the research
    /// until it is researched, enabled after; settled burrowed units show Unburrow instead.
    #[test]
    fn c1_burrowing_units_share_one_burrow_entry_locked_until_researched() -> TestResult {
        let mut world = flat_world()?;
        let mover = burrower(&mut world, true, moves_by_research)?;
        let mover_type = world.entities[&mover].unit_type_id;
        let other = burrower(&mut world, true, |a| a.unit_type_id != mover_type)?;
        let command = burrow_command(&world, mover)?;
        assert_eq!(
            burrow_command(&world, other)?.mode,
            command.mode,
            "one shared entry"
        );
        let unlock = command.unlock.ok_or("the burrow names its research")?;
        let selection = [mover, other];
        let card = card_for(&world, &selection);
        assert_eq!(
            burrow_entries(&card, command.mode),
            [(
                ModeDirection::Enter,
                Some(CardLock::NeedsResearch(Some(unlock))),
                false
            )]
        );
        let index = place_of(&card, |label| {
            *label == mode_label(command.mode, ModeDirection::Enter)
        })
        .ok_or("the entry")?;
        let research = model_of(&world, &[]);
        let name = research
            .catalog
            .upgrade(unlock)
            .ok_or("the research")?
            .label
            .clone();
        let tooltip = &card.text[index].tooltip;
        let line = format!("Needs the research {name} (at the ");
        assert!(tooltip.starts_with(&line), "{tooltip}");

        // One research unlocks every burrow.
        research_unlocks(&mut world, mover_type)?;
        let card = card_for(&world, &selection);
        assert_eq!(
            burrow_entries(&card, command.mode),
            [(ModeDirection::Enter, None, true)]
        );

        burrow(&mut world, mover)?;
        burrow(&mut world, other)?;
        let card = card_for(&world, &selection);
        assert_eq!(
            burrow_entries(&card, command.mode),
            [(ModeDirection::Leave, None, true)],
            "settled burrowed units show Unburrow"
        );
        Ok(())
    }

    /// C-1: a selection of a locked burrower and a unit whose burrow needs no research (the
    /// Lurker analogue) shows the shared entry enabled by the free unit alone.
    #[test]
    fn c1_a_free_burrower_enables_the_shared_entry_alone() -> TestResult {
        let mut world = flat_world()?;
        let locked = burrower(&mut world, true, moves_by_research)?;
        let free = burrower(&mut world, false, |_| true)?;
        let command = burrow_command(&world, locked)?;
        assert_eq!(burrow_command(&world, free)?.mode, command.mode);
        assert_eq!(
            burrow_entries(&card_for(&world, &[locked, free]), command.mode),
            [(ModeDirection::Enter, None, true)]
        );
        Ok(())
    }

    /// C-5 and rule M (D-5): a settled burrowed unit at a researched speed of zero shows Hold
    /// and neither Stop nor Scan Move; once its motion is researched it shows Scan Move first
    /// (its stance is unarmed) and Stop. It never shows Attack.
    #[test]
    fn c5_a_burrowed_unit_shows_stop_and_scan_move_only_once_it_can_move() -> TestResult {
        let mut world = flat_world()?;
        let mover = burrower(&mut world, true, moves_by_research)?;
        let mover_type = world.entities[&mover].unit_type_id;
        research_unlocks(&mut world, mover_type)?;
        let card = card_for(&world, &[mover]);
        assert_eq!(
            labels(&card).first(),
            Some(&CardLabel::Attack),
            "armed unburrowed"
        );
        burrow(&mut world, mover)?;
        let card = card_for(&world, &[mover]);
        let shown = labels(&card);
        assert!(!shown.contains(&CardLabel::ScanMove), "{shown:?}");
        assert!(!shown.contains(&CardLabel::Attack), "disarmed: {shown:?}");
        assert_eq!(fixed_shown(&card), (false, true), "Hold, no Stop");

        research_motion(&mut world, mover_type)?;
        let card = card_for(&world, &[mover]);
        assert_eq!(labels(&card).first(), Some(&CardLabel::ScanMove));
        assert!(!labels(&card).contains(&CardLabel::Attack));
        assert_eq!(fixed_shown(&card), (true, true), "Stop and Hold");
        Ok(())
    }

    /// C-5: a selection of an anchored burrowed unit and a mobile unarmed one still shows Scan
    /// Move and Stop, which the mobile member takes.
    #[test]
    fn c5_an_anchored_burrowed_unit_does_not_hide_a_mobile_members_orders() -> TestResult {
        let mut world = flat_world()?;
        let mover = burrower(&mut world, true, moves_by_research)?;
        let mover_type = world.entities[&mover].unit_type_id;
        research_unlocks(&mut world, mover_type)?;
        burrow(&mut world, mover)?;
        let scanner = scan_mover(&mut world)?;
        let card = card_for(&world, &[mover, scanner]);
        assert_eq!(labels(&card).first(), Some(&CardLabel::ScanMove));
        assert_eq!(fixed_shown(&card), (true, true));
        Ok(())
    }

    /// C-2: the structure that researches the Burrow offers it, priced as the catalog says.
    #[test]
    fn c2_the_hall_offers_the_burrow_research_with_its_price() -> TestResult {
        let mut world = flat_world()?;
        let mover = burrower(&mut world, true, moves_by_research)?;
        let command = burrow_command(&world, mover)?;
        let unlock = command.unlock.ok_or("the burrow names its research")?;
        let upgrade = world
            .upgrade_catalog
            .upgrades()
            .find(|upgrade| upgrade.upgrade_id == unlock)
            .ok_or("the research")?
            .clone();
        let hall = type_where(&world, |a| {
            is_dome(a) && a.researches_upgrades.contains(&upgrade.slug)
        })?;
        world.player_resources[PlayerSlot::ALL[0]].minerals = 10_000;
        world.player_resources[PlayerSlot::ALL[0]].gas = 10_000;
        let hall = world.spawn_structure(hall, ME, 40, 40)?;
        let card = card_for(&world, &[hall]);
        let slot = slot_with(&card, CardLabel::Upgrade(unlock)).ok_or("the Burrow research")?;
        assert_eq!(slot.action, CardAction::Research(unlock));
        assert_eq!(slot.lock, None);
        assert_eq!(
            slot.price.map(|price| (price.minerals, price.gas)),
            Some((upgrade.mineral_cost, upgrade.gas_cost))
        );
        Ok(())
    }

    /// Every entry of the selection's root but its Cancels, More and Back, page by page, with its key.
    fn keyed_entries(world: &SimWorld, selected: &[EntityId]) -> Vec<(u8, KeyCode, CardLabel)> {
        let facts: Vec<_> = selected.iter().map(|id| fact(world, *id)).collect();
        let model = model_of(world, &[]);
        let mut shown = Vec::new();
        for page in 0..8 {
            let mut card = CommandCard {
                page: CardPage::Root { page },
                ..CommandCard::default()
            };
            derive_card(&model, &facts, &mut card);
            if card.page != (CardPage::Root { page }) {
                break;
            }
            shown.extend(card.slots.iter().flatten().filter_map(|slot| {
                let control = matches!(
                    slot.label,
                    CardLabel::More
                        | CardLabel::Back
                        | CardLabel::CancelBuild
                        | CardLabel::CancelMorph
                );
                (!control).then_some((page, slot.key, slot.label))
            }));
        }
        shown
    }

    /// One of every mobile type, by faction.
    fn mobile_types(world: &mut SimWorld) -> Outcome<BTreeMap<FactionId, Vec<EntityId>>> {
        let types: Vec<_> = world
            .catalog
            .archetypes()
            .filter(|a| !is_dome(a))
            .map(|a| (a.faction, a.unit_type_id))
            .collect();
        let mut units: BTreeMap<_, Vec<_>> = BTreeMap::new();
        for ((faction, unit_type), slot) in types.into_iter().zip(0_i32..) {
            let at = SimVec2::new(
                SimScalar::from_i32(6 + 8 * (slot % 11)),
                SimScalar::from_i32(6 + 8 * (slot / 11)),
            );
            let unit = world.spawn_unit(unit_type, ME, at)?;
            units.entry(faction).or_default().push(unit);
        }
        Ok(units)
    }

    /// Playtest 12, F2: a morph of a mobile unit is on one key, on the first page, whatever else of
    /// its faction is selected: alone, with every other mobile type and in the whole army. A cast
    /// that destroys its caster is on no morph's key, in a selection of any two factions either.
    #[test]
    fn a_units_morph_keeps_its_key_and_no_destroying_cast_takes_it() -> TestResult {
        let mut world = flat_world()?;
        let armies = mobile_types(&mut world)?;
        let model = model_of(&world, &[]);
        let ranked = |target| model.catalog.unit_morph_rank(target).is_some();
        let morphs = |selected: &[EntityId]| -> Vec<(u8, KeyCode, CardLabel)> {
            let mut shown = keyed_entries(&world, selected);
            shown.retain(|(_, _, label)| matches!(label, CardLabel::Morph(into) if ranked(*into)));
            shown
        };
        let mut learnt: BTreeMap<FactionId, Vec<(EntityId, KeyCode)>> = BTreeMap::new();
        for (faction, units) in &armies {
            let mut keys = Vec::new();
            for unit in units {
                let unit_type = world.entities[unit].unit_type_id;
                let targets = &model.catalog.archetype(unit_type).ok_or("built")?.morphs;
                let alone = morphs(&[*unit]);
                assert_eq!(
                    alone.len(),
                    targets.iter().filter(|into| ranked(**into)).count(),
                    "{unit_type:?} shows its morphs"
                );
                for entry in &alone {
                    assert_eq!(entry.0, 0, "on the first page");
                    assert!(keys.iter().all(|(_, key)| *key != entry.1), "one key each");
                    keys.push((*unit, entry.1));
                }
                for other in units {
                    let pair = morphs(&[*unit, *other]);
                    assert!(alone.iter().all(|entry| pair.contains(entry)), "{pair:?}");
                }
                let army = morphs(units);
                assert!(alone.iter().all(|entry| army.contains(entry)), "{army:?}");
            }
            learnt.insert(*faction, keys);
        }
        assert!(learnt.values().filter(|keys| keys.len() >= 5).count() >= 2);

        let taken: Vec<KeyCode> = learnt.values().flatten().map(|(_, key)| *key).collect();
        let mut destroying = 0;
        let all: Vec<EntityId> = armies.values().flatten().copied().collect();
        let mut check = |selected: &[EntityId]| {
            for (_, key, label) in keyed_entries(&world, selected) {
                let CardLabel::Cast(cast) = label else {
                    continue;
                };
                if model.catalog.cast(cast).is_some_and(|c| c.destroys_caster) {
                    destroying += 1;
                    assert!(!taken.contains(&key), "{label:?} on {key:?}: {selected:?}");
                }
            }
        };
        let destroyers = all.iter().filter(|unit| {
            let unit_type = world.entities[*unit].unit_type_id;
            let casts = model.catalog.archetype(unit_type).map(|a| &a.casts);
            casts.is_some_and(|casts| {
                let cast = |c: &CastCommand| model.catalog.cast(c.cast);
                casts
                    .iter()
                    .any(|c| cast(c).is_some_and(|c| c.destroys_caster))
            })
        });
        for destroyer in destroyers {
            for other in &all {
                check(&[*destroyer, *other]);
            }
        }
        for units in armies.values() {
            check(units);
        }
        check(&all);
        assert!(destroying > all.len(), "destroying casts were seen");
        Ok(())
    }

    /// A destroying cast that would stand on a morph's position goes past all of them, on every
    /// page, and what comes behind it takes the positions it left.
    #[test]
    fn a_destroying_cast_steps_over_the_morphs_positions() -> TestResult {
        let model = model_of(&flat_world()?, &[]);
        let ids = |destroys| {
            let catalog = &model.catalog;
            let wanted = move |id: &CastId| {
                catalog
                    .cast(*id)
                    .is_some_and(|cast| cast.destroys_caster == destroys)
            };
            catalog.cast_ids().filter(wanted).map(PlaceId::Cast)
        };
        let destroyer = ids(true).next().ok_or("a destroying cast")?;
        let positions: Vec<_> = (0..model.catalog.most_unit_morphs())
            .filter_map(morph_position)
            .collect();
        assert!(positions.len() >= 5);
        let reserved = |index: usize| positions.contains(&(index % PAGED_ENTRIES));
        for filled in 0..3 * PAGED_ENTRIES {
            let mut places = vec![Some(PlaceId::Attack); filled];
            let at = settle(&model, &mut places, destroyer, None);
            assert!(at >= filled && !reserved(at), "{filled}: {at}");
            let next = ids(false).next().ok_or("another cast")?;
            let behind = settle(&model, &mut places, next, None);
            assert_eq!(behind, if at == filled { filled + 1 } else { filled });
        }
        Ok(())
    }

    /// Playtest 12, F3: an ability that lays a structure with a price says it on its button and in
    /// its tooltip, as a button that trains does, and one that lays a free structure says none.
    #[test]
    fn a_cast_that_lays_a_structure_shows_the_structures_price() -> TestResult {
        let mut world = flat_world()?;
        let casters: Vec<_> = world
            .catalog
            .archetypes()
            .flat_map(|a| a.abilities.iter().map(move |ability| (a, ability)))
            .filter_map(|(a, ability)| match &ability.effect {
                sim_types::AbilityEffectSpec::PlaceStructure(spec) => Some((
                    (a.unit_type_id, is_dome(a), ability.name.clone()),
                    world.catalog.get_by_slug(&spec.structure)?,
                )),
                _ => None,
            })
            .map(|(caster, laid)| (caster, (laid.mineral_cost, laid.gas_cost)))
            .collect();
        let mut priced = 0;
        for (((unit_type, dome, name), (minerals, gas)), slot) in casters.into_iter().zip(0_u32..) {
            let caster = if dome {
                world.spawn_structure(unit_type, ME, 8 + 8 * slot, 40)?
            } else {
                let x = i32::try_from(8 + 8 * slot)?;
                let at = SimVec2::new(SimScalar::from_i32(x), SimScalar::from_i32(20));
                world.spawn_unit(unit_type, ME, at)?
            };
            let model = model_of(&world, &[]);
            let mut card = CommandCard::default();
            derive_card(&model, &[fact(&world, caster)], &mut card);
            let Some(position) = place_of(&card, |label| {
                matches!(label, CardLabel::Cast(_)) && label_text(*label, &model) == name
            }) else {
                continue;
            };
            let slot = card.slots[position].as_ref().ok_or("the cast's slot")?;
            let text = &card.text[position];
            if minerals + gas == 0 {
                assert_eq!(slot.price, None, "{name}");
                assert!(!text.tooltip.contains("minerals"), "{}", text.tooltip);
                continue;
            }
            priced += 1;
            assert_eq!(
                slot.price.map(|p| (p.minerals, p.gas)),
                Some((minerals, gas))
            );
            assert_eq!(text.minerals, minerals.to_string());
            assert_eq!(text.gas, gas.to_string());
            let line = format!("{minerals} minerals, {gas} gas\n");
            assert!(text.tooltip.starts_with(&line), "{}", text.tooltip);
        }
        assert!(priced >= 2, "a base faction and a derived one");
        Ok(())
    }

    /// Playtest 12, F5: what waits for a research names it as one, with the building of the unit's
    /// own faction, in a base faction and a derived one, and says when it is under way.
    #[test]
    fn a_missing_research_is_named_with_the_building_that_makes_it() -> TestResult {
        let mut world = flat_world()?;
        let armies = mobile_types(&mut world)?;
        let mut factions = 0;
        for (faction, units) in armies {
            let mut found = false;
            for unit in units {
                let mut model = model_of(&world, &[]);
                let facts = [fact(&world, unit)];
                let mut card = CommandCard::default();
                derive_card(&model, &facts, &mut card);
                let locked =
                    card.slots.iter().zip(&card.text).find_map(|(slot, text)| {
                        match slot.as_ref()?.lock? {
                            CardLock::NeedsResearch(Some(upgrade)) => Some((upgrade, text)),
                            _ => None,
                        }
                    });
                let Some((upgrade, text)) = locked else {
                    continue;
                };
                found = true;
                let mut upgrades = world.upgrade_catalog.upgrades();
                let def = upgrades
                    .find(|def| def.upgrade_id == upgrade)
                    .ok_or("the upgrade")?;
                let lab = world
                    .catalog
                    .get_by_slug(&def.researched_at)
                    .ok_or("the lab")?;
                assert_eq!(lab.faction, faction);
                let (name, lab) = (&def.display_name, &lab.display_name);
                let line = format!("Needs the research {name} (at the {lab})");
                assert!(text.tooltip.starts_with(&line), "{}", text.tooltip);

                let subject = CommandSubject::Research(upgrade);
                model
                    .view
                    .options
                    .retain(|option| option.subject != subject);
                model.view.options.push(CommandOptionView {
                    subject,
                    lock: Some(OptionLock::Researching),
                    minerals: 0,
                    gas: 0,
                    supply: Supply::ZERO,
                    count: 1,
                });
                derive_card(&model, &facts, &mut card);
                let line = format!("The research {name} is under way");
                let told = card.text.iter().any(|text| text.tooltip.starts_with(&line));
                assert!(told, "{line}");
            }
            factions += usize::from(found);
        }
        assert!(factions >= 2, "a base faction and a derived one");
        Ok(())
    }

    /// Which pages of the selection's root show an enabled `cancel`, and how many pages there are.
    fn pages_with(world: &SimWorld, selected: &[EntityId], cancel: CardLabel) -> (usize, usize) {
        let facts: Vec<_> = selected.iter().map(|id| fact(world, *id)).collect();
        let model = model_of(world, &[]);
        let (mut found, mut pages) = (0, 0);
        for page in 0..8 {
            let mut card = CommandCard {
                page: CardPage::Root { page },
                ..CommandCard::default()
            };
            derive_card(&model, &facts, &mut card);
            if card.page != (CardPage::Root { page }) {
                break;
            }
            pages += 1;
            let mut slots = card.slots.iter().chain(&card.fixed).flatten();
            found += usize::from(slots.any(|slot| slot.label == cancel && slot.enabled));
        }
        (found, pages)
    }

    /// Playtest 5, fault 1: in a group of town halls whose larva products fill the card, a hall
    /// under construction and a hall that morphs move no entry to another key or page, and their
    /// Cancels are on every page.
    #[test]
    fn a_cancel_takes_no_key_of_a_full_production_card() -> TestResult {
        let halls = |a: &UnitArchetype| is_dome(a) && a.capabilities.larva.is_some();
        let kinds: Vec<UnitTypeId> = flat_world()?
            .catalog
            .archetypes()
            .filter(|a| halls(a) && !a.morph_only && !a.capabilities.morphs.is_empty())
            .map(|a| a.unit_type_id)
            .collect();
        assert!(kinds.len() >= 2, "a hall of each larva faction");
        for hall in kinds {
            let mut world = flat_world()?;
            let first = world.spawn_structure(hall, ME, 10, 10)?;
            let second = world.spawn_structure(hall, ME, 30, 10)?;
            let before = keyed_entries(&world, &[first, second]);
            assert!(before.len() > PAGED_ENTRIES, "a full card: {before:?}");

            let raised = world.spawn_structure(hall, ME, 50, 10)?;
            let entity = world.entities.get_mut(&raised).ok_or("absent")?;
            entity.is_completed = false;
            let group = [first, second, raised];
            assert_eq!(keyed_entries(&world, &group), before, "one is raised");
            let (found, pages) = pages_with(&world, &group, CardLabel::CancelBuild);
            assert_eq!(found, pages, "Cancel build on every page");
            assert!(pages > 1);

            // A step checks the ledger, which knows the third hall as finished.
            world
                .entities
                .get_mut(&raised)
                .ok_or("absent")?
                .is_completed = true;

            for (_, _, required) in morphs_of(&world, first)? {
                if let Some(required) = required {
                    world.spawn_structure(required, ME, 50, 50)?;
                }
            }
            fund(&mut world, 5000)?;
            world.player_resources[ME.slot().ok_or("slot")?].gas = 5000;
            let (into, ..) = *morphs_of(&world, first)?.first().ok_or("a morph")?;
            order(&mut world, vec![(vec![first], UnitOrder::Morph { into })]);
            world
                .entities
                .get_mut(&raised)
                .ok_or("absent")?
                .is_completed = false;
            assert!(world.entities[&first].production_queue.back().is_some());
            assert_eq!(keyed_entries(&world, &group), before, "and one morphs");
            let (found, pages) = pages_with(&world, &group, CardLabel::CancelMorph);
            assert_eq!(found, pages, "Cancel morph on every page");
        }
        Ok(())
    }

    /// A production structure of a kind the player has not finished yet moves nothing in its
    /// group when it is finished: what it will make has its places from the start.
    #[test]
    fn a_finished_foundation_moves_no_key_of_its_group() -> TestResult {
        let mut world = flat_world()?;
        let first = factory(&mut world, 10)?;
        let first_type = world.entities[&first].unit_type_id;
        let faction = world.catalog.get(first_type)?.faction;
        let others: Vec<UnitTypeId> = world
            .catalog
            .archetypes()
            .filter(|a| {
                is_dome(a)
                    && a.faction == faction
                    && a.unit_type_id != first_type
                    && !a.trains_units.is_empty()
                    && a.supply_provided.is_zero()
            })
            .map(|a| a.unit_type_id)
            .collect();
        assert_ne!(others.len(), 0);
        for other in others {
            let mut world = flat_world()?;
            let first = factory(&mut world, 10)?;
            let raised = world.spawn_structure(other, ME, 30, 30)?;
            let group = [first, raised];
            let finished = keyed_entries(&world, &group);
            world
                .entities
                .get_mut(&raised)
                .ok_or("absent")?
                .is_completed = false;
            let shown = keyed_entries(&world, &group);
            assert!(!shown.is_empty() && shown.len() < finished.len());
            for entry in &shown {
                assert!(finished.contains(entry), "{entry:?} of {finished:?}");
            }
        }
        Ok(())
    }

    /// Playtest 5, fault 4: an army of every burrowing type of a faction has one Unburrow, which
    /// also carries the automatic unburrow, and it and every cast keep their keys while the units
    /// come up one after the other.
    #[test]
    fn a_mixed_army_has_one_unburrow_that_keeps_its_key() -> TestResult {
        let catalog = flat_world()?.catalog.clone();
        let research = flat_world()?.upgrade_catalog.clone();
        let burrows = |a: &&UnitArchetype| !is_dome(a) && burrow_switch(a, &research).is_some();
        let mut factions: Vec<_> = catalog
            .archetypes()
            .filter(burrows)
            .map(|a| a.faction)
            .collect();
        factions.dedup();
        for faction in factions {
            let kinds = || {
                catalog
                    .archetypes()
                    .filter(burrows)
                    .filter(|a| a.faction == faction)
            };
            if !kinds().any(|a| !a.capabilities.autocasts.is_empty()) {
                continue;
            }
            let mut world = flat_world()?;
            let mut army = Vec::new();
            for (kind, x) in kinds().zip((6..).step_by(6)) {
                army.push(world.spawn_unit(kind.unit_type_id, ME, SimVec2::from_i32(x, 40))?);
            }
            assert!(army.len() > 3);
            // One research unlocks every burrow of the faction.
            let locked = kinds().find(|a| burrow_switch(a, &research).is_some_and(|(_, l)| l));
            research_unlocks(&mut world, locked.ok_or("a locked burrow")?.unit_type_id)?;
            let up = keyed_entries(&world, &army);
            for unit in &army {
                burrow(&mut world, *unit)?;
            }
            let mut unburrow = None;
            for unit in &army {
                let card = card_for(&world, &army);
                let named: Vec<&CardSlot> = card
                    .slots
                    .iter()
                    .zip(&card.text)
                    .filter(|(_, text)| text.caption.contains("Unburrow"))
                    .filter_map(|(slot, _)| slot.as_ref())
                    .collect();
                assert_eq!(named.len(), 1, "one Unburrow: {named:?}");
                assert!(named[0].enabled);
                assert!(matches!(
                    named[0].action,
                    CardAction::SwitchMode {
                        direction: ModeDirection::Leave,
                        ..
                    }
                ));
                assert_eq!(*unburrow.get_or_insert(named[0].key), named[0].key);
                for entry in keyed_entries(&world, &army) {
                    // The A slot says Attack or Scan Move by what the units can do now.
                    let moved = up.iter().any(|(page, key, label)| {
                        (*label == entry.2) != ((*page, *key) == (entry.0, entry.1))
                            && !matches!(label, CardLabel::Attack | CardLabel::ScanMove)
                    });
                    assert!(!moved, "{entry:?} moved from {up:?}");
                }
                burrow(&mut world, *unit)?;
            }
            assert_eq!(keyed_entries(&world, &army), up, "all are up again");
        }
        Ok(())
    }

    /// The Unburrow entry's right click switches the automatic unburrow of the whole selection.
    #[test]
    fn unburrow_carries_the_automatic_unburrow() -> TestResult {
        let mut world = flat_world()?;
        let unit = burrower(&mut world, true, |a| !a.capabilities.autocasts.is_empty())?;
        let unit_type = world.entities[&unit].unit_type_id;
        research_unlocks(&mut world, unit_type)?;
        burrow(&mut world, unit)?;
        let command = burrow_command(&world, unit)?;
        let ability = AutocastKey::LeaveMode {
            mode: command.mode_index,
        };
        let leave = mode_label(command.mode, ModeDirection::Leave);
        for on in [false, true] {
            let card = card_for(&world, &[unit]);
            let slot = slot_with(&card, leave).ok_or("Unburrow")?;
            let switch = UnitOrder::SetAutocast { ability, on: !on };
            assert_eq!(slot.autocast, Some(on));
            assert_eq!(slot.secondary, Some(CardAction::Order(switch.clone())));
            order(&mut world, vec![(vec![unit], switch)]);
        }
        Ok(())
    }
}
