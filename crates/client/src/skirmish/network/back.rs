//! From a game that was closed in the middle of a match over a network back into that match.
//!
//! # Responsibility
//! [`WayBack`] looks for the ticket the closed game has left ([`super::ticket`]) and keeps it while
//! the setup screen offers the match ([`Offer`]). The rest is what the screens say on the way:
//! the offer, whom this side looks for, and why it did not get back.
//!
//! # How it fits
//! ```text
//! setup screen opens     look_for_ticket asks a thread; a ticket is offered in place of the choices
//! Back into the match    NetRequest::Return: `link` takes the ticket, opens the old port and asks the
//!                        other player's game, view Returning
//! Phase::Replaying       view Agreed: the match loads like any other. The loading screen stays until
//!                        the battle has run the match's past again (`battle_pipeline::driver`)
//! Phase::Playing         as in any match over a network
//! nobody answers         the ticket stays, and the match is offered again with the reason
//! any other end          the ticket goes
//! Leave, Give it up      the ticket goes, and the other player is told in the background, while this
//!                        one is on the setup screen (`net_match::farewells`)
//! ```
//!
//! # Invariants
//! - Without a ticket nothing on the setup screen changes.
//! - A ticket is offered only as long as the other player's game may still wait.
//! - An offered ticket belongs to this running game, so a second one on this computer does not offer
//!   it as well.

use std::path::PathBuf;
use std::sync::mpsc::{sync_channel, Receiver, TryRecvError};
use std::sync::Mutex;

use bevy::prelude::*;
use lockstep::{EndReason, ReturnStage, Slug};

use super::entry::{HostRequest, JoinAddress, JoinRequest};
use super::names::Players;
use super::ticket::{HeldTicket, OtherVersion, ReturnTicket, TicketFolder};
use super::view::{find_map, NetButton, NetView, Role, Sign};
use super::{NetRequest, NetScreens};
use crate::content_identity::identity;
use crate::skirmish::content::SkirmishContent;
use crate::skirmish::{SetupPhase, SkirmishSetup};
use crate::ResolvedAssetsRoot;

/// What a look into the folder of tickets gives.
type Found = Result<Option<HeldTicket>, OtherVersion>;

/// The ticket the setup screen offers, and the search for it.
#[derive(Resource, Default)]
pub struct WayBack {
    looking: Option<Mutex<Receiver<Found>>>,
    held: Option<HeldTicket>,
    /// Whether the folder is to be looked into once the setup screen is open.
    is_due: bool,
}

impl WayBack {
    /// Has the folder looked into again: a try has just left its ticket there.
    pub(super) fn look_again(&mut self) {
        self.is_due = true;
    }

    /// The offered ticket, which is the caller's from now on.
    pub(super) fn take(&mut self) -> Option<HeldTicket> {
        self.held.take()
    }

    /// Looks into `folder` on a thread, because the files of the rules are digested for it.
    fn look(&mut self, folder: TicketFolder, root: PathBuf) {
        let (sender, receiver) = sync_channel(1);
        self.looking = Some(Mutex::new(receiver));
        std::thread::spawn(move || {
            let found = match identity(&root) {
                Ok(own) => folder.take(&own),
                Err(error) => {
                    warn!("No match is looked for to come back into: {error}");
                    Ok(None)
                }
            };
            // Nobody listens any more when the program ends. The ticket then stays where it is.
            let _ = sender.send(found);
        });
    }

    /// What the thread has found, once it has looked.
    fn found(&mut self) -> Option<Found> {
        let receiver = self.looking.as_mut()?.get_mut().ok()?;
        let found = match receiver.try_recv() {
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => Ok(None),
            Ok(found) => found,
        };
        self.looking = None;
        Some(found)
    }
}

/// A match this player can go back into.
#[derive(Debug)]
pub(super) struct Offer {
    ticket: ReturnTicket,
    pub(super) players: Players,
}

/// Looks for a ticket whenever the setup screen has opened or a way back has failed, and offers it
/// until the other player has stopped waiting.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
pub(in crate::skirmish) fn look_for_ticket(
    mut back: ResMut<'_, WayBack>,
    mut screens: ResMut<'_, NetScreens>,
    mut setup: ResMut<'_, SkirmishSetup>,
    folder: Option<Res<'_, TicketFolder>>,
    root: Res<'_, ResolvedAssetsRoot>,
    mut was_open: Local<'_, bool>,
) {
    let Some(folder) = folder else {
        return;
    };
    let is_open = setup.phase == SetupPhase::Open;
    back.is_due |= is_open && !*was_open;
    *was_open = is_open;
    if !is_open || screens.is_on() {
        return;
    }
    if back.is_due && back.held.is_none() && back.looking.is_none() {
        back.is_due = false;
        back.look(folder.clone(), root.as_path().to_path_buf());
    }
    match back.found() {
        Some(Ok(held)) => back.held = held,
        Some(Err(OtherVersion(ticket))) => {
            let players = Players::of(&ticket.setup, ticket.role);
            setup.failure = Some(format!(
                "Your match with {} cannot go on here: this game is another version than the one \
                 you played it with.",
                players.peer.shown()
            ));
        }
        None => {}
    }
    if let Some(late) = back.held.take_if(|held| !held.is_useful()) {
        late.discard();
    }
    match (&back.held, &screens.offer) {
        (Some(held), None) => screens.offer = Some(Box::new(Offer::of(held.ticket()))),
        (None, Some(_)) => screens.offer = None,
        _ => {}
    }
}

impl Offer {
    pub(super) fn of(ticket: &ReturnTicket) -> Self {
        Self {
            players: Players::of(&ticket.setup, ticket.role),
            ticket: ticket.clone(),
        }
    }

    /// What this side would host the match with, so that it can wait for another guest after it.
    fn hosted(&self, content: &SkirmishContent) -> Option<HostRequest> {
        let setup = &self.ticket.setup;
        Some(HostRequest {
            name: setup.host.name.clone(),
            port: self.ticket.own.port(),
            loadout: setup.host.loadout.clone(),
            guest_loadouts: content
                .factions
                .iter()
                .filter_map(|faction| Slug::new(&faction.loadout_slug).ok())
                .collect(),
            map: setup.map.clone(),
            map_path: find_map(setup, content)?.path.clone(),
            host_slot: setup.host.slot,
            guest_slot: setup.guest.slot,
            last_match: None,
        })
    }

    /// What this side would ask the host with, so that it can play with them again after the match.
    fn joined(&self) -> JoinRequest {
        let guest = &self.ticket.setup.guest;
        JoinRequest {
            name: guest.name.clone(),
            address: JoinAddress {
                host: self.ticket.peer.ip().to_string(),
                port: self.ticket.peer.port(),
            },
            loadout: guest.loadout.clone(),
            last_match: None,
        }
    }
}

impl NetScreens {
    /// Whether the setup screen offers a match to go back into.
    #[must_use]
    pub const fn offers_way_back(&self) -> bool {
        self.role.is_none() && self.offer.is_some()
    }

    /// Whether this side is on the way back into its match.
    #[must_use]
    pub const fn is_coming_back(&self) -> bool {
        self.coming_back
    }

    /// Goes back into the offered match.
    pub fn go_back(&mut self, content: &SkirmishContent) {
        if self.is_on() {
            return;
        }
        let Some(offer) = self.offer.take() else {
            return;
        };
        let role = offer.ticket.role;
        match role {
            Role::Host => self.hosted = offer.hosted(content),
            Role::Guest => {
                let request = offer.joined();
                self.address = request.address.clone();
                self.joined = Some(request);
            }
        }
        let view = NetView::Returning(ReturnStage::Asks);
        self.begin(role, view, NetRequest::Return);
        self.players = Some(offer.players);
        self.coming_back = true;
    }

    /// Gives the offered match up, which nobody then wins.
    pub fn give_up(&mut self) {
        if !self.is_on() && self.offer.take().is_some() {
            self.requests.push_back(NetRequest::GiveUp);
        }
    }

    /// What the setup screen shows in place of the choices while it offers a match to go back into.
    pub(super) fn offer_sign(&self, content: &SkirmishContent) -> Option<Sign> {
        let offer = self.offer.as_ref().filter(|_| !self.is_on())?;
        let peer = offer.players.peer.shown();
        let setup = &offer.ticket.setup;
        let map = find_map(setup, content).map(|map| format!("Map: {}", map.title));
        let mut lines = vec![format!(
            "Your game was closed before the match was over. {peer}'s game waits for you, but not \
             longer than ten minutes."
        )];
        lines.extend(map);
        lines.push("If you give it up, the match has no winner.".into());
        Some(Sign {
            title: format!("Your match with {peer} is still going on"),
            lines,
            buttons: &[NetButton::GoBack, NetButton::GiveUp],
            ..Sign::default()
        })
    }

    /// Why this side did not get back into its match.
    pub(super) fn way_back_failure(&self, reason: &EndReason, detail: Option<&str>) -> String {
        way_back_words(reason, self.peer(), detail)
    }
}

/// The sign of a player on the way back into the match with `peer`.
pub(super) fn returning_sign(stage: ReturnStage, peer: &str) -> Sign {
    let (title, line) = match stage {
        ReturnStage::Asks => (
            format!("Looking for {peer}"),
            format!("Asking {peer}'s game to let you back into the match."),
        ),
        // Once it is here, the loading screen comes at once.
        ReturnStage::Receives | ReturnStage::Replays { .. } => (
            "Fetching the match".into(),
            format!("{peer}'s game tells yours what has happened so far."),
        ),
    };
    Sign {
        title,
        lines: vec![line],
        buttons: &[NetButton::Leave],
        ..Sign::default()
    }
}

/// Why a player did not get back into the match with `peer`, with whatever else is known.
fn way_back_words(reason: &EndReason, peer: &str, detail: Option<&str>) -> String {
    let what = match reason {
        EndReason::NoAnswer => format!(
            "{peer}'s game does not answer. The line may be down, or {peer} has closed the game. \
             You can try again. A match lives only while one of the two games stays open: if {peer}'s \
             was closed too, it is over."
        ),
        EndReason::NoMatch => format!("The match with {peer} is already over."),
        EndReason::PeerLeft | EndReason::PeerGaveUp => {
            format!("{peer} left the match before you were back. It has no winner.")
        }
        EndReason::TimedOut => {
            format!("The connection to {peer} was lost for too long. The match has no winner.")
        }
        // This side ended it, and `detail` says why.
        EndReason::Left => format!("The way back into the match with {peer} failed."),
        _ => format!(
            "The way back into the match with {peer} failed: the two games do not understand each \
             other."
        ),
    };
    match detail {
        Some(detail) => format!("{what} {detail}"),
        None => what,
    }
}
