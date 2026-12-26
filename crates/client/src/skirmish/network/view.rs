//! What a network match looks like to a player, in words and buttons.
//!
//! # Responsibility
//! Owns [`SessionReport`], what a session says of itself on one frame, [`NetView`], what the
//! screens keep of it, and the [`Sign`] each case shows: section 4 of plan
//! `2026-12-22-lockstep-multiplayer`. Nothing here needs a network or a window.
//!
//! # Invariants
//! - A name from the other machine passes [`shown_name`] before it is part of any text, so it is
//!   one bounded line. Texts are drawn as they are; nothing in them is markup.
//! - A map or loadout the other machine names is only ever looked up among the offered ones.

use std::time::Duration;

use lockstep::{
    EndReason, Label, MatchSetup, Phase, Refusal, Seat, Wait, LOADING_LIMIT, OFFER_LIMIT,
    PROTOCOL_VERSION,
};
use sim_core::scenario::{PlayerSetup, SCENARIO_FORMAT_VERSION};
use sim_types::UnitTypeId;

use super::addresses::HostAddress;
use super::entry::{JoinAddress, NAME_CHARACTERS};
use crate::battle_hud::model::write_clock;
use crate::content_identity::{build_label, map_slug};
use crate::runtime_battle::BattleScenarioFile;
use crate::skirmish::content::{FactionChoice, MapChoice, SkirmishContent};

/// The line of a sign over a match that stands still while this player's surrender waits.
pub const SURRENDER_WAITS_NOTE: &str = "Your surrender counts when the match goes on.";

/// The line of an interrupted match about leaving it.
pub const LEAVE_NOTE: &str = "If you leave now, the match has no winner.";

/// What two players whose games do not simulate alike can do about it.
pub const SAME_VERSION_NOTE: &str =
    "Both players need the same version: get the newest one on both computers, then try again.";

/// How long turns may be late before the screen says so.
pub const LATE_NOTICE: Duration = Duration::from_millis(500);

/// How long a host waits for a first guest before the screen says what may keep one out: longer
/// than it takes to read out an address and type it.
pub const QUIET_NOTICE: Duration = Duration::from_secs(30);

/// Which side of the handshake this machine is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// It waits for a guest.
    Host,
    /// It asks a host.
    Guest,
}

/// What a session says of itself on one frame.
#[derive(Debug, Clone, Copy)]
pub struct SessionReport<'a> {
    /// Where the session stands.
    pub phase: Phase<'a>,
    /// Why no further tick ran on this frame, if one of these is why.
    pub wait: Option<Wait>,
    /// How long an interrupted match still waits for the other side.
    pub outage_left: Option<Duration>,
    /// Time this side may still pause.
    pub pause_left: Duration,
    /// Time the other side may still pause.
    pub peer_pause_left: Duration,
    /// How long this side has waited for a guest.
    pub waited: Duration,
    /// Why the host last turned a guest away.
    pub last_refusal: Option<&'a Refusal>,
    /// Whether the other player plays the agreed match.
    pub peer_accepted: bool,
    /// Whether the agreed map is here, but is not the one the host has.
    pub map_differs: bool,
    /// What else to say about the end: where a desync is written down, or what failed here.
    pub detail: Option<&'a str>,
}

/// How a running match goes on, or why it stands still.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Stand {
    /// It runs, or waits too briefly to mention.
    #[default]
    Running,
    /// The other side is not ready to begin.
    PeerLoads {
        /// Whether its player has accepted the match, so that it builds its world.
        accepted: bool,
    },
    /// The other side's turns are late.
    Late {
        /// Whole seconds the match still waits, once it counts as interrupted.
        outage_left: Option<u64>,
    },
    /// A player has paused it.
    Paused {
        /// Whether this player did.
        by_us: bool,
        /// Whether the other one did.
        by_peer: bool,
        /// Whole seconds until it goes on by itself.
        left: u64,
        /// Whole seconds the match still waits for the other side, if it is interrupted too.
        outage_left: Option<u64>,
    },
}

impl Stand {
    /// What `report` means for a match that has begun here.
    pub(super) fn of(report: &SessionReport<'_>) -> Self {
        let outage_left = report.outage_left.map(whole_seconds);
        match report.wait {
            None | Some(Wait::NotDue | Wait::Unfinished | Wait::NoMatch) => Self::Running,
            Some(Wait::Loading) => Self::PeerLoads {
                accepted: report.peer_accepted,
            },
            Some(Wait::Peer(late)) if late < LATE_NOTICE => Self::Running,
            Some(Wait::Peer(_)) => Self::Late { outage_left },
            Some(Wait::Paused { by_us, by_peer }) => {
                let own = report.pause_left * u32::from(by_us);
                let theirs = report.peer_pause_left * u32::from(by_peer);
                Self::Paused {
                    by_us,
                    by_peer,
                    left: whole_seconds(own.max(theirs)),
                    outage_left,
                }
            }
        }
    }

    /// Whole seconds an interrupted match still waits, or `None` while it is not interrupted.
    pub(super) const fn outage_left(self) -> Option<u64> {
        match self {
            Self::Late { outage_left } | Self::Paused { outage_left, .. } => outage_left,
            Self::Running | Self::PeerLoads { .. } => None,
        }
    }
}

/// `time` in seconds, rounded up, so that a countdown reaches zero when the time is over.
fn whole_seconds(time: Duration) -> u64 {
    time.as_millis().div_ceil(1000).try_into().unwrap_or(0)
}

/// What the screens keep of a session.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum NetView {
    /// There is no session.
    #[default]
    Off,
    /// This player hosts and nobody has joined.
    Hosting {
        /// The UDP port that is open.
        port: u16,
        /// The addresses to pass on, the likeliest first.
        addresses: Vec<HostAddress>,
        /// Why the last guest was turned away.
        turned_away: Option<Refusal>,
        /// Why the last guest's match did not begin, if there was one.
        last_guest: Option<String>,
        /// Whether this has taken [`QUIET_NOTICE`].
        quiet: bool,
    },
    /// This player asks a host, who has not answered.
    Joining {
        /// The address asked.
        address: String,
    },
    /// Both sides know the match and this one's world is not built.
    Agreed {
        /// The match.
        setup: Box<MatchSetup>,
        /// Whether the map of this name here is not the host's.
        map_differs: bool,
    },
    /// The match runs or stands still.
    Playing(Stand),
    /// The session is over.
    Ended {
        /// Why.
        reason: EndReason,
        /// Whether the match had begun on this side.
        played: bool,
        /// What else to say about it.
        detail: Option<String>,
    },
}

/// A button of a [`Sign`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(usize)]
pub enum NetButton {
    /// Stop hosting or asking.
    Cancel,
    /// Play the offered match.
    Accept,
    /// Do not play it.
    Decline,
    /// End the local player's pause.
    Resume,
    /// Leave a match that stands still.
    Leave,
    /// Go back to the setup screen after a match.
    Setup,
    /// Leave the game.
    Exit,
}

/// Number of [`NetButton`]s.
pub const NET_BUTTONS: usize = 7;

impl NetButton {
    /// The word on the button.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Cancel => "Cancel",
            Self::Accept => "Accept",
            Self::Decline => "Decline",
            Self::Resume => "Resume",
            Self::Leave => "Leave the match",
            Self::Setup => "Match setup",
            Self::Exit => "Exit",
        }
    }
}

/// The words and buttons of one case.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Sign {
    /// What is going on, in a few words.
    pub title: String,
    /// What else there is to know, line by line.
    pub lines: Vec<String>,
    /// What the player can do.
    pub buttons: &'static [NetButton],
    /// The addresses in `lines` that one player reads out to the other, which are drawn largest.
    pub aloud: Vec<String>,
    /// The lines that say what a side plays, by index, each with the town hall of that faction,
    /// whose picture is drawn with it.
    pub sides: Vec<(usize, Option<UnitTypeId>)>,
}

/// `name` as the screens show it: one line of at most [`NAME_CHARACTERS`] characters.
///
/// A [`Label`] holds no control character and no mark that changes the writing direction, but it
/// may be long, or hold nothing but blanks.
#[must_use]
pub fn shown_name(name: &Label) -> String {
    let words: Vec<&str> = name.as_str().split_whitespace().collect();
    let name = words.join(" ");
    if name.is_empty() {
        return "Nameless".into();
    }
    if name.chars().count() <= NAME_CHARACTERS {
        return name;
    }
    let mut cut: String = name.chars().take(NAME_CHARACTERS - 1).collect();
    cut.push('…');
    cut
}

/// An agreed match that this machine can play.
#[derive(Debug, Clone, PartialEq)]
pub struct AgreedMatch {
    /// The sides, the map and the seed, equal on both machines, and who plays here.
    pub scenario: BattleScenarioFile,
    /// Slug of the map's terrain theme.
    pub theme: String,
}

impl AgreedMatch {
    /// Finds the match of `setup` in `content`, to be played by the side that is `role`.
    ///
    /// # Errors
    /// Says in one sentence what is missing here.
    pub fn find(
        setup: &MatchSetup,
        role: Role,
        map_differs: bool,
        content: &SkirmishContent,
    ) -> Result<Self, String> {
        let map = find_map(setup, content)
            .ok_or_else(|| format!("The map \"{}\" is missing here.", setup.map))?;
        if map_differs {
            return Err(format!(
                "The map \"{}\" here is not the one the host has.",
                map.title
            ));
        }
        let mut players = Vec::new();
        for seat in [&setup.host, &setup.guest] {
            let slot = seat.slot.id().0;
            if !map.start_slots.contains(&slot) {
                return Err(format!(
                    "The map \"{}\" has no start position {slot} here.",
                    map.title
                ));
            }
            if faction_label(seat, content).is_none() {
                return Err(format!("The faction \"{}\" is missing here.", seat.loadout));
            }
            players.push(PlayerSetup {
                player_slot: slot,
                loadout_slug: seat.loadout.as_str().to_owned(),
            });
        }
        let own = match role {
            Role::Host => &setup.host,
            Role::Guest => &setup.guest,
        };
        players.sort_by_key(|player| player.player_slot);
        Ok(Self {
            scenario: BattleScenarioFile {
                format_version: SCENARIO_FORMAT_VERSION,
                map: map.path.clone(),
                seed: setup.seed,
                players,
                initial_orders: Vec::new(),
                opponents: Vec::new(),
                local_player: Some(own.slot.id().0),
            },
            theme: map.theme.clone(),
        })
    }
}

pub(in crate::skirmish) fn find_map<'a>(
    setup: &MatchSetup,
    content: &'a SkirmishContent,
) -> Option<&'a MapChoice> {
    let named = |map: &&MapChoice| map_slug(&map.path).as_ref() == Some(&setup.map);
    content.maps.iter().find(named)
}

fn offered_faction<'a>(seat: &Seat, content: &'a SkirmishContent) -> Option<&'a FactionChoice> {
    let mut factions = content.factions.iter();
    factions.find(|faction| faction.loadout_slug == seat.loadout.as_str())
}

fn faction_label<'a>(seat: &Seat, content: &'a SkirmishContent) -> Option<&'a str> {
    offered_faction(seat, content).map(|faction| faction.label.as_str())
}

/// The addresses of `all` that belong to a VPN or virtual machines, or those that do not, as a
/// guest types them. `None` if there are none.
fn joined(all: &[HostAddress], is_private_network: bool) -> Option<String> {
    let texts: Vec<String> = all
        .iter()
        .filter(|known| known.is_private_network == is_private_network)
        .map(|known| known.address.to_string())
        .collect();
    (!texts.is_empty()).then(|| texts.join(" or "))
}

/// What a host on `port` with `addresses` passes on to a friend at home, in a VPN and elsewhere.
fn ways_to_join(port: u16, addresses: &[HostAddress]) -> Vec<String> {
    let mut lines = vec![match joined(addresses, false) {
        Some(home) => format!("In your home network, the other player joins {home}"),
        None => "This computer has no address in a home network.".into(),
    }];
    if let Some(private) = joined(addresses, true) {
        lines.push(format!(
            "Only inside the same VPN or virtual network: {private}"
        ));
    }
    lines.push(format!(
        "For a friend outside your home, forward UDP port {port} in your router to this computer."
    ));
    lines.push(format!(
        "They join your internet address with :{port} after it. Your router's page shows it, or \
         a web search for \"what is my IP\"."
    ));
    lines
}

/// The sign of a host on `port` that nobody has joined, for [`QUIET_NOTICE`] if `quiet`.
pub(super) fn hosting_sign(
    port: u16,
    addresses: &[HostAddress],
    turned_away: Option<&Refusal>,
    quiet: bool,
) -> Sign {
    let mut lines = if addresses.is_empty() {
        vec![
            "This computer has no address in a network, so nobody can join. Connect it to one, \
             then host again."
                .into(),
        ]
    } else {
        ways_to_join(port, addresses)
    };
    // Whoever was turned away got through.
    if quiet && turned_away.is_none() && !addresses.is_empty() {
        lines.push(format!(
            "Nobody has asked to join yet. If your friend has tried, check 1. the address they \
             typed; 2. the firewall of this computer, which must let the game in; 3. outside your \
             home, UDP port {port} in your router."
        ));
    }
    if let Some(refusal) = turned_away {
        lines.push(match refusal {
            Refusal::Build(_) => {
                "The last guest was turned away: they have another version of the game.".into()
            }
            Refusal::Rules => {
                "The last guest was turned away: their game data differs from yours.".into()
            }
            Refusal::Loadout => {
                "The last guest was turned away: their faction is not offered here.".into()
            }
        });
        if matches!(refusal, Refusal::Build(_)) {
            lines.push(SAME_VERSION_NOTE.into());
        }
    }
    Sign {
        title: "Waiting for a player".into(),
        lines,
        buttons: &[NetButton::Cancel],
        aloud: addresses
            .iter()
            .map(|known| known.address.to_string())
            .collect(),
        ..Sign::default()
    }
}

/// The sign of a guest that no host has answered.
pub(super) fn joining_sign(address: &str) -> Sign {
    Sign {
        title: "Asking the host".into(),
        lines: vec![format!("Waiting for an answer from {address}")],
        buttons: &[NetButton::Cancel],
        aloud: vec![address.to_owned()],
        ..Sign::default()
    }
}

/// The sign of the match that `host` offers, on the side of a guest who has not answered.
pub(super) fn offer_sign(
    setup: &MatchSetup,
    host: &str,
    map_differs: bool,
    content: &SkirmishContent,
) -> Sign {
    let title = format!("{host} offers a match");
    if let Err(problem) = AgreedMatch::find(setup, Role::Guest, map_differs, content) {
        return Sign {
            title,
            lines: vec![problem, "You cannot play this match.".into()],
            buttons: &[NetButton::Decline],
            ..Sign::default()
        };
    }
    let mut lines = Vec::new();
    if let Some(map) = find_map(setup, content) {
        let (width, height) = map.size;
        lines.push(format!("Map: {}, {width} × {height} cells", map.title));
        lines.push(map.description.clone());
    }
    let faction = |seat| faction_label(seat, content).unwrap_or_default();
    let hall = |seat| offered_faction(seat, content).and_then(|faction| faction.hall);
    let sides = vec![
        (lines.len(), hall(&setup.host)),
        (lines.len() + 1, hall(&setup.guest)),
    ];
    lines.push(format!("{host} plays {}", faction(&setup.host)));
    lines.push(format!("You play {}", faction(&setup.guest)));
    lines.push(format!(
        "The host waits for your answer for {} minutes at most.",
        OFFER_LIMIT.as_secs() / 60
    ));
    Sign {
        title,
        lines,
        buttons: &[NetButton::Decline, NetButton::Accept],
        sides,
        ..Sign::default()
    }
}

/// Says that the connection to `peer` is interrupted.
fn interruption(peer: &str) -> String {
    format!("The connection to {peer} is interrupted.")
}

/// Says that an interrupted match waits `seconds` more.
fn patience(seconds: u64) -> String {
    let mut line = String::from("The match waits for ");
    write_clock(&mut line, seconds);
    line.push_str(" more.");
    line
}

/// The sign of a match that stands still, or `None` while it runs.
pub(super) fn stand_sign(stand: Stand, peer: &str) -> Option<Sign> {
    let waiting = |lines| Sign {
        title: format!("Waiting for {peer}"),
        lines,
        buttons: &[NetButton::Leave],
        ..Sign::default()
    };
    Some(match stand {
        Stand::Running => return None,
        Stand::PeerLoads { accepted: true } => waiting(vec!["Their game is still loading.".into()]),
        Stand::PeerLoads { accepted: false } => {
            waiting(vec!["They have not accepted the match yet.".into()])
        }
        Stand::Late { outage_left } => waiting(outage_left.map_or_else(Vec::new, |left| {
            vec![
                interruption(peer),
                format!("The match goes on by itself when {peer} is back."),
                patience(left),
                LEAVE_NOTE.into(),
            ]
        })),
        Stand::Paused {
            by_us,
            by_peer,
            left,
            outage_left,
        } => {
            let who = match (by_us, by_peer) {
                (true, true) => format!("You and {peer} paused the match."),
                (true, false) => "You paused the match.".into(),
                (false, _) => format!("{peer} paused the match."),
            };
            let mut time = String::from("It goes on by itself in ");
            write_clock(&mut time, left);
            let mut lines = vec![who, time];
            if let Some(left) = outage_left {
                lines.extend([interruption(peer), patience(left), LEAVE_NOTE.into()]);
            }
            Sign {
                title: "Paused".into(),
                lines,
                buttons: if by_us {
                    &[NetButton::Resume, NetButton::Leave]
                } else {
                    &[NetButton::Leave]
                },
                ..Sign::default()
            }
        }
    })
}

/// The words for a guest whose time to accept the match of `host` is over.
pub(super) fn unanswered_words(host: &str) -> (String, Vec<String>) {
    let minutes = OFFER_LIMIT.as_secs() / 60;
    (
        format!("The offer of {host} has run out"),
        vec![format!(
            "It was not accepted within {minutes} minutes. Join again to get a new one."
        )],
    )
}

/// The words for the end of a session: a short title and what follows from it. `own` is this
/// player's name if the match had begun, `address` the one a guest asked, and `detail` whatever
/// else is known.
pub(super) fn end_words(
    reason: &EndReason,
    own: Option<&str>,
    peer: &str,
    address: &JoinAddress,
    detail: Option<&str>,
) -> (String, Vec<String>) {
    let no_winner = || {
        if own.is_some() {
            vec!["The match has no winner.".to_owned()]
        } else {
            Vec::new()
        }
    };
    let (title, mut lines) = match reason {
        // The player who left is not shown this; a socket that failed here ends the match so.
        EndReason::Left => ("The connection failed", no_winner()),
        EndReason::Unplayable => ("This match cannot be played here", Vec::new()),
        EndReason::PeerLeft => match own {
            Some(own) => (
                "Victory",
                vec![format!("{peer} left the match."), format!("{own} won.")],
            ),
            None => return (format!("{peer} left the match"), Vec::new()),
        },
        EndReason::PeerUnplayable => {
            let why = "They declined it, or their game does not have the same map.";
            return (format!("{peer} does not play this match"), vec![why.into()]);
        }
        EndReason::PeerGaveUp => {
            let mut lines = vec!["The connection was interrupted when they did.".to_owned()];
            lines.extend(no_winner());
            lines.extend(detail.map(str::to_owned));
            return (format!("{peer} left the match"), lines);
        }
        EndReason::Unanswered => return (format!("{peer} did not accept the match"), Vec::new()),
        EndReason::NotLoaded => {
            let minutes = LOADING_LIMIT.as_secs() / 60;
            let why = format!("One of the two games was still loading after {minutes} minutes.");
            return ("The match did not start".into(), vec![why]);
        }
        EndReason::TimedOut => {
            let what = format!("The connection to {peer} was lost");
            if own.is_none() {
                return (what, Vec::new());
            }
            let mut lines = vec![format!("{what}.")];
            lines.extend(no_winner());
            ("Connection lost", lines)
        }
        EndReason::NoAnswer => (
            "Nobody answers at this address",
            // In the order of the host's own list in `hosting_sign`.
            vec![format!(
                "Check 1. the address, {address}, and that the host is still waiting; 2. the \
                 firewall of the host's computer, which must let the game in; 3. outside the \
                 host's home, UDP port {} in the host's router.",
                address.port
            )],
        ),
        EndReason::Refused(Refusal::Build(version)) => (
            "The host has another version of the game",
            vec![
                format!("The host plays version {version}."),
                format!("This game is version {}.", build_label()),
                SAME_VERSION_NOTE.into(),
            ],
        ),
        EndReason::Refused(Refusal::Rules) => (
            "The host's game data differs from yours",
            vec!["Both players need the same files.".into()],
        ),
        EndReason::Refused(Refusal::Loadout) => (
            "The host does not offer your faction",
            vec!["Pick another one.".into()],
        ),
        EndReason::Version(theirs) => (
            "The host has another version of the game",
            vec![
                format!(
                    "The host speaks network version {theirs}, this game version {PROTOCOL_VERSION}."
                ),
                SAME_VERSION_NOTE.into(),
            ],
        ),
        EndReason::Desync(desync) => {
            let mut lines = no_winner();
            lines.push(format!("They differ since tick {}.", desync.tick.0));
            ("The two games no longer agree", lines)
        }
        EndReason::Violation(_) => (
            "The other game sent something this one does not understand",
            no_winner(),
        ),
        EndReason::Rejected => (
            "This game sent something the other one does not understand",
            no_winner(),
        ),
    };
    lines.extend(detail.map(str::to_owned));
    (title.to_owned(), lines)
}
