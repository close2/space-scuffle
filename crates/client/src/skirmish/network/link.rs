//! Between the screens of a network match and the session that plays it.
//!
//! # Responsibility
//! [`SessionLink`] opens the socket a [`NetRequest`] asks for, puts the [`NetMatch`] in place and
//! takes it away again, starts it with the battle that was loaded for it, reports it to
//! [`NetScreens`], and keeps the [`CommandLog`] that is written when the two games part and the
//! ticket back into the match ([`super::ticket`]). For a player whose game was closed it opens the way
//! back with such a ticket ([`super::back`]).
//!
//! # How it fits
//! ```text
//! CommitSession        serve_requests, after the flow of the setup screen: a match that is left
//!                      goes together with its battle
//! PreparePresentation  report_session, once the frame's ticks have run
//!
//! NetRequest::Return   the ticket's session, on the port the closed game had. Its battle is started
//!                      behind the loading screen, which the replay of the past keeps up
//! NetRequest::Seek     the lost host is asked for at one more address ([`UdpLink::look_at`]). Once it has
//!                      answered from there, that is its address, and the ticket and the screens have it
//!                      ([`super::seeking`]). A guest who knows the host's computer by a name has that
//!                      looked up without a request, whenever the host is lost
//! ```
//!
//! # Invariants
//! - Files are digested and names looked up on a thread of their own, because each can take
//!   seconds. One that is not wanted any more is dropped with what it opened.
//! - A match the player leaves goes on saying goodbye behind the next one ([`Farewells`]). So does one
//!   they could go back into and give up, whether the other player was reached yet or not.
//! - Nothing is opened before the player asked for it.

use std::io;
use std::net::{Ipv6Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{sync_channel, Receiver, TryRecvError};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use bevy::prelude::*;
use lockstep::{
    Desync, EndReason, GuestConfig, HostConfig, Identity, Lockstep, MatchKey, Phase, ReopenError,
    ReturnStage, RulesDigest, Seat, Slug, UdpLink, MAX_PLACES,
};

use super::back::WayBack;
use super::entry::JoinAddress;
use super::seeking::Seeking;
use super::ticket::{Course, HeldTicket, OtherVersion, ReturnTicket, TicketFolder, TicketKeeper};
use super::view::{unknown_name, Role, Search, SessionReport};
use super::{NetRequest, NetScreens};
use crate::battle_pipeline::session::BattleSession;
use crate::command_log::{log_directory, CommandLog, MatchHeader};
use crate::content_identity::{identity, map_digest, ContentError};
use crate::net_match::farewells::{part_from_match, Farewells};
use crate::net_match::look_up::NameServer;
use crate::net_match::trial::{NetTrial, RoughLink};
use crate::net_match::NetMatch;
use crate::runtime_battle::loading::MatchLoad;
use crate::skirmish::match_up::fresh_seed;
use crate::skirmish::{Notice, SetupPhase, SkirmishSetup};
use crate::user_folders;
use crate::ResolvedAssetsRoot;
use sim_types::MatchResult;

/// Where a session's datagrams go.
enum Place {
    /// A guest's socket to its host.
    Joined(UdpLink),
    /// The address a host is to open. That takes no time, and an earlier match may still have it.
    Host(SocketAddr),
    /// The address a closed game had, and where its partner was last heard. The closed game may
    /// still have the port for a moment.
    Back {
        own: SocketAddr,
        peer: SocketAddr,
        /// When it was first to be opened.
        since: Instant,
    },
}

/// A session ready to be driven.
struct Opened {
    session: Lockstep,
    place: Place,
    identity: Identity,
}

/// Why no session could be opened.
#[derive(Debug, thiserror::Error)]
enum OpenError {
    #[error("The game's files cannot be compared: {0}.")]
    Content(#[from] ContentError),
    #[error(
        "UDP port {0} is already in use on this computer. Perhaps the game is open twice: close \
         the other one, or type another port."
    )]
    PortInUse(u16),
    #[error("This computer does not let the game open UDP port {0}. Type another port.")]
    PortForbidden(u16),
    #[error("UDP port {0} cannot be opened on this computer: {1}.")]
    Port(u16, #[source] io::Error),
    #[error("{0} cannot be reached: {1}.")]
    Address(String, #[source] io::Error),
    #[error("{0}")]
    UnknownName(String),
    #[error(transparent)]
    Session(#[from] lockstep::CallError),
    #[error("The map \"{0}\" is missing here, or is not the one the match is played on.")]
    OtherMap(Slug),
    #[error("No socket can be opened on this computer: {0}.")]
    Socket(#[source] io::Error),
}

impl OpenError {
    /// Why the UDP port `port` could not be opened.
    fn port(port: u16, error: io::Error) -> Self {
        match error.kind() {
            io::ErrorKind::AddrInUse => Self::PortInUse(port),
            io::ErrorKind::PermissionDenied => Self::PortForbidden(port),
            _ => Self::Port(port, error),
        }
    }
}

/// What accompanies the session of [`NetMatch`].
#[derive(Resource, Default)]
pub struct SessionLink {
    opening: Option<Mutex<Receiver<Result<Opened, OpenError>>>>,
    identity: Option<Identity>,
    /// The map of the match, by its name and digest, and whether the one here differs, once it
    /// was compared.
    compared: Option<(Slug, RulesDigest, bool)>,
    log: Option<CommandLog>,
    ticket: TicketKeeper,
    /// Whether the match has run a tick.
    has_run: bool,
    /// Ticks between an order and its effect, as last logged.
    delay: Option<u32>,
    /// The local end of the socket.
    address: Option<SocketAddr>,
    /// How long the open socket has waited for a guest.
    waited: Duration,
    /// The way back into a match, until the port of the closed game is free.
    held_up: Option<Opened>,
    /// Whether this is a way back into a match.
    is_return: bool,
    /// Where else a guest looks for its host.
    seeking: Option<Seeking>,
    /// The name this guest knows its host's computer by.
    host_name: Option<JoinAddress>,
    /// What a returning host should know if nobody answers: its guest knows it by another port.
    port_note: Option<String>,
    /// What else the screen should say about the end.
    detail: Option<String>,
}

/// `session` as the next one after the match of `key`, if there is one.
fn after(session: Lockstep, key: Option<MatchKey>) -> Lockstep {
    match key {
        Some(key) => session.again_after(key),
        None => session,
    }
}

/// Opens what `request` asks for. Runs on its own thread.
fn open(
    root: &Path,
    trial: &NetTrial,
    names: &NameServer,
    request: NetRequest,
) -> Option<Result<Opened, OpenError>> {
    Some(match request {
        NetRequest::Host(request) => (|| {
            let identity = identity(root)?;
            let config = HostConfig {
                identity: identity.clone(),
                seat: Seat {
                    slot: request.host_slot,
                    name: request.name,
                    loadout: request.loadout,
                },
                guest_slot: request.guest_slot,
                guest_loadouts: request.guest_loadouts,
                map_digest: map_digest(root, &request.map)?,
                map: request.map,
                seed: fresh_seed(),
            };
            let session = after(Lockstep::host(config, fresh_seed())?, request.last_match);
            // In IPv4 too, as `UdpLink::host` says.
            let everywhere = SocketAddr::from((Ipv6Addr::UNSPECIFIED, request.port));
            let address = trial.host_address.unwrap_or(everywhere);
            Ok(Opened {
                session,
                place: Place::Host(address),
                identity,
            })
        })(),
        NetRequest::Join(request) => (|| {
            let identity = identity(root)?;
            let config = GuestConfig {
                identity: identity.clone(),
                name: request.name,
                loadout: request.loadout,
            };
            let address = &request.address;
            let unreachable = |error| OpenError::Address(address.to_string(), error);
            let places = names.places(&address.host, address.port);
            let places = places.map_err(|error| {
                if !address.is_name() {
                    return unreachable(error);
                }
                // Without the name, which may be that of the other player's home.
                warn!("The name of the other computer was not found: {error}");
                OpenError::UnknownName(unknown_name(&address.host))
            })?;
            let socket = UdpLink::join(&places[..]).map_err(unreachable)?;
            Ok(Opened {
                session: after(Lockstep::join(config, fresh_seed()), request.last_match),
                place: Place::Joined(socket),
                identity,
            })
        })(),
        NetRequest::Answer { .. }
        | NetRequest::Return(_)
        | NetRequest::Seek(_)
        | NetRequest::GiveUp(_)
        | NetRequest::GiveUpOther(_)
        | NetRequest::SetPaused(_)
        | NetRequest::Decline
        | NetRequest::StopLooking
        | NetRequest::Leave => return None,
    })
}

/// The session back into the match of `ticket`. Runs on its own thread.
fn open_return(root: &Path, ticket: &ReturnTicket) -> Result<Opened, OpenError> {
    let map = &ticket.setup.map;
    if map_digest(root, map).ok() != Some(ticket.setup.map_digest) {
        return Err(OpenError::OtherMap(map.clone()));
    }
    Ok(Opened {
        session: ticket.session(fresh_seed())?,
        place: Place::Back {
            own: ticket.own,
            peer: ticket.peer,
            since: Instant::now(),
        },
        identity: ticket.identity.clone(),
    })
}

impl SessionLink {
    /// Begins to open what `request` asks for, in place of whatever was there.
    fn begin(
        &mut self,
        root: PathBuf,
        (trial, names): (NetTrial, NameServer),
        request: NetRequest,
    ) {
        self.ticket.discard();
        *self = Self::default();
        if let NetRequest::Join(request) = &request {
            self.host_name = Some(request.address.clone()).filter(JoinAddress::is_name);
        }
        self.open_with(move || open(&root, &trial, &names, request));
    }

    /// Begins the way back into the match of `held`, in place of whatever was there. The host is looked
    /// for at `sought` too.
    fn begin_return(
        &mut self,
        root: PathBuf,
        held: HeldTicket,
        (sought, names): (Option<JoinAddress>, &NameServer),
    ) {
        self.ticket.discard();
        let ticket = held.ticket().clone();
        *self = Self {
            ticket: TicketKeeper::carrying(held),
            is_return: true,
            host_name: ticket.host_name.clone(),
            ..Self::default()
        };
        self.open_with(move || Some(open_return(&root, &ticket)));
        if let Some(address) = sought {
            self.seek(address, names);
        }
    }

    /// Begins to look for the lost host at `address` too, in place of any other. Looks it up at once if
    /// that is where it is looked for already.
    fn seek(&mut self, address: JoinAddress, names: &NameServer) {
        match &mut self.seeking {
            Some(seeking) if *seeking.address() == address => seeking.look_again(names),
            _ => self.seeking = Some(Seeking::new(address, names)),
        }
    }

    /// Has `net` ask for its lost host at the sought address whenever that has been looked up, after a
    /// frame that took `elapsed`. That is the name of the host's computer, if it has one, until the player
    /// types another address. Says how the search stands and where, and that the host is there once it is
    /// heard from there.
    fn follow_search(
        &mut self,
        net: &mut NetMatch,
        elapsed: Duration,
        names: &NameServer,
    ) -> Option<(Search, JoinAddress)> {
        let peer = net.peer_address();
        if net.is_peer_lost() {
            if self.seeking.is_none() {
                let name = self.host_name.clone();
                self.seeking = name.map(|name| Seeking::new(name, names));
            }
            let seeking = self.seeking.as_mut()?;
            if let Some(places) = seeking.follow(elapsed, peer, names) {
                net.look_at(places);
            }
            return Some((seeking.stage(), seeking.address().clone()));
        }
        // How it stood at the end is a part of why there was no way back.
        if net.end_reason().is_some() {
            return None;
        }
        let found = self.seeking.take().filter(|it| it.leads_to(peer))?;
        let address = found.address().clone();
        self.host_name = Some(address.clone()).filter(JoinAddress::is_name);
        // The host may have been found in another family, from another port.
        self.address = net.address_towards_peer().or(self.address);
        Some((Search::Found, address))
    }

    /// What a returning host should know while it looks for its guest with `net`.
    fn port_note(&self, net: &NetMatch) -> Option<&str> {
        self.port_note.as_deref().filter(|_| net.is_looking())
    }

    /// What a player should know whose way back has met no answer.
    fn unanswered_note(&self) -> Option<String> {
        let unknown = self
            .seeking
            .as_ref()
            .filter(|it| it.stage() == Search::Unknown);
        let unknown = unknown.map(|it| unknown_name(&it.address().host));
        self.port_note.clone().or(unknown)
    }

    /// Runs `open` on a thread of its own.
    fn open_with(
        &mut self,
        open: impl FnOnce() -> Option<Result<Opened, OpenError>> + Send + 'static,
    ) {
        let (sender, receiver) = sync_channel(1);
        self.opening = Some(Mutex::new(receiver));
        std::thread::spawn(move || {
            if let Some(opened) = open() {
                // Nobody listens when the player has given up meanwhile.
                let _ = sender.send(opened);
            }
        });
    }

    /// The local end of the socket, as long as a session is on. Its port may be the operating
    /// system's choice.
    #[must_use]
    pub const fn address(&self) -> Option<SocketAddr> {
        self.address
    }

    /// The file of the ticket back into the match, as long as there is one.
    pub(super) fn ticket_path(&self) -> Option<&Path> {
        self.ticket.held().map(HeldTicket::path)
    }

    /// Has the partner told, of whom `net` hears nothing, that this player leaves their match, as far as
    /// the goodbye of `net` does not do it.
    fn tell_left(&self, net: Option<&NetMatch>, farewells: &mut Farewells, names: &NameServer) {
        // No session tells the partner of a player who leaves before there was one.
        if let (None, Some(ticket)) = (net, self.ticket.unheard()) {
            tell_given_up(ticket, farewells);
        }
        // The goodbye is repeated only where the host was last heard.
        let is_lost = net.is_none_or(|net| {
            net.outage_left().is_some() || net.coming_back_stage() == Some(ReturnStage::Asks)
        });
        let sought = self.ticket.held().zip(self.seeking.as_ref());
        if let Some((held, seeking)) = sought.filter(|_| is_lost) {
            tell_given_up_at(held.ticket(), (seeking.address(), names), farewells);
        }
    }

    /// Has the setup screen offer the match again that this side has looked for.
    fn hand_back(&mut self, back: &mut WayBack) {
        match self.ticket.give_back() {
            Some(held) => back.put_back(held),
            None => back.look_again(),
        }
    }

    /// How long the other player's game may still wait for this side, which looks for it. Ends the search
    /// of `net` once that time is over.
    fn follow_wait(&self, net: &mut NetMatch) -> Option<Duration> {
        let held = self.ticket.held().filter(|_| net.is_looking())?;
        let left = held.time_left()?;
        if left.is_zero() {
            net.stop_looking();
        }
        Some(left)
    }

    /// Ends whatever is there, and writes the match down if every match is recorded.
    fn close(&mut self, trial: &NetTrial) {
        self.write_down(None, trial);
        self.ticket.discard();
        *self = Self::default();
    }

    /// Keeps the ticket back into the match of `net` up to date with a frame that took `elapsed`.
    fn follow_ticket(
        &mut self,
        net: &mut NetMatch,
        battle: &BattleSession,
        folder: Option<&TicketFolder>,
        elapsed: Duration,
    ) {
        let is_decided = || battle.frames.presented().match_result != MatchResult::InProgress;
        // A partner that was not reached may be reached later.
        let is_unheard = matches!(net.end_reason(), Some(EndReason::NoAnswer));
        let course = if net.carrier_error().is_some() || is_unheard {
            Course::Lost
        } else if net.is_returning() {
            Course::Returning {
                heard: net.coming_back_stage() != Some(ReturnStage::Asks),
            }
        } else if net.end_reason().is_some() || (net.is_started() && is_decided()) {
            Course::Over
        } else if self.has_run {
            Course::Runs {
                interrupted: net.outage_left().is_some(),
            }
        } else {
            Course::Ahead
        };
        let (identity, address) = (self.identity.as_ref(), self.address);
        let host_name = self.host_name.as_ref();
        self.ticket.follow(folder, course, elapsed, || {
            let setup = net.setup()?.clone();
            let is_host = net.local_slot()? == setup.host.slot;
            Some(ReturnTicket {
                identity: identity?.clone(),
                role: if is_host { Role::Host } else { Role::Guest },
                own: address?,
                peer: net.peer_address()?,
                host_name: host_name.cloned(),
                setup,
                key: net.match_key()?,
            })
        });
    }

    /// Writes the record of a match that is over, if it is wanted, and says where it is.
    fn write_down(&mut self, desync: Option<Desync>, trial: &NetTrial) {
        let Some(log) = self.log.take() else {
            return;
        };
        let directory = match (&trial.record_to, desync) {
            (Some(directory), _) => Ok(directory.clone()),
            (None, Some(_)) => log_directory(),
            (None, None) => return,
        };
        let written = directory.and_then(|directory| log.write(&directory, desync));
        let detail = match written {
            Ok(path) => format!("The match is recorded in {}", user_folders::shown(&path)),
            Err(error) => format!("The match could not be recorded: {error}"),
        };
        info!("{detail}");
        self.detail = Some(detail);
    }

    /// What has been opened, once it is.
    fn opened(&mut self) -> Option<Opened> {
        if let Some(opened) = self.held_up.take() {
            return Some(opened);
        }
        let receiver = self.opening.as_mut()?.get_mut().ok()?;
        match receiver.try_recv() {
            Err(TryRecvError::Empty) => return None,
            Ok(Ok(opened)) => {
                self.opening = None;
                return Some(opened);
            }
            Ok(Err(error)) => self.detail = Some(error.to_string()),
            Err(TryRecvError::Disconnected) => {
                self.detail = Some("The session could not be opened.".into());
            }
        }
        self.opening = None;
        None
    }

    /// The socket of a closed game's place in its match, or `None` while that game may still have
    /// it. If something else has it, this side speaks from another port, which a guest may, and a
    /// host whose guest is in the same network.
    fn reopen(
        &mut self,
        [own, peer]: [SocketAddr; 2],
        since: Instant,
        farewells: &mut Farewells,
    ) -> Option<Result<UdpLink, OpenError>> {
        // An earlier try may have it.
        farewells.let_go(own);
        let error = match UdpLink::reopen(own, peer, since.elapsed()) {
            Ok(socket) => return Some(Ok(socket)),
            Err(ReopenError::Held(_)) => return None,
            Err(error) => error,
        };
        warn!("The way back into the match starts from another port: {error}");
        self.port_note = Some(format!(
            "UDP port {} could not be opened again on this computer, perhaps because another \
             program has it. Outside your home network nobody is reached without it.",
            own.port()
        ));
        Some(UdpLink::join(peer).map_err(OpenError::Socket))
    }

    /// The match of what has been opened, with its socket. `None` if there is none, or not yet.
    fn connect(
        &mut self,
        opened: Opened,
        trial: &NetTrial,
        farewells: &mut Farewells,
    ) -> Option<NetMatch> {
        farewells.forget_returning();
        let socket = match opened.place {
            Place::Joined(socket) => socket,
            Place::Host(address) => match farewells.host(address) {
                Ok(socket) => socket,
                Err(error) => {
                    self.detail = Some(OpenError::port(address.port(), error).to_string());
                    return None;
                }
            },
            Place::Back { own, peer, since } => match self.reopen([own, peer], since, farewells) {
                Some(Ok(socket)) => socket,
                Some(Err(error)) => {
                    self.detail = Some(error.to_string());
                    self.ticket.leave_behind();
                    return None;
                }
                None => {
                    self.held_up = Some(opened);
                    return None;
                }
            },
        };
        self.identity = Some(opened.identity);
        self.address = socket.local_address().ok();
        Some(if trial.is_rough() {
            let rough = RoughLink::new(socket, trial, fresh_seed());
            NetMatch::new(opened.session, rough)
        } else {
            NetMatch::new(opened.session, socket)
        })
    }

    /// Begins `net` in the battle that was loaded for it.
    fn start(&mut self, net: &mut NetMatch, battle: &BattleSession) {
        if let Err(error) = net.start(battle) {
            self.detail = Some(format!("{error}."));
            net.decline();
            return;
        }
        let parts = (self.identity.as_ref(), net.local_slot(), net.setup());
        if let ((Some(identity), Some(local), Some(setup)), Some(world)) = (parts, battle.world()) {
            self.log = Some(CommandLog::new(MatchHeader {
                build: identity.build.clone(),
                rules: identity.rules,
                local,
                setup: setup.clone(),
                start_checksum: world.last_checksum(),
            }));
        }
    }

    /// Compares the map of the match with the one here. A guest that asks on may hear of another
    /// match, when the host has gone back to the setup screen and waits again.
    fn compare_map(&mut self, phase: Phase<'_>, root: &Path) {
        let (Phase::Asking(setup) | Phase::Loading(setup)) = phase else {
            return;
        };
        let known = |(map, digest, _): &(Slug, RulesDigest, bool)| {
            *map == setup.map && *digest == setup.map_digest
        };
        if !self.compared.as_ref().is_some_and(known) {
            // A map that is not here at all is found missing by its name.
            let here = map_digest(root, &setup.map).ok();
            let differs = here.is_some_and(|digest| digest != setup.map_digest);
            self.compared = Some((setup.map.clone(), setup.map_digest, differs));
        }
    }

    /// Adds the frame's ticks to the record, and writes it down once the match is over.
    fn record(&mut self, net: &NetMatch, battle: &BattleSession, trial: &NetTrial) {
        // The ticks of the past that are run again are recorded too.
        self.has_run |= !net.ran().is_empty() && !net.is_returning();
        if let Some(log) = &mut self.log {
            for tick in net.ran() {
                log.record(&tick.bundle.commands, tick.checksum);
            }
        }
        match net.end_reason() {
            Some(EndReason::Desync(desync)) => {
                if let (Some(log), Some(world)) = (&mut self.log, battle.world()) {
                    log.note_world(world);
                }
                self.write_down(Some(*desync), trial);
            }
            Some(_) => self.write_down(None, trial),
            None => {}
        }
    }
}

/// Has the partner in the match of `ticket` told that this player does not come back.
fn tell_given_up(ticket: &ReturnTicket, farewells: &mut Farewells) {
    if let Some(farewell) = ticket.giving_up() {
        farewells.give_up([ticket.own, ticket.peer], farewell);
    }
}

/// Has a host who may have moved to `address` told the same there.
fn tell_given_up_at(
    ticket: &ReturnTicket,
    (address, names): (&JoinAddress, &NameServer),
    farewells: &mut Farewells,
) {
    let each = (0..MAX_PLACES).filter_map(|_| ticket.giving_up()).collect();
    farewells.give_up_at([ticket.own, ticket.peer], address.look_up(names), each);
}

/// Gives up the match of a ticket that only another version of the game can use, and returns why
/// that was not possible. Telling the other player is safe whatever version they have: a game that
/// speaks another version of the protocol does not listen, and waits on.
fn give_up_other(other: &OtherVersion, farewells: &mut Farewells) -> Option<String> {
    if !other.discard() {
        return Some(
            "The match was not given up: another copy of the game is back in it, or it is over."
                .into(),
        );
    }
    if let Some(ticket) = other.ticket() {
        tell_given_up(ticket, farewells);
    }
    None
}

/// Does what the player asked, and moves the session on to its battle.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
#[expect(
    clippy::too_many_arguments,
    reason = "each Bevy system parameter is a separate declared data dependency"
)]
pub(in crate::skirmish) fn serve_requests(
    mut commands: Commands<'_, '_>,
    mut screens: ResMut<'_, NetScreens>,
    mut link: ResMut<'_, SessionLink>,
    mut net: Option<ResMut<'_, NetMatch>>,
    mut setup: ResMut<'_, SkirmishSetup>,
    load: Res<'_, MatchLoad>,
    battle: Res<'_, BattleSession>,
    (root, trial): (Res<'_, ResolvedAssetsRoot>, Res<'_, NetTrial>),
    (mut farewells, mut back): (ResMut<'_, Farewells>, ResMut<'_, WayBack>),
    names: Res<'_, NameServer>,
) {
    let mut is_parting = false;
    while let Some(request) = screens.take_request() {
        match request {
            NetRequest::Host(_) | NetRequest::Join(_) => {
                let from = (trial.clone(), names.clone());
                link.begin(root.as_path().to_path_buf(), from, request);
            }
            NetRequest::Seek(address) => link.seek(address, &names),
            NetRequest::Return(sought) => match back.take() {
                Some(held) => {
                    link.begin_return(root.as_path().to_path_buf(), held, (sought, &names));
                }
                // The screens offer a match only while its ticket is there.
                None => link.detail = Some("The ticket back into it is gone.".into()),
            },
            NetRequest::GiveUp(sought) => {
                if let Some(held) = back.take() {
                    tell_given_up(held.ticket(), &mut farewells);
                    if let Some(address) = sought {
                        tell_given_up_at(held.ticket(), (&address, &names), &mut farewells);
                    }
                    held.discard();
                }
            }
            NetRequest::GiveUpOther(other) => {
                setup.notice = give_up_other(&other, &mut farewells).map(Notice::fault);
            }
            NetRequest::Answer { question, yes } => {
                if let Some(net) = &mut net {
                    net.answer(question, yes);
                }
            }
            NetRequest::SetPaused(paused) => {
                if let Some(Err(error)) = net.as_mut().map(|net| net.set_paused(paused)) {
                    warn!("The match goes on: {error}");
                }
            }
            NetRequest::StopLooking => {
                if let Some(net) = &mut net {
                    net.stop_looking();
                }
                link.hand_back(&mut back);
                link.close(&trial);
                commands.queue(part_from_match);
                net = None;
                is_parting = true;
            }
            NetRequest::Decline | NetRequest::Leave => {
                if let (NetRequest::Decline, Some(net)) = (&request, &mut net) {
                    net.decline();
                }
                if link.is_return {
                    back.look_again();
                }
                link.tell_left(net.as_deref(), &mut farewells, &names);
                link.close(&trial);
                // It tells the other side until that has heard it.
                commands.queue(part_from_match);
                net = None;
                is_parting = true;
            }
        }
    }
    if is_parting {
        // The match that was left has its port until this frame's commands are carried out, and the
        // next session may be for the same one.
        return;
    }
    if let Some(opened) = link.opened() {
        if let Some(net) = link.connect(opened, &trial, &mut farewells) {
            commands.insert_resource(net);
        }
        return;
    }
    let Some(net) = &mut net else {
        return;
    };
    let is_closed = setup.phase() == SetupPhase::Closed;
    let is_ready = match net.phase() {
        Phase::Loading(_) => is_closed && !load.covers_window(),
        // The past is run again behind the loading screen.
        Phase::Replaying(_) => is_closed && !load.is_preparing() && !net.is_started(),
        _ => false,
    };
    if is_ready && screens.is_on() {
        link.start(net, &battle);
    }
}

/// Keeps a match that its player comes back into covered as long as `net` runs its past again.
fn cover_the_past(net: &NetMatch, load: &mut MatchLoad) {
    match (net.phase(), net.coming_back_stage()) {
        (Phase::Replaying(_), Some(ReturnStage::Replays { done, of })) => {
            load.note_catch_up(Some((done, of)));
        }
        (Phase::Playing(_), _) => load.note_catch_up(None),
        // A match that has ended meanwhile is put away with its cover.
        _ => {}
    }
}

/// Tells the screens how the session stands after the frame's ticks.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
#[expect(
    clippy::too_many_arguments,
    reason = "each Bevy system parameter is a separate declared data dependency"
)]
pub(in crate::skirmish) fn report_session(
    mut screens: ResMut<'_, NetScreens>,
    mut link: ResMut<'_, SessionLink>,
    net: Option<ResMut<'_, NetMatch>>,
    battle: Res<'_, BattleSession>,
    mut load: ResMut<'_, MatchLoad>,
    (root, trial): (Res<'_, ResolvedAssetsRoot>, Res<'_, NetTrial>),
    folder: Option<Res<'_, TicketFolder>>,
    (time, names): (Res<'_, Time<Real>>, Res<'_, NameServer>),
) {
    let Some(mut net) = net else {
        if link.opening.is_none() && link.detail.is_some() {
            screens.observe(&SessionReport {
                phase: Phase::Ended(&EndReason::Left),
                wait: None,
                has_ticked: false,
                outage_left: None,
                gone_hint: None,
                coming_back: None,
                since: Duration::ZERO,
                pause_left: Duration::ZERO,
                peer_pause_left: Duration::ZERO,
                countdown_left: Duration::ZERO,
                waited: Duration::ZERO,
                question: None,
                last_guest: None,
                search: None,
                waits_left: None,
                peer_is_near: false,
                map_differs: false,
                detail: link.detail.as_deref(),
            });
        }
        return;
    };
    cover_the_past(&net, &mut load);
    link.record(&net, &battle, &trial);
    let search = link.follow_search(&mut net, time.delta(), &names);
    let waits_left = link.follow_wait(&mut net);
    link.follow_ticket(&mut net, &battle, folder.as_deref(), time.delta());
    if matches!(net.phase(), Phase::Waiting) {
        link.waited += time.delta();
    }
    let delay = net.input_delay();
    if let Some(ticks) = delay.filter(|_| delay != link.delay) {
        link.delay = delay;
        info!("Orders take effect after {ticks} ticks");
    }
    link.compare_map(net.phase(), root.as_path());
    if let (None, Some(error)) = (&link.detail, net.carrier_error()) {
        link.detail = Some(format!("{error}."));
    }
    if net.rejoin_error().is_some() {
        let why = "This computer did not get the same match as the other one.";
        link.detail = Some(why.into());
    }
    if let Some(EndReason::NoAnswer) = net.end_reason() {
        if let Some(note) = link.unanswered_note() {
            link.detail = Some(note);
        }
    }
    let surrender = net
        .local_slot()
        .and_then(|slot| battle.commands.pending_surrender(slot.id()));
    screens.note_surrender(surrender.is_some());
    let peer_is_near = net.is_peer_near();
    screens.observe(&SessionReport {
        phase: net.phase(),
        wait: net.wait(),
        has_ticked: net.has_ticked(),
        outage_left: net.outage_left(),
        gone_hint: net.gone_hint(),
        coming_back: net.coming_back_stage(),
        since: time.delta(),
        pause_left: net.pause_left().unwrap_or_default(),
        peer_pause_left: net.peer_pause_left().unwrap_or_default(),
        countdown_left: net.countdown_left().unwrap_or_default(),
        waited: link.waited,
        question: net.question(),
        last_guest: net.last_guest(),
        search: search.as_ref().map(|(search, at)| (*search, at)),
        waits_left,
        peer_is_near,
        map_differs: link
            .compared
            .as_ref()
            .is_some_and(|(_, _, differs)| *differs),
        detail: link.detail.as_deref().or_else(|| link.port_note(&net)),
    });
}

/// Writes down a match that the program's end cuts short, if every match is recorded, and leaves
/// its ticket if the other player could not hear the goodbye. An end without [`AppExit`] is left to
/// the [`TicketKeeper`].
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
pub(in crate::skirmish) fn close_at_exit(
    exits: EventReader<'_, '_, AppExit>,
    mut link: ResMut<'_, SessionLink>,
    trial: Res<'_, NetTrial>,
) {
    if !exits.is_empty() {
        link.ticket.close();
        link.close(&trial);
    }
}
