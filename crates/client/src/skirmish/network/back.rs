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
//! nobody answers         this side looks on until the other player's game cannot wait any longer, by the time
//!                        the ticket was last touched. The sign says how long that is ([`Looking`])
//! Cancel                 the ticket stays, and the match is offered again. The other player hears nothing
//! another address typed  a guest's game asks there too, beside the address it knows ([`super::link`]). A name
//!                        is looked up again in any case. A wrong one costs nothing: the ticket keeps the old
//!                        address until the host has answered from another one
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
use std::time::Duration;

use bevy::prelude::*;
use lockstep::{EndReason, NoWinner, Outcome, ReturnStage, Side, Slug, WonBy};

use super::entry::{EntryError, HostRequest, JoinAddress, JoinRequest};
use super::names::Players;
use super::parting::Parting;
use super::ticket::{HeldTicket, OtherVersion, ReturnTicket, TicketFolder};
use super::view::{self, find_map, NetButton, NetView, Outage, Role, Search, SessionReport, Sign};
use super::{NetRequest, NetScreens};
use crate::battle_hud::model::write_clock;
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

    /// Has `held` offered again, which was [taken](Self::take) for a try.
    pub(super) fn put_back(&mut self, held: HeldTicket) {
        self.held = Some(held);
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

/// How long nobody answers before the screen says what may keep the two apart.
const UNANSWERED_NOTICE: Duration = Duration::from_secs(15);

/// What the player reads while this side looks for the other one, besides how far it is.
#[derive(Debug, Default)]
pub(super) struct Looking {
    /// How long nobody has answered.
    lasts: Duration,
    /// Longest time the other player's game may still wait.
    left: Option<Duration>,
    /// What else the player should know.
    note: Option<String>,
}

impl Looking {
    /// Takes in what the session says on a frame.
    pub(super) fn follow(&mut self, report: &SessionReport<'_>) {
        self.lasts += report.since;
        self.left = report.waits_left;
        if self.note.as_deref() != report.detail {
            self.note = report.detail.map(str::to_owned);
        }
    }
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
            screens.offer(held.ticket());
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
        let known = || self.peer.into();
        JoinRequest {
            name: guest.name.clone(),
            address: self.host_name.clone().unwrap_or_else(known),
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

    /// Offers the match of `ticket`. What was typed for it before stays, so that it can be corrected.
    pub(super) fn offer(&mut self, ticket: &ReturnTicket) {
        if self.typed_for != Some(ticket.key) {
            self.typed_for = Some(ticket.key);
            self.host_address = ticket.joined().address.to_string();
        }
        self.offer = Some(Box::new(Offer::of(ticket)));
    }

    /// Goes back into the offered match. A guest asks for its host at the typed address too.
    ///
    /// # Errors
    /// Says what is wrong with that address. The match is still offered then.
    pub fn go_back(&mut self, content: &SkirmishContent) -> Result<(), EntryError> {
        if self.is_on() {
            return Ok(());
        }
        let sought = self.offered_place()?;
        let is_here = |offer: &mut Box<Offer>| matches!(offer.place, Place::Here(_));
        let Some(Offer {
            place: Place::Here(ticket),
            players,
            ..
        }) = self.offer.take_if(is_here).map(|offer| *offer)
        else {
            return Ok(());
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
        self.begin(role, view, NetRequest::Return(sought));
        self.players = players;
        self.coming_back = true;
        Ok(())
    }

    /// Ends the search for the other player of the match this player wants back into, which is offered
    /// again.
    pub fn stop_looking(&mut self) {
        if self.is_coming_back() {
            self.close(NetRequest::StopLooking);
        }
    }

    /// The sign of a player on the way back into a match, who is at `stage` of it.
    pub(super) fn returning_sign(&self, stage: ReturnStage) -> Sign {
        let peer = self.peer();
        if stage != ReturnStage::Asks {
            // Once it is here, the loading screen comes at once.
            return Sign {
                title: "Fetching the match".into(),
                lines: vec![format!(
                    "{peer}'s game tells yours what has happened so far."
                )],
                buttons: &[NetButton::Leave],
                ..Sign::default()
            };
        }
        let Looking { lasts, left, note } = &self.looking;
        let mut lines = vec![format!(
            "Asking {peer}'s game to let you back into the match."
        )];
        if let Some(left) = left {
            let mut wait = format!("If {peer}'s game is still open, it waits for you for up to ");
            write_clock(&mut wait, view::whole_seconds(*left));
            wait.push_str(" more. This one looks for it until then, or until you cancel.");
            lines.push(wait);
        }
        let search = self.search.as_ref();
        lines.extend(search.and_then(|(search, at)| view::search_line(*search, peer, at)));
        if *lasts >= UNANSWERED_NOTICE {
            lines.push(format!(
                "Nobody has answered yet. The line may be down, or {peer} has closed the game: if theirs \
                 was closed too, the match cannot go on."
            ));
            match self.role {
                Some(Role::Host) if !self.peer_is_near => lines.push(view::own_move_line(peer)),
                Some(Role::Guest) => lines.push(format!(
                    "If {peer}'s address has changed, ask {peer} for the new one, press \"Cancel\" and type it \
                     into the field."
                )),
                _ => {}
            }
        }
        lines.extend(note.clone());
        Sign {
            title: format!("Looking for {peer}"),
            lines,
            buttons: &[NetButton::Cancel],
            ..Sign::default()
        }
    }

    /// Where to look for the host of the offered match besides the place of its ticket, by what the
    /// player typed.
    fn offered_place(&self) -> Result<Option<JoinAddress>, EntryError> {
        match self.offer.as_deref().map(|offer| &offer.place) {
            Some(Place::Here(ticket)) if ticket.role == Role::Guest => {
                self.typed_place(&ticket.joined().address)
            }
            _ => Ok(None),
        }
    }

    /// Where to look for a host that is known at `known`, if what the player typed leads anywhere else. A
    /// name may do so without having been changed.
    fn typed_place(&self, known: &JoinAddress) -> Result<Option<JoinAddress>, EntryError> {
        // An address within the home network, as it is shown, is none that could be typed.
        if self.host_address.trim() == known.to_string() {
            return Ok(Some(known.clone()).filter(JoinAddress::is_name));
        }
        JoinAddress::parse_at(&self.host_address, known.port).map(Some)
    }

    /// Asks for the lost host of a running match at the typed address too.
    pub fn seek(&mut self) {
        let typed = JoinAddress::parse_at(&self.host_address, self.address.port);
        self.address_fault = typed.as_ref().err().cloned();
        if let (Ok(address), true) = (typed, self.is_on()) {
            self.search = Some((Search::Asked, address.clone()));
            self.requests.push_back(NetRequest::Seek(address));
        }
    }

    /// Takes in how the search for the host stands, and where. Where it was found is its address from
    /// then on, also for the next match with the same player.
    pub(super) fn follow_search(&mut self, search: Option<(Search, &JoinAddress)>, is_heard: bool) {
        let before = self.search.as_ref().map(|(stage, at)| (*stage, at));
        if search != before {
            self.search = search.map(|(stage, at)| (stage, at.clone()));
        }
        if let Some((Search::Found, address)) = search {
            self.host_address = address.to_string();
            self.entry.address.clone_from(&self.host_address);
            if let Some(joined) = &mut self.joined {
                joined.address = address.clone();
            }
            self.address = address.clone();
        }
        if is_heard {
            self.address_fault = None;
        }
    }

    /// Adds to the `sign` of a match that stands still what to do if the host has a new address, once
    /// `outage` has lasted for a while.
    pub(super) fn add_move(&self, sign: &mut Sign, outage: Outage) {
        if !outage.may_have_moved() {
            return;
        }
        let peer = self.peer();
        match self.role {
            Some(Role::Guest) => {
                let search = self.search.as_ref();
                let fault = self.address_fault.as_ref().map(ToString::to_string);
                sign.lines.extend(fault.or_else(|| {
                    search.and_then(|(search, at)| view::search_line(*search, peer, at))
                }));
                // The field follows.
                let is_named = search.is_some_and(|(_, at)| at.is_name());
                sign.lines.push(view::host_move_line(peer, is_named));
                sign.field = Some(view::host_field(peer));
                sign.buttons = if sign.buttons.contains(&NetButton::Resume) {
                    &[NetButton::Resume, NetButton::Seek, NetButton::Leave]
                } else {
                    &[NetButton::Seek, NetButton::Leave]
                };
            }
            Some(Role::Host) if !self.peer_is_near => {
                // What becomes of a match that is left stays last.
                let last = sign.lines.len().saturating_sub(1);
                sign.lines.insert(last, view::own_move_line(peer));
            }
            _ => {}
        }
    }

    /// Gives the offered match up, which nobody then wins, and goes on to the one that was asked for
    /// in its place. A guest's host is told at the typed address too, if it is one.
    pub fn give_up(&mut self) {
        if self.is_on() {
            return;
        }
        self.parting = None;
        let sought = self.offered_place().ok().flatten();
        if let Some(offer) = self.offer.take() {
            self.requests.push_back(match offer.place {
                Place::Here(_) => NetRequest::GiveUp(sought),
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
        let is_guest = ticket.role == Role::Guest;
        if is_guest {
            lines.push(format!(
                "If {peer}'s address has changed since then, ask {peer} for the new one and type it here. The \
                 one from before is asked too."
            ));
        }
        Some(Sign {
            title,
            lines,
            field: is_guest.then(|| view::host_field(peer)),
            buttons: &[NetButton::GoBack, NetButton::Setup, NetButton::GiveUp],
            ..Sign::default()
        })
    }

    /// Why this side did not get back into its match.
    pub(super) fn way_back_failure(&self, reason: &EndReason, detail: Option<&str>) -> Notice {
        let words = way_back_words(reason, self.role, self.peer(), detail);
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

/// How the match with `peer` ended, as their game tells it to a player who was not there. This side cannot
/// check a defeat, so the words say whose word it is.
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
            format!(
                "{peer}'s game says that {peer} won the match: all your buildings were destroyed."
            )
        }
        (Side::Peer, WonBy::Surrender) => {
            format!("{peer}'s game says that {peer} won the match: you surrendered.")
        }
        (Side::Peer, WonBy::Leaving) => {
            format!("{peer}'s game says that {peer} won the match: you left it.")
        }
    };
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
            // Their game does not say for how long: one that had not run the first tick waited less than
            // [`lockstep::OUTAGE_LIMIT`].
            NoWinner::Outage => format!(
                "The match with {peer} is over and has no winner. It was interrupted for too long."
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

/// Why a player, who is `role`, did not get back into the match with `peer`, with whatever else is known.
fn way_back_words(
    reason: &EndReason,
    role: Option<Role>,
    peer: &str,
    detail: Option<&str>,
) -> String {
    let moved = match role {
        Some(Role::Host) => format!(
            "If your internet address has changed and {peer} joined by a number, tell {peer} the new one: \
             they can type it into their game."
        ),
        _ => format!("If {peer}'s address has changed, ask {peer} for the new one and type it into the field."),
    };
    let what = match reason {
        EndReason::NoAnswer => format!(
            "{peer}'s game does not answer. The line may be down, or {peer} has closed the game. \
             You can try again. {moved} A match lives only while one of the two games stays open: if {peer}'s \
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
