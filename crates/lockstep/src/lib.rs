//! # Lockstep: one match on two machines
//!
//! Both machines run the whole simulation and exchange only the players' commands. This crate
//! decides which commands belong to which tick, so that both worlds get equal input, and proves
//! by exchanged checksums that they stayed equal (plan `2026-12-22-lockstep-multiplayer`).
//!
//! # Parts
//! - `wire`: integers, bounds and errors of the binary encoding.
//! - `order`: a [`PlayerCommand`](sim_types::PlayerCommand) on the wire.
//! - `message`: the datagrams, their version and their integrity tag.
//! - `identity`: names, slugs, content digests and the agreed [`MatchSetup`].
//! - `stream`: a reliable stream of turns and checksums over unreliable datagrams.
//! - `pace`: the input delay and the balance between the two clocks.
//! - `play`: the turns of a running match, pauses, waiting and desync detection.
//! - `session`: [`Lockstep`], one side of a match from the handshake to the goodbye.
//! - `door`: who asks a host for a match, and what its player answers.
//! - `again`: [`MatchKey`] and [`Whereabouts`], for two players who may play once more.
//! - `rejoin`: the record with which a player whose game was closed comes back into the match.
//! - `outcome`: [`Outcome`], how a match ended, for a player who comes back after its end.
//! - `transfer`: a package of many datagrams, such as that record.
//! - `link`: the numbered updates to and from the accepted peer.
//! - `countdown`: the seconds before an interrupted match goes on.
//! - `farewell`: [`Farewell`], the goodbye of an ended session until the peer has confirmed it.
//! - `giving_up`: a player whose game was closed tells the partner that they do not come back.
//! - `port`: one UDP socket, and the address of this computer that each datagram was sent to.
//! - `sockets`: a UDP port of this computer, open in IPv4, IPv6 or both.
//! - `udp`: [`UdpLink`], a session's datagrams over a UDP port, and the farewells of earlier ones.
//!
//! # How it is driven
//! [`Lockstep`] performs no input or output. Each frame the caller passes in the datagrams that
//! arrived and the time that passed, runs the ticks it is given, and sends the datagrams that are
//! due.
//!
//! # Invariants
//! - Given equal calls, a session behaves equally: it reads no clock and draws no randomness.
//! - Nothing a peer sends can panic, allocate without bound or command another player's units.
//! - `clippy.toml` bans floats, hashed collections and clocks in this crate.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

mod again;
mod countdown;
mod door;
mod farewell;
mod giving_up;
mod gone;
mod identity;
mod link;
mod message;
mod order;
mod outcome;
mod pace;
mod play;
mod port;
mod rejoin;
mod session;
mod sockets;
mod stream;
mod transfer;
mod udp;
mod wire;

pub use again::{MatchKey, Whereabouts};
pub use countdown::RESUME_COUNTDOWN;
pub use door::{LastGuest, Question, MAX_PER_ADDRESS, QUESTION_SILENCE};
pub use farewell::Farewell;
pub use gone::GoneHint;
pub use identity::{Identity, Label, LabelError, MatchSetup, RulesDigest, Seat, Slug};
pub use message::{Goodbye, Refusal, MAX_DATAGRAM, PROTOCOL_VERSION};
pub use order::{decode_command, encode_command, CommandError, MAX_ENTITIES_PER_COMMAND};
pub use outcome::{NoWinner, Outcome, Side, WonBy};
pub use pace::{FIRST_DELAY, MAX_DELAY, MIN_DELAY};
pub use play::{
    Desync, Step, SubmitError, Turn, Violation, Wait, COMMAND_WINDOW, MAX_COMMANDS_PER_TURN,
    MAX_COMMANDS_PER_WINDOW, PAUSE_ALLOWANCE, TICK_PERIOD,
};
pub use rejoin::{RejoinError, ReturnStage};
pub use session::{
    CallError, EndReason, GuestConfig, HostConfig, Lockstep, Phase, ASKING_SILENCE, JOIN_LIMIT,
    LOADING_LIMIT, LOADING_SILENCE, OUTAGE_LIMIT, OUTAGE_NOTICE,
};
pub use udp::{ReopenError, UdpLink, MAX_PLACES};
pub use wire::WireError;
