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
//! any other end          the ticket goes. If the match ended meanwhile, the other player's game says how,
//!                        for as long as it runs ([`outcome_words`])
//! Match setup            the ticket stays, and the setup screen shows its choices and the way to the offer. A
//!                        match against the computer leaves it alone. Host and Join ask first and then
//!                        give it up: a player is in one match over a network at a time
//! the time runs out      the ticket goes, and the setup screen says so
//! another version        the ticket stays as it is; the sign says which version can go on with it
//! Leave, Give it up      asked about first ([`super::parting`]); then the ticket goes, and the other player is told in the background, while this
//!                        one is on the setup screen (`net_match::farewells`)
//! ```
//!
//! # Invariants
//! - Without a ticket nothing on the setup screen changes.
//! - A ticket is offered only as long as the other player's game may still wait.
//! - This game does not know whether the other one's still runs, so no words say that it does.
//! - A ticket this game can go back with belongs to it while it is offered, so a second game on this
//!   computer does not offer it as well. One of another version belongs to nobody.

use std::path::PathBuf;
use std::sync::mpsc::{sync_channel, Receiver, TryRecvError};
use std::sync::Mutex;

use bevy::prelude::*;
use lockstep::{EndReason, NoWinner, Outcome, ReturnStage, Side, Slug, WonBy, OUTAGE_LIMIT};

use super::entry::{HostRequest, JoinRequest};
use super::names::Players;
use super::parting::Parting;
use super::ticket::{HeldTicket, OtherVersion, ReturnTicket, TicketFolder};
use super::view::{find_map, NetButton, NetView, Role, Sign};
use super::{NetRequest, NetScreens};
use crate::content_identity::{build_label, identity};
use crate::skirmish::content::SkirmishContent;
use crate::skirmish::{Notice, SetupPhase, SkirmishSetup};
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

/// A match of this player that may still go on.
#[derive(Debug)]
pub(super) struct Offer {
    place: Place,
    /// Who plays, unless the ticket cannot be read here.
    pub(super) players: Option<Players>,
    /// Whether the player looks at the choices of the setup screen instead.
    is_aside: bool,
}

/// Where an offered match can go on.
#[derive(Debug)]
enum Place {
    /// In this game.
    Here(Box<ReturnTicket>),
    /// Only in the version of the game it was played with.
    OtherVersion(OtherVersion),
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
        Some(Ok(held)) => {
            back.held = held;
            screens.offer = None;
        }
        // Every opening of the screen finds it again, also after the player has put it aside.
        Some(Err(other)) if screens.offers_other(&other) => {}
        Some(Err(other)) => screens.offer = Some(Box::new(Offer::of_other_version(other))),
        None => {}
    }
    let mut has_run_out = false;
    if let Some(late) = back.held.take_if(|held| !held.is_useful()) {
        late.discard();
        has_run_out = true;
    }
    let is_over = match (&back.held, screens.offer.as_deref()) {
        (Some(held), None) => {
            screens.offer = Some(Box::new(Offer::of(held.ticket())));
            false
        }
        (held, Some(offer)) => match &offer.place {
            Place::Here(_) => held.is_none(),
            Place::OtherVersion(other) => {
                let is_late = !other.is_useful();
                // The next look removes it.
                back.is_due |= is_late;
                has_run_out |= is_late && other.is_untouched();
                is_late
            }
        },
        (None, None) => false,
    };
    if is_over {
        if let Some(offer) = screens.offer.take().filter(|_| has_run_out) {
            setup.notice = Some(Notice::result(offer.run_out_words()));
        }
        screens.keep_match();
    }
}

impl Offer {
    pub(super) fn of(ticket: &ReturnTicket) -> Self {
        Self {
            players: Some(Players::of(&ticket.setup, ticket.role)),
            place: Place::Here(Box::new(ticket.clone())),
            is_aside: false,
        }
    }

    /// The match of a ticket this version of the game cannot go back with.
    pub(super) fn of_other_version(other: OtherVersion) -> Self {
        let ticket = other.ticket();
        Self {
            players: ticket.map(|ticket| Players::of(&ticket.setup, ticket.role)),
            place: Place::OtherVersion(other),
            is_aside: false,
        }
    }

    /// What the player reads when the other one's game has stopped waiting.
    fn run_out_words(&self) -> String {
        let peer = self.peer();
        format!(
            "The time to go back into your match with {peer} has run out. The match is over and has no \
             winner."
        )
    }

    /// What is offered, in a few words.
    fn title(&self) -> String {
        format!("Your match with {} was interrupted", self.peer())
    }

    /// The other player's name.
    fn peer(&self) -> &str {
        let players = self.players.as_ref();
        players.map_or("the other player", |players| players.peer.shown())
    }
}

impl ReturnTicket {
    /// What this side would host the match with, so that it can wait for another guest after it.
    fn hosted(&self, content: &SkirmishContent) -> Option<HostRequest> {
        let setup = &self.setup;
        Some(HostRequest {
            name: setup.host.name.clone(),
            port: self.own.port(),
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
        let guest = &self.setup.guest;
        JoinRequest {
            name: guest.name.clone(),
            address: self.peer.into(),
            loadout: guest.loadout.clone(),
            last_match: None,
        }
    }
}

impl NetScreens {
    /// Whether the setup screen shows a match of this player that still goes on, in place of the
    /// choices, or asks whether to give it up.
    #[must_use]
    pub fn offers_way_back(&self) -> bool {
        let offer = self.offer.as_ref().filter(|_| !self.is_on());
        offer.is_some_and(|offer| !offer.is_aside || self.parting.is_some())
    }

    /// Whether the offer is the one of the ticket `other`.
    fn offers_other(&self, other: &OtherVersion) -> bool {
        let offer = self.offer.as_ref();
        offer.is_some_and(|offer| matches!(&offer.place, Place::OtherVersion(it) if it == other))
    }

    /// Whether this side is on the way back into its match.
    #[must_use]
    pub const fn is_coming_back(&self) -> bool {
        self.coming_back && self.is_on()
    }

    /// Goes back into the offered match.
    pub fn go_back(&mut self, content: &SkirmishContent) {
        if self.is_on() {
            return;
        }
        let is_here = |offer: &mut Box<Offer>| matches!(offer.place, Place::Here(_));
        let Some(Offer {
            place: Place::Here(ticket),
            players,
            ..
        }) = self.offer.take_if(is_here).map(|offer| *offer)
        else {
            return;
        };
        let role = ticket.role;
        match role {
            Role::Host => self.hosted = ticket.hosted(content),
            Role::Guest => {
                let request = ticket.joined();
                self.address = request.address.clone();
                self.joined = Some(request);
            }
        }
        let view = NetView::Returning(ReturnStage::Asks);
        self.begin(role, view, NetRequest::Return);
        self.players = players;
        self.coming_back = true;
    }

    /// Gives the offered match up, which nobody then wins, and goes on to the one that was asked for
    /// in its place.
    pub fn give_up(&mut self) {
        if self.is_on() {
            return;
        }
        self.parting = None;
        if let Some(offer) = self.offer.take() {
            self.requests.push_back(match offer.place {
                Place::Here(_) => NetRequest::GiveUp,
                Place::OtherVersion(other) => NetRequest::GiveUpOther(Box::new(other)),
            });
        }
        if let Some(next) = self.next.take() {
            self.arrange(next);
        }
    }

    /// Begins to host or join as `request` says, or asks first if the player gives up the offered
    /// match for it.
    pub(super) fn arrange_or_ask(&mut self, request: NetRequest) {
        if self.offer.is_some() {
            self.ask_about(Parting::GiveUp);
            self.next = Some(request);
        } else {
            self.arrange(request);
        }
    }

    /// Shows the choices in place of the offered match, whose ticket stays.
    pub fn put_offer_aside(&mut self) {
        if let Some(offer) = &mut self.offer {
            offer.is_aside = true;
        }
    }

    /// Shows the offered match again in place of the choices.
    pub fn show_offer(&mut self) {
        if let Some(offer) = &mut self.offer {
            offer.is_aside = false;
        }
    }

    /// What the setup screen says beside its choices of the match that was put aside.
    #[must_use]
    pub fn aside_note(&self) -> Option<String> {
        let offer = self.offer.as_ref().filter(|_| !self.is_on())?;
        offer.is_aside.then(|| offer.title())
    }

    /// The name of the other player of the offered match.
    pub(super) fn offered_peer(&self) -> &str {
        let offer = self.offer.as_deref();
        offer.map_or("the other player", Offer::peer)
    }

    /// What a player who gives the offered match up should know, if the other one may not hear of it.
    pub(super) fn unheard_note(&self) -> Option<String> {
        let offer = self.offer.as_deref()?;
        let Place::OtherVersion(other) = &offer.place else {
            return None;
        };
        let peer = offer.peer();
        Some(match other.ticket() {
            Some(_) => format!(
                "If {peer}'s game is still open, it is told, but may not understand this version. \
                 Then it waits until its ten minutes are over."
            ),
            None => "The other player's game is not told: if it is still open, it waits until its \
                     ten minutes are over."
                .into(),
        })
    }

    /// What the setup screen shows in place of the choices while it offers a match to go back into.
    pub(super) fn offer_sign(&self, content: &SkirmishContent) -> Option<Sign> {
        let offer = self.offer.as_ref().filter(|_| !self.is_on())?;
        if offer.is_aside {
            return None;
        }
        let (peer, title) = (offer.peer(), offer.title());
        let ticket = match &offer.place {
            Place::Here(ticket) => ticket,
            Place::OtherVersion(other) => return Some(other_version_sign(title, other, peer)),
        };
        let setup = &ticket.setup;
        let map = find_map(setup, content).map(|map| format!("Map: {}", map.title));
        let mut lines = vec![format!(
            "Your game was closed before the match was over. It can go on if {peer}'s game is \
             still open: that one waits for you, but not longer than ten minutes."
        )];
        lines.extend(map);
        lines.push(
            "Meanwhile you can play against the computer: \"Match setup\" leaves this match as it is. If \
             you give it up, it has no winner."
                .into(),
        );
        Some(Sign {
            title,
            lines,
            buttons: &[NetButton::GoBack, NetButton::Setup, NetButton::GiveUp],
            ..Sign::default()
        })
    }

    /// Why this side did not get back into its match.
    pub(super) fn way_back_failure(&self, reason: &EndReason, detail: Option<&str>) -> Notice {
        let words = way_back_words(reason, self.peer(), detail);
        // The other one's game has said how the match ended, or their leaving ended it.
        match reason {
            EndReason::NoMatch(Some(_)) | EndReason::PeerLeft | EndReason::PeerGaveUp => {
                Notice::result(words)
            }
            _ => Notice::fault(words),
        }
    }
}

/// The sign, with `title`, of a match with `peer` that only the version of the game that wrote
/// `other` can go on with.
fn other_version_sign(title: String, other: &OtherVersion, peer: &str) -> Sign {
    let mut lines = vec![
        "It cannot go on here: this game is another version than the one you played it with."
            .into(),
    ];
    let played = other.ticket().map(|ticket| &ticket.identity.build);
    let own = build_label();
    // Two versions of one label differ in their files.
    if let Some(played) = played.filter(|&played| *played != own) {
        lines.push(format!(
            "You played it with version {played}. This is version {own}."
        ));
    }
    lines.push(format!(
        "Start the version you played it with to go back into it. It can go on if {peer}'s game is \
         still open: that one waits for you, but not longer than ten minutes."
    ));
    Sign {
        title,
        lines,
        buttons: &[NetButton::Setup, NetButton::GiveUp],
        ..Sign::default()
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

/// The title and the lines over a match with `peer` that is over for them and not yet here, with how it
/// ended if their game has told.
pub(super) fn outcome_sign(outcome: Option<Outcome>, peer: &str) -> (&'static str, Vec<String>) {
    let title = match outcome {
        Some(Outcome::Won { winner, .. }) => match winner {
            Side::Own => "Victory",
            Side::Peer => "Defeat",
        },
        Some(Outcome::Nobody(_)) | None => "The match is over",
    };
    let words = outcome.map(|outcome| outcome_words(outcome, peer));
    (title, words.into_iter().collect())
}

/// How the match with `peer` ended, as their game tells it to a player who was not there.
fn outcome_words(outcome: Outcome, peer: &str) -> String {
    let won = |winner, by| match (winner, by) {
        (Side::Own, WonBy::Destruction) => {
            format!("You won the match with {peer}. All their buildings were destroyed.")
        }
        (Side::Own, WonBy::Surrender) => {
            format!("You won the match with {peer}. They surrendered.")
        }
        (Side::Own, WonBy::Leaving) => format!("You won the match with {peer}. They left it."),
        (Side::Peer, WonBy::Destruction) => {
            format!("{peer} won the match. All your buildings were destroyed.")
        }
        (Side::Peer, WonBy::Surrender) => format!("{peer} won the match. You surrendered."),
        (Side::Peer, WonBy::Leaving) => format!("{peer} won the match. You left it."),
    };
    let minutes = OUTAGE_LIMIT.as_secs() / 60;
    match outcome {
        Outcome::Won { winner, by } => won(winner, by),
        Outcome::Nobody(why) => match why {
            NoWinner::Stalemate => format!(
                "The match with {peer} has no winner. For too long nobody mined, built or destroyed \
                 a structure."
            ),
            NoWinner::BothFell => format!(
                "The match with {peer} has no winner. You both lost your last building at the same \
                 moment."
            ),
            NoWinner::GaveUp(Side::Peer) => {
                format!("{peer} left the match before you were back. It has no winner.")
            }
            NoWinner::GaveUp(Side::Own) => {
                format!("You left the match with {peer} while it was interrupted. It has no winner.")
            }
            NoWinner::Outage => format!(
                "The match with {peer} is over and has no winner. It was interrupted for more than \
                 {minutes} minutes."
            ),
            NoWinner::Apart => format!(
                "The match with {peer} is over and has no winner. The two games no longer agreed."
            ),
            NoWinner::BothClosed => format!(
                "Your game and {peer}'s were both closed. The match cannot go on and has no winner."
            ),
        },
    }
}

/// Why a player did not get back into the match with `peer`, with whatever else is known.
fn way_back_words(reason: &EndReason, peer: &str, detail: Option<&str>) -> String {
    let what = match reason {
        EndReason::NoAnswer => format!(
            "{peer}'s game does not answer. The line may be down, or {peer} has closed the game. \
             You can try again. A match lives only while one of the two games stays open: if {peer}'s \
             was closed too, it cannot go on and nobody knows how it ended. \"Give it up\" ends it."
        ),
        EndReason::NoMatch(Some(outcome)) => outcome_words(*outcome, peer),
        EndReason::NoMatch(None) => format!(
            "You cannot go back into the match with {peer}. Their game does not know how it ended."
        ),
        EndReason::PeerLeft | EndReason::PeerGaveUp => {
            format!("{peer} left the match before you were back. It has no winner.")
        }
        EndReason::TimedOut => {
            format!("The connection to {peer} was lost for too long. The match has no winner.")
        }
        EndReason::Desync(_) => format!(
            "The two games no longer agree. The match with {peer} has no winner."
        ),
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
