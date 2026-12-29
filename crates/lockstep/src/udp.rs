//! A session's datagrams over a UDP port.
//!
//! # Responsibility
//! [`UdpLink`] owns a port, open in IPv4, IPv6 or both ([`Sockets`]), and moves datagrams between it
//! and a [`Lockstep`]. It adds nothing to them. It outlives a session: the [`Farewell`]s of earlier
//! ones go on over the same port, alone or beside the next session, because their peers know no
//! other address.
//!
//! # Why UDP
//! TCP resends a lost segment after a round trip or more and holds back everything behind it, so
//! one loss stops the match. The session repeats what is unconfirmed in every datagram and needs
//! neither the order nor the repeats of TCP.
//!
//! # Invariants
//! - A host answers whoever writes to it until the session accepts a guest. From then on each side
//!   writes to one address only. It changes when a datagram from another one proves to be the
//!   peer's ([`Lockstep::receive_from_elsewhere`]). No other sender is believed, and none is
//!   answered but a guest that asks for a match ([`Lockstep::answer_elsewhere`]).
//! - A host answers from the address of its own that its guest writes to, which is the only one the
//!   guest's router lets in ([`Way`]). It follows what the session takes for the guest's, never a stranger.
//!   A guest leaves its own address to the system: the host's router lets in any, and so the match
//!   follows a guest at once who changes from one network to another. A farewell answers the way it was
//!   last spoken to, on either side.
//! - While the match is interrupted a host writes from the system's choice too: its old address may
//!   still be there and lead nowhere, such as that of a cable just pulled.
//! - A guest that knows its host by several addresses asks at all of them until one shows that the host
//!   is there, and writes to that one alone from then on. Nonsense from another one settles nothing.
//! - A peer that is not heard may be asked for at further addresses, which its player has told in another
//!   way ([`UdpLink::look_at`]). They get what the known address gets, and none of them takes its place
//!   before the peer has proved to be there, so a wrong one costs nothing.
//! - A session on the way back into a match takes nobody for its partner who has not proved it,
//!   whether it knows the partner's address or not ([`UdpLink::reopen`]).
//! - A port is never shared with another program on purpose: no socket here asks to reuse an address.
//! - While a match with a peer in the same home network is interrupted, a [`Knock`] finds out
//!   whether anything listens at the peer's port. What it hears changes no session's course.
//! - Without a session nobody is answered but the peers of the farewells, among them a guest that
//!   asks its last host for another match and shows that it is the one, and a player who wants to
//!   come back into an earlier match, or give it up, and shows that it was theirs.
//! - A datagram of an earlier session goes to its farewell and never reaches the current one. The
//!   session's tag tells them apart, not the address.
//! - No call blocks, and each reads a bounded number of datagrams.
//! - UDP may lose any datagram, so an error of the socket is one more loss unless the socket can
//!   never work again ([`is_final`]). The session's limits on silence judge the rest.
//! - A missing permission is final only until the peer was heard ([`is_barred`]): a player who may
//!   not use the network at all reads so at once, and a firewall or a VPN that loads its rules anew
//!   in the middle of a match is an interruption like any other.
//! - A host that waits goes on waiting whatever becomes of an answer. That the system kept one back is
//!   what its player reads of that guest ([`LastGuest::Barred`](crate::LastGuest::Barred)).
//!
//! # The first time a host listens on Windows
//! Windows asks the player whether the game may use the network. Until they have answered, the port is
//! open and Windows drops what strangers send to it without a word, so nothing fails here and the host
//! waits. A guest repeats its hello for [`JOIN_LIMIT`](crate::JOIN_LIMIT), and one of those
//! that arrive after a yes is answered. After a no nobody ever gets through, which looks from here as if
//! nobody asked: the client's advice to a host that has waited for a while names the firewall.

use crate::again::{MatchKey, Whereabouts};
use crate::farewell::{Farewell, Reception};
use crate::message::{Message, MAX_DATAGRAM, OPEN_KEY};
use crate::port::Way;
use crate::rejoin::ReturnStage;
use crate::session::{Lockstep, Phase};
use crate::sockets::{is_barred, is_final, settled, Sockets, System};
use std::io::{self, ErrorKind};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, ToSocketAddrs, UdpSocket};
use std::time::Duration;

/// Most addresses of one family that a name is taken to stand for. A computer with a VPN or a virtual
/// network card answers to its name with the numbers of all of them.
const PLACES_PER_FAMILY: usize = 4;

/// Most addresses that [`UdpLink::look_up`] finds.
pub const MAX_PLACES: usize = 2 * PLACES_PER_FAMILY;

/// Most datagrams read in one call, so that a flood cannot hold up the frame.
const MAX_READS: usize = 256;

/// Most farewells kept on one socket; the oldest goes first. One match can need [`MAX_PLACES`] and one
/// more, if its player gives it up at a name and at the address known before.
const MAX_FAREWELLS: usize = 16;

/// How long a port of a closed game may still be held by it: while the system writes down a crash,
/// or a program that hangs is being ended. The port is free as soon as the program is gone.
const PORT_GRACE: Duration = Duration::from_secs(10);

/// Why [`UdpLink::reopen`] cannot open the port a player had.
#[derive(Debug, thiserror::Error)]
pub enum ReopenError {
    /// The port is in use, perhaps by the closed game that is still ending. Try again next frame.
    #[error("{0} is still held, perhaps by the game that was closed")]
    Held(SocketAddr),
    /// The port has been in use for so long that another program must have it, or a game that hangs.
    #[error("{0} is taken by another program")]
    Taken(SocketAddr),
    /// The system keeps the port from this program: on Windows also when another one has it for
    /// itself alone.
    #[error("the system does not allow {0}")]
    Barred(SocketAddr),
    /// This computer does not have the address any more.
    #[error("this computer no longer has the address {0}")]
    Moved(SocketAddr),
    /// Anything else.
    #[error("cannot open the port: {0}")]
    Failed(io::Error),
}

/// A UDP port that carries one session at a time.
#[derive(Debug)]
pub struct UdpLink {
    sockets: Sockets,
    /// How the peer was last heard, once there is one: the only way written along.
    peer: Option<Way>,
    /// Whether the match was interrupted when anything was last read.
    is_interrupted: bool,
    /// Whether anything has come from `peer`.
    is_heard: bool,
    /// The host's further addresses beside the one in `peer`, until one of them all answers.
    others: Vec<SocketAddr>,
    /// Where the lost peer may be now. Written to beside `peer`.
    sought: Vec<SocketAddr>,
    /// What earlier sessions still say, and where their peers were last heard.
    farewells: Vec<(Way, Farewell)>,
    /// Asks the silent peer's computer about its port.
    knock: Option<Knock>,
}

/// Shortest time between two knocks: about how often a computer answers one.
const KNOCK_AGAIN: Duration = Duration::from_secs(1);

/// Knocks at the port of a peer that has fallen silent.
///
/// A computer without a program at the port usually says so (ICMP "port unreachable"), and the
/// system tells a socket that is connected to that one address. The session's own socket is not
/// connected, because the peer may move. Only a home network is asked: elsewhere a router stands
/// between the two and says the same of a port it does not forward.
///
/// A computer answers only about one datagram a second that finds a port closed, and what the session
/// sends arrives there too. A knock goes out just before that, so it is often the one that is answered.
/// More of them would fill the socket of a peer that only stands still.
#[derive(Debug)]
struct Knock {
    socket: UdpSocket,
    peer: SocketAddr,
    since: Duration,
}

impl Knock {
    fn new(peer: SocketAddr) -> io::Result<Self> {
        let socket = UdpSocket::bind((unspecified_for(&[peer], peer.is_ipv6()), 0))?;
        socket.set_nonblocking(true)?;
        socket.connect(peer)?;
        Ok(Self {
            socket,
            peer,
            since: KNOCK_AGAIN,
        })
    }

    /// Lets `elapsed` time pass and returns whether the computer has said that the port is closed.
    /// Knocks only if the session `speaks` next.
    fn is_refused(&mut self, elapsed: Duration, speaks: bool) -> bool {
        let refused = |result: io::Result<usize>| {
            result.is_err_and(|error| {
                matches!(
                    error.kind(),
                    ErrorKind::ConnectionRefused | ErrorKind::ConnectionReset
                )
            })
        };
        let mut closed = refused(self.socket.recv(&mut [0; 1]));
        self.since += elapsed;
        if speaks && self.since >= KNOCK_AGAIN {
            self.since = Duration::ZERO;
            // The system reports a refusal once, to whichever call comes next.
            closed |= refused(self.socket.send(&[0]));
        }
        closed
    }
}

/// Whether `address` is in this computer or its home network.
fn is_near(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(address) => {
            address.is_loopback() || address.is_private() || address.is_link_local()
        }
        IpAddr::V6(address) => {
            address.is_loopback() || address.is_unique_local() || address.is_unicast_link_local()
        }
    }
}

/// The address a socket that speaks to those of `peers` in one family is opened on. One that speaks
/// within this machine alone opens nothing to the network, and reaches nobody there.
fn unspecified_for(peers: &[SocketAddr], in_ipv6: bool) -> IpAddr {
    let mut family = peers.iter().filter(|peer| peer.is_ipv6() == in_ipv6);
    match (in_ipv6, family.all(|peer| peer.ip().is_loopback())) {
        (false, true) => IpAddr::V4(Ipv4Addr::LOCALHOST),
        (false, false) => IpAddr::V4(Ipv4Addr::UNSPECIFIED),
        (true, true) => IpAddr::V6(Ipv6Addr::LOCALHOST),
        (true, false) => IpAddr::V6(Ipv6Addr::UNSPECIFIED),
    }
}

impl UdpLink {
    /// Opens `address` for a guest to join. `[::]:7250` is the port in both families, or in IPv4
    /// alone on a computer without IPv6; `0.0.0.0:7250` is IPv4 alone.
    ///
    /// # Errors
    /// Propagates the operating system's refusal, for example of a port in use, be it in one family
    /// only.
    pub fn host(address: impl ToSocketAddrs) -> io::Result<Self> {
        let mut refusal = no_host();
        for address in address.to_socket_addrs()? {
            match Sockets::open(address) {
                Ok(sockets) => return Ok(Self::over(sockets, None)),
                Err(error) => refusal = error,
            }
        }
        Err(refusal)
    }

    /// Opens a socket to the host at `address`. A name may have several addresses, and nobody knows
    /// which one leads to the host: its IPv4 router may forward nothing, this side may have no IPv6, or
    /// one belongs to a virtual network card. All that [`Self::look_up`] finds are asked then, and
    /// the one that answers is kept.
    ///
    /// # Errors
    /// Fails when `address` names no host, or propagates the operating system's refusal.
    pub fn join(address: impl ToSocketAddrs) -> io::Result<Self> {
        let known = Self::look_up(address)?;
        let &[peer, ref others @ ..] = &known[..] else {
            return Err(no_host());
        };
        let in_ipv6 = peer.is_ipv6();
        let sockets = if others.iter().any(|other| other.is_ipv6() != in_ipv6) {
            Sockets::open((Ipv6Addr::UNSPECIFIED, 0).into())?
        } else {
            Sockets::open_towards((unspecified_for(&known, in_ipv6), 0).into(), peer)?
        };
        Ok(Self {
            others: others.to_vec(),
            ..Self::over(sockets, Some(Way::to(peer)))
        })
    }

    /// The addresses that `address` stands for, IPv4 before IPv6: the first few of each family in the
    /// system's order, at most [`MAX_PLACES`] together. Looking up a name can take seconds.
    ///
    /// # Errors
    /// Fails when `address` names no host.
    pub fn look_up(address: impl ToSocketAddrs) -> io::Result<Vec<SocketAddr>> {
        let mut families = [Vec::new(), Vec::new()];
        for place in address.to_socket_addrs()?.map(settled) {
            let family = &mut families[usize::from(place.is_ipv6())];
            if family.len() < PLACES_PER_FAMILY && !family.contains(&place) {
                family.push(place);
            }
        }
        let places = families.concat();
        if places.is_empty() {
            return Err(no_host());
        }
        Ok(places)
    }

    /// Asks for the lost peer at `places` too, from [`Self::look_up`], in place of any given before,
    /// until it is heard again. For a peer whose address has changed while nothing it sends gets through
    /// the router on this side: that lets in only who was written to.
    ///
    /// The known address is asked as before. A place without the peer changes nothing, and this side
    /// writes to one with the peer alone once a datagram from there has shown who it is
    /// ([`Lockstep::receive_from_elsewhere`]). In a family that is not open yet, a port of the system's
    /// choice is opened: one that cannot be is a place without the peer.
    pub fn look_at(&mut self, places: &[SocketAddr]) {
        self.sought.clear();
        for place in places.iter().copied().map(settled) {
            if Some(place) == self.peer_address() {
                continue;
            }
            if !self.sockets.has_family(place.is_ipv6()) {
                let own = (unspecified_for(places, place.is_ipv6()), 0).into();
                if let Ok(sockets) = Sockets::open_towards(own, place) {
                    self.sockets.absorb(sockets);
                }
            }
            self.sought.push(place);
        }
    }

    /// Whether the peer needs no looking for: it is heard, or there is no match to find it for.
    fn is_found(session: &Lockstep) -> bool {
        match session.phase() {
            Phase::Returning => session.coming_back_stage() != Some(ReturnStage::Asks),
            Phase::Playing(_) => session.outage_left().is_none(),
            // A goodbye may still reach it.
            Phase::Ended(_) => false,
            _ => true,
        }
    }

    /// Opens `own`, the [`Self::local_address`] this player had in a match, to come back into it
    /// ([`Lockstep::coming_back`]). `peer` is where the partner was last heard
    /// ([`Self::peer_address`]). Either side may do so: what the partner still sends to the old port
    /// arrives, and this side speaks first. Only the partner's family is opened.
    ///
    /// `waited` is the time since the first try. No system tells whose a port in use is, but a
    /// closed game soon lets go of it, so the time tells [`ReopenError::Held`] from
    /// [`ReopenError::Taken`]. A guest, or a host in a home network, may come back from any port
    /// instead ([`Self::join`] the partner).
    ///
    /// The socket sets no option on address reuse, because each means something else elsewhere: on
    /// Windows `SO_REUSEADDR` takes the port from whoever has it, on Linux two programs that set it
    /// share the port, and macOS shares it by `SO_REUSEPORT`. Without them all three refuse an
    /// address and port in use. One gap is left on Windows: a program that has the port on a single
    /// address of this computer does not keep this one from opening it on all, and gets what is
    /// sent to that address.
    ///
    /// # Errors
    /// Why the port cannot be opened. Nothing is held then.
    pub fn reopen(
        own: SocketAddr,
        peer: SocketAddr,
        waited: Duration,
    ) -> Result<Self, ReopenError> {
        let peer = settled(peer);
        let sockets = Sockets::open_towards(own, peer).map_err(|error| match error.kind() {
            ErrorKind::AddrInUse if waited < PORT_GRACE => ReopenError::Held(own),
            ErrorKind::AddrInUse => ReopenError::Taken(own),
            ErrorKind::PermissionDenied => ReopenError::Barred(own),
            ErrorKind::AddrNotAvailable => ReopenError::Moved(own),
            _ => ReopenError::Failed(error),
        })?;
        Ok(Self::over(sockets, Some(Way::to(peer))))
    }

    const fn over(sockets: Sockets, peer: Option<Way>) -> Self {
        Self {
            sockets,
            peer,
            is_interrupted: false,
            is_heard: false,
            others: Vec::new(),
            sought: Vec::new(),
            farewells: Vec::new(),
            knock: None,
        }
    }

    /// Opens what is still closed of `address` for the next guest: a player who came back into a
    /// match has the port in the partner's family only.
    ///
    /// # Errors
    /// As [`Self::host`]. What was open stays open.
    pub fn open_rest(&mut self, address: SocketAddr) -> io::Result<()> {
        self.sockets.open_rest(address)
    }

    /// Takes over the farewells of `other`, and its socket in a family this one has not open.
    #[must_use]
    pub fn joined_with(mut self, other: Self) -> Self {
        self.sockets.absorb(other.sockets);
        for (way, farewell) in other.farewells {
            self.carry_along(way, farewell);
        }
        self
    }

    /// Whether any part of `address`, which may stand for both families, is open here.
    #[must_use]
    pub fn is_at(&self, address: SocketAddr) -> bool {
        [false, true]
            .into_iter()
            .any(|in_ipv6| self.sockets.has_half(address, in_ipv6))
    }

    /// Whether what goes to `peer` from here comes from `own`.
    #[must_use]
    pub fn speaks_from(&self, own: SocketAddr, peer: SocketAddr) -> bool {
        self.sockets.has_half(own, peer.is_ipv6())
    }

    /// The local address, whose port the operating system may have chosen. `[::]` is every address
    /// of this computer, in both families if both are open.
    ///
    /// # Errors
    /// Propagates the operating system's failure.
    pub fn local_address(&self) -> io::Result<SocketAddr> {
        self.sockets.local_address()
    }

    /// The local end of what goes to the peer, which a player needs to come back from there
    /// ([`Self::reopen`]). It is not [`Self::local_address`] if the peer was found in another family than
    /// it was lost in.
    #[must_use]
    pub fn address_towards_peer(&self) -> Option<SocketAddr> {
        self.sockets.address_in(self.peer?.peer.is_ipv6())
    }

    /// Whether the peer is in this computer or its home network, where the internet address of the home
    /// means nothing.
    #[must_use]
    pub fn is_peer_near(&self) -> bool {
        self.peer.is_some_and(|way| is_near(way.peer.ip()))
    }

    /// Where the peer was last heard, once there is one.
    #[must_use]
    pub fn peer_address(&self) -> Option<SocketAddr> {
        self.peer.map(|way| way.peer)
    }

    /// Passes everything that has arrived to `session`, then lets `elapsed` time pass there. Call
    /// [`Self::send`] after the frame's ticks.
    ///
    /// # Errors
    /// Propagates a failure that no later attempt can undo, such as a permission that is missing
    /// from the start. An unreachable peer or a full queue is none, nor is a permission that goes once the
    /// peer was heard: the session notices the silence.
    pub fn receive(&mut self, session: &mut Lockstep, elapsed: Duration) -> io::Result<()> {
        // One byte more than allowed, so that an overlong datagram is not mistaken for a whole one.
        let mut buffer = [0; MAX_DATAGRAM + 1];
        let mut reads = 0;
        while let Some((length, way)) = self.read(&mut buffer, &mut reads)? {
            let sender = way.peer;
            let kept = if session.is_host() {
                way
            } else {
                Way::to(sender)
            };
            let peer = self.peer_address();
            if !self.others.is_empty() && (peer == Some(sender) || self.others.contains(&sender)) {
                // Whoever has one of the numbers may say anything. Only the host can read the question.
                if session.receive(sender.ip(), &buffer[..length]) {
                    self.peer = Some(kept);
                    self.is_heard = true;
                    self.others.clear();
                }
                continue;
            }
            let is_elsewhere = self.peer_address().map_or_else(
                || matches!(session.phase(), Phase::Returning),
                |peer| peer != sender,
            );
            if is_elsewhere {
                if session.receive_from_elsewhere(&buffer[..length]) {
                    self.peer = Some(kept);
                    self.is_heard = true;
                    self.others.clear();
                    self.sought.clear();
                } else if let Some(answer) = session.answer_elsewhere(&buffer[..length]) {
                    // That a stranger cannot be answered is no fault of this session's socket.
                    self.sockets.send(&answer, way).ok();
                }
                continue;
            }
            let is_understood = session.receive(sender.ip(), &buffer[..length]);
            self.is_heard = true;
            if self.peer.is_none() {
                while let Some(datagram) = session.outgoing() {
                    // The next guest may be answered, so this ends nothing.
                    let sent = self.sockets.send(&datagram, way);
                    session.note_answer(sent.is_ok());
                }
                if !matches!(session.phase(), Phase::Waiting) {
                    self.peer = Some(kept);
                }
            } else if is_understood || matches!(session.phase(), Phase::Returning) {
                // A player on the way back cannot read what the partner says before the partner has
                // heard them, and that takes the right way. The address is the partner's.
                self.peer = Some(kept);
            }
        }
        if !self.sought.is_empty() && Self::is_found(session) {
            self.sought.clear();
        }
        session.advance(elapsed);
        self.is_interrupted = session.outage_left().is_some();
        self.knock(session, elapsed);
        self.tend_farewells(elapsed);
        Ok(())
    }

    /// Tells `session`, while its match is interrupted, if the peer's port is closed. A failure
    /// here is none of the session's.
    fn knock(&mut self, session: &mut Lockstep, elapsed: Duration) {
        let silent = self
            .peer_address()
            .filter(|peer| session.outage_left().is_some() && is_near(peer.ip()));
        let Some(peer) = silent else {
            self.knock = None;
            return;
        };
        if self.knock.as_ref().is_none_or(|knock| knock.peer != peer) {
            self.knock = Knock::new(peer).ok();
        }
        let speaks = session.is_about_to_speak();
        if self
            .knock
            .as_mut()
            .is_some_and(|knock| knock.is_refused(elapsed, speaks))
        {
            session.note_closed_port();
        }
    }

    /// Reads up to the next datagram that is not an earlier session's. `reads` counts what this
    /// frame has read.
    fn read(&mut self, buffer: &mut [u8], reads: &mut usize) -> io::Result<Option<(usize, Way)>> {
        while *reads < MAX_READS {
            *reads += 1;
            let (length, way) = match self.sockets.receive(buffer) {
                Ok(received) => received,
                Err(error) if error.kind() == ErrorKind::WouldBlock => break,
                Err(error) if self.is_heard && is_barred(&error) => continue,
                Err(error) if is_final(System::HERE, error.raw_os_error()) => return Err(error),
                Err(_) => continue,
            };
            // Nobody can be answered at port 0: the attempt would look like a useless socket.
            if way.peer.port() == 0 {
                continue;
            }
            let is_earlier = self.farewells.iter_mut().any(|(known, farewell)| {
                let reception = farewell.receive(&buffer[..length]);
                if reception == Reception::New {
                    *known = way;
                }
                reception != Reception::Foreign
            });
            if is_earlier {
                continue;
            }
            let datagram = &buffer[..length];
            let mut farewells = self.farewells.iter();
            let Some(answer) = farewells.find_map(|(_, it)| it.answer_return(datagram)) else {
                return Ok(Some((length, way)));
            };
            // Whoever wants back into an earlier match, or gives it up, hears that it is over, if UDP
            // allows. Whoever waits in one that this side gives up hears that.
            self.sockets.send(&answer, way).ok();
        }
        Ok(None)
    }

    /// Lets `elapsed` time pass for the farewells and sends what they say. One that is over goes,
    /// and so does one that can never be sent, since the current session has nothing to do with it.
    fn tend_farewells(&mut self, elapsed: Duration) {
        let sockets = &self.sockets;
        self.farewells.retain_mut(|(way, farewell)| {
            farewell.advance(elapsed);
            while let Some(datagram) = farewell.outgoing() {
                let sent = sockets.send(&datagram, *way);
                if sent.is_err_and(|error| !is_barred(&error)) {
                    return false;
                }
            }
            !farewell.is_over()
        });
    }

    /// Parts from the current session, whose `farewell` goes on from here if there is one. The
    /// socket is then free for a host's next session.
    pub fn part(&mut self, farewell: Option<Farewell>) {
        self.others.clear();
        self.sought.clear();
        self.is_heard = false;
        self.is_interrupted = false;
        if let Some((way, farewell)) = self.peer.take().zip(farewell) {
            self.carry_along(way, farewell);
        }
    }

    /// Has `farewell`, of a session that was never on this socket, said to `peer` from here, beside
    /// whatever else goes on.
    pub fn carry(&mut self, peer: SocketAddr, farewell: Farewell) {
        self.carry_along(Way::to(peer), farewell);
    }

    fn carry_along(&mut self, way: Way, farewell: Farewell) {
        self.farewells.push((way, farewell));
        if self.farewells.len() > MAX_FAREWELLS {
            self.farewells.remove(0);
        }
    }

    /// Waits no longer for the players who gave an earlier match up and may come back to ask how it
    /// ended: this side's player turns to another one. A farewell with nothing else to say goes.
    pub fn forget_returning(&mut self) {
        self.farewells.retain_mut(|(_, farewell)| {
            farewell.forget_returning();
            !farewell.is_over()
        });
    }

    /// Whether an earlier session still has something to say.
    #[must_use]
    pub fn has_farewells(&self) -> bool {
        !self.farewells.is_empty()
    }

    /// Goes on with the farewells alone, in place of [`Self::receive`] and [`Self::send`] while
    /// there is no session. A guest of one of those matches that asks for another one hears that
    /// this host has not hosted it yet. Anything else is dropped unanswered.
    ///
    /// # Errors
    /// As [`Self::receive`].
    pub fn linger(&mut self, elapsed: Duration) -> io::Result<()> {
        let mut buffer = [0; MAX_DATAGRAM + 1];
        let mut reads = 0;
        while let Some((length, way)) = self.read(&mut buffer, &mut reads)? {
            if let Some(answer) = self.answer_last_guest(&buffer[..length]) {
                self.sockets.send(&answer, way).ok();
            }
        }
        self.tend_farewells(elapsed);
        Ok(())
    }

    /// The answer to a hello of the guest of an earlier session, shorter than the hello.
    fn answer_last_guest(&self, datagram: &[u8]) -> Option<Vec<u8>> {
        let Ok(Message::Hello {
            token,
            again: Some(proof),
            ..
        }) = Message::decode(datagram, OPEN_KEY)
        else {
            return None;
        };
        let farewells = self.farewells.iter();
        farewells
            .filter_map(|(_, farewell)| farewell.link())
            .any(|link| link.key.proof(token) == proof)
            .then(|| Message::Busy.encode(token))
    }

    /// Tells the peer of the earlier match of `key` where this side's player is, and those of all
    /// others, as far as they are still told anything, that the player has parted from them.
    pub fn tell_whereabouts(&mut self, key: MatchKey, place: Whereabouts) {
        for (_, farewell) in &mut self.farewells {
            let Some(link) = farewell.link() else {
                continue;
            };
            if link.key == key {
                farewell.set_place(place);
            } else if link.place.is_some_and(|told| !told.is_final()) {
                farewell.set_place(Whereabouts::Elsewhere);
            }
        }
    }

    /// Tells every peer of an earlier match that was told where this side's player is that the
    /// program closes.
    pub fn tell_closed(&mut self) {
        for (_, farewell) in &mut self.farewells {
            if farewell.link().is_some_and(|link| link.place.is_some()) {
                farewell.set_place(Whereabouts::Closed);
            }
        }
    }

    /// Where the other player of the earlier match of `key` is
    /// ([`Lockstep::peer_whereabouts`]).
    #[must_use]
    pub fn peer_whereabouts(&self, key: MatchKey) -> Option<Whereabouts> {
        let mut farewells = self.farewells.iter();
        let is_of_match = |farewell: &Farewell| farewell.link().is_some_and(|it| it.key == key);
        let (_, farewell) = farewells.find(|(_, farewell)| is_of_match(farewell))?;
        farewell.peer_place()
    }

    /// Sends everything `session` has to say.
    ///
    /// # Errors
    /// As [`Self::receive`].
    pub fn send(&self, session: &mut Lockstep) -> io::Result<()> {
        while let Some(datagram) = session.outgoing() {
            self.send_datagram(&datagram)?;
        }
        Ok(())
    }

    /// Sends one datagram that a session gave out earlier, for a caller that holds them back.
    /// Without a peer it goes nowhere.
    ///
    /// # Errors
    /// As [`Self::receive`].
    pub fn send_datagram(&self, datagram: &[u8]) -> io::Result<()> {
        let Some(peer) = self.peer else {
            return Ok(());
        };
        let sent = self.sockets.send(datagram, peer);
        // One way may be barred and another open.
        let is_doubtful = self.is_interrupted && peer.own.is_some();
        let places = self.others.iter().chain(&self.sought).copied();
        let others = is_doubtful.then_some(peer.peer).into_iter().chain(places);
        let sent = others.fold(sent, |sent, place| {
            self.sockets.send(datagram, Way::to(place)).or(sent)
        });
        match sent {
            Err(error) if self.is_heard && is_barred(&error) => Ok(()),
            sent => sent,
        }
    }
}

/// The error of an address that stands for nothing.
fn no_host() -> io::Error {
    io::Error::new(ErrorKind::NotFound, "the address names no host")
}
