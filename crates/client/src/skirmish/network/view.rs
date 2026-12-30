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

use std::net::Ipv4Addr;
use std::time::Duration;

use lockstep::{
    EndReason, GoneHint, Label, LastGuest, MatchSetup, Phase, Question, Refusal, ReturnStage, Seat,
    Wait, LOADING_LIMIT, OUTAGE_LIMIT, OUTAGE_NOTICE, PROTOCOL_VERSION, QUESTION_SILENCE,
};
use sim_core::scenario::{PlayerSetup, SCENARIO_FORMAT_VERSION};
use sim_types::UnitTypeId;

use super::addresses::{HostAddress, Reach};
use super::back::outcome_sign;
use super::entry::{JoinAddress, NAME_CHARACTERS};
use super::names::Named;
use super::pace::TimeLeft;
use super::shown_addresses::ShownAddresses;
use super::Pane;
use crate::battle_hud::model::write_clock;
use crate::content_identity::{build_label, map_slug};
use crate::runtime_battle::BattleScenarioFile;
use crate::skirmish::content::{FactionChoice, MapChoice, SkirmishContent};

/// The line of a sign over a match that stands still while this player's surrender waits.
pub const SURRENDER_WAITS_NOTE: &str = "Your surrender counts when the match goes on.";

/// The line of an interrupted match about leaving it.
pub const LEAVE_NOTE: &str =
    "If you leave now, the match ends for good and has no winner: you do not lose it.";

/// What two players whose games do not simulate alike can do about it.
pub const SAME_VERSION_NOTE: &str =
    "Both players need the same version: get the newest one on both computers, then try again.";

/// How long turns may be late before the screen says so.
pub const LATE_NOTICE: Duration = Duration::from_millis(500);

/// How long a host waits for a first guest before the screen says what may keep one out: longer
/// than it takes to read out an address and type it.
pub const QUIET_NOTICE: Duration = Duration::from_secs(30);

/// How long a match is interrupted before the screen speaks of a new address: longer than a cut that
/// mends itself, and about as long as a router takes to start again.
pub const MOVED_NOTICE: Duration = Duration::from_secs(30);

/// How much shorter than [`OUTAGE_LIMIT`] an interruption may have been that is told as that long.
const OUTAGE_ROUNDING: Duration = Duration::from_secs(30);

/// How the search for a lost host at an address beside the one it had stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Search {
    /// It is looked up, or asked, and has not answered.
    Asked,
    /// It is a name for which no address was found.
    Unknown,
    /// It stands for nothing but the place where the host was before.
    SamePlace,
    /// The host is there, and heard.
    Found,
}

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
    /// Whether the first tick of the match has run here.
    pub has_ticked: bool,
    /// How long an interrupted match still waits for the other side.
    pub outage_left: Option<Duration>,
    /// What speaks for the other side's game having been closed.
    pub gone_hint: Option<GoneHint>,
    /// How far a player whose game was closed is on the way back into the match.
    pub coming_back: Option<ReturnStage>,
    /// Real time since the report before.
    pub since: Duration,
    /// Time this side may still pause.
    pub pause_left: Duration,
    /// Time the other side may still pause.
    pub peer_pause_left: Duration,
    /// What is left of the countdown after an interruption, before which no pause counts.
    pub countdown_left: Duration,
    /// How long this side has waited for a guest.
    pub waited: Duration,
    /// Who wants to play with this host.
    pub question: Option<Question<'a>>,
    /// What became of the last guest that got no match with this host.
    pub last_guest: Option<&'a LastGuest>,
    /// How the search for the lost host beside the address it had stands, and where it is looked for,
    /// if there is one.
    pub search: Option<(Search, &'a JoinAddress)>,
    /// How long the other player's game may still wait at the most for this side, which looks for it to
    /// come back into the match, if that can be told.
    pub waits_left: Option<Duration>,
    /// Whether the other player is in this home network.
    pub peer_is_near: bool,
    /// Whether the agreed map is here, but is not the one the host has.
    pub map_differs: bool,
    /// What else to say about the end: where a desync is written down, or what failed here.
    pub detail: Option<&'a str>,
}

/// How an interrupted match stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Outage {
    /// Whole seconds the match still waits for the other side.
    pub left: u64,
    /// What speaks for the other side's game having been closed.
    pub hint: Option<GoneHint>,
    /// How far the other player is on the way back, while they are heard.
    pub coming: Option<ReturnStage>,
}

impl Outage {
    /// How the match of `report` stands, if it is interrupted.
    fn of(report: &SessionReport<'_>) -> Option<Self> {
        let left = report.outage_left?;
        let is_heard = OUTAGE_LIMIT.saturating_sub(left) < QUESTION_SILENCE;
        Some(Self {
            left: whole_seconds(left),
            hint: report.gone_hint,
            // The session itself forgets one who only asked and fell silent.
            coming: report
                .coming_back
                .filter(|stage| *stage == ReturnStage::Asks || is_heard),
        })
    }

    /// Whether the other player has been away for so long that one of the two may have a new address.
    /// A game that says it was started again has been reached at the one it has.
    pub(super) fn may_have_moved(self) -> bool {
        let is_reached = !matches!(self.hint, None | Some(GoneHint::PortClosed));
        let lasts = OUTAGE_LIMIT.as_secs().saturating_sub(self.left);
        self.coming.is_none() && !is_reached && lasts >= MOVED_NOTICE.as_secs()
    }
}

/// What becomes of a match that has begun if this player leaves it now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Leaving {
    /// The other player wins it.
    Loses,
    /// It is interrupted, so nobody wins it.
    NoWinner,
}

impl Leaving {
    /// The question before the player leaves.
    #[must_use]
    pub const fn question(self) -> &'static str {
        match self {
            Self::Loses => "Leave this match? You will lose it.",
            Self::NoWinner => "Leave this match? It ends for good and has no winner.",
        }
    }
}

/// How a running match goes on, or why it stands still.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Stand {
    /// It runs, or waits too briefly to mention.
    #[default]
    Running,
    /// The other side still builds its world.
    PeerLoads,
    /// The other side's turns are late.
    Late {
        /// How it stands, once it counts as interrupted.
        outage: Option<Outage>,
    },
    /// A player has paused it.
    Paused {
        /// Whether this player did.
        by_us: bool,
        /// Whether the other one did.
        by_peer: bool,
        /// Whole seconds until it goes on by itself. They do not run while it is interrupted.
        left: u64,
        /// How it stands, if it is interrupted too.
        outage: Option<Outage>,
    },
    /// It was interrupted, both players are there again, and it goes on after a countdown.
    Resuming {
        /// Whole seconds until then.
        left: u64,
    },
}

impl Stand {
    /// What `report` means for a match that has begun here.
    pub(super) fn of(report: &SessionReport<'_>) -> Self {
        let outage = Outage::of(report);
        let is_coming = outage.is_some_and(|outage| outage.coming.is_some());
        match report.wait {
            // The last turns of the closed game may still run, and the wait begins anew.
            None | Some(Wait::NotDue | Wait::Unfinished | Wait::Peer(_)) if is_coming => {
                Self::Late { outage }
            }
            None | Some(Wait::NotDue | Wait::Unfinished | Wait::NoMatch) => Self::Running,
            Some(Wait::Loading) => Self::PeerLoads,
            Some(Wait::Peer(late)) if late < LATE_NOTICE => Self::Running,
            Some(Wait::Peer(_)) => Self::Late { outage },
            // The other side has fallen silent once more.
            Some(Wait::Resuming(_)) if outage.is_some() => Self::Late { outage },
            Some(Wait::Resuming(left)) => Self::Resuming {
                left: whole_seconds(left),
            },
            Some(Wait::Paused { by_us, by_peer }) => {
                let own = report.pause_left * u32::from(by_us);
                let theirs = report.peer_pause_left * u32::from(by_peer);
                Self::Paused {
                    by_us,
                    by_peer,
                    left: whole_seconds(own.max(theirs) + report.countdown_left),
                    outage,
                }
            }
        }
    }

    /// How an interrupted match stands, or `None` while it is not interrupted.
    pub(super) const fn outage(self) -> Option<Outage> {
        match self {
            Self::Late { outage } | Self::Paused { outage, .. } => outage,
            Self::Running | Self::PeerLoads | Self::Resuming { .. } => None,
        }
    }
}

/// `time` in seconds, rounded up, so that a countdown reaches zero when the time is over.
pub(super) fn whole_seconds(time: Duration) -> u64 {
    time.as_millis().div_ceil(1000).try_into().unwrap_or(0)
}

/// Someone who wants to play with this host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Guest {
    /// The question the player answers.
    pub question: u64,
    /// The guest as the screens name them.
    pub named: Named,
    /// Their place and what they want to play.
    pub seat: Seat,
    /// Whether the player said yes.
    pub accepted: bool,
    /// How many others ask behind them.
    pub others: usize,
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
        /// The addresses to pass on.
        addresses: ShownAddresses,
        /// Who wants to play.
        guest: Option<Box<Guest>>,
        /// What became of the last guest that got no match.
        last_guest: Option<LastGuest>,
        /// Why the last guest's match did not begin or go on, if there was one.
        last_match: Option<String>,
        /// Whether this has taken [`QUIET_NOTICE`].
        quiet: bool,
        /// Whether anybody has got through to this computer.
        reached: bool,
    },
    /// This player asks a host, who has not answered.
    Joining {
        /// The address asked.
        address: String,
    },
    /// The host's player is asked whether this one may play.
    Asking {
        /// The match.
        setup: Box<MatchSetup>,
        /// Whether the map of this name here is not the host's.
        map_differs: bool,
    },
    /// The host has not put its last match away.
    Busy,
    /// Both sides know the match and this one's world is not built.
    Agreed {
        /// The match.
        setup: Box<MatchSetup>,
        /// Whether the map of this name here is not the host's.
        map_differs: bool,
    },
    /// This player's game was closed in the match, and is on the way back into it.
    Returning(ReturnStage),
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

impl NetView {
    /// The guest whose question a waiting host reads.
    pub(super) fn guest_mut(&mut self) -> Option<&mut Named> {
        match self {
            Self::Hosting {
                guest: Some(guest), ..
            } => Some(&mut guest.named),
            _ => None,
        }
    }
}

/// A button of a [`Sign`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(usize)]
pub enum NetButton {
    /// Stop hosting or asking.
    Cancel,
    /// Put the IPv6 address into the clipboard.
    Copy,
    /// The same again, after it has been done.
    Copied,
    /// Play with the guest that asks.
    Accept,
    /// Do not.
    Decline,
    /// Go back into the match this player's game was closed in.
    GoBack,
    /// Do not, and forget it.
    GiveUp,
    /// Ask for the lost host at the typed address too.
    Seek,
    /// End the local player's pause.
    Resume,
    /// Leave a match that stands still.
    Leave,
    /// Wait for a player again after a match whose guest has gone.
    WaitAgain,
    /// Go to the choices of the setup screen, after a match or past an offered one.
    Setup,
    /// Leave the game.
    Exit,
    /// Do leave the way back into a match.
    YesLeave,
    /// Do leave it and the game.
    YesExit,
    /// Do give up the offered match.
    YesGiveUp,
    /// Take none of these three.
    Keep,
}

/// Number of [`NetButton`]s.
pub const NET_BUTTONS: usize = 17;

impl NetButton {
    /// Whether it does something with the address in the sign's field, so that Enter there presses it.
    #[must_use]
    pub const fn takes_address(self) -> bool {
        matches!(self, Self::GoBack | Self::Seek)
    }

    /// The word on the button.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Cancel => "Cancel",
            Self::Copy => "Copy the IPv6 address",
            Self::Copied => "Copied",
            Self::Accept => "Accept",
            Self::Decline => "Decline",
            Self::GoBack => "Back into the match",
            Self::GiveUp => "Give it up",
            Self::Seek => "Look there too",
            Self::Resume => "Resume",
            Self::Leave => "Leave the match",
            Self::WaitAgain => "Wait for a player",
            Self::Setup => "Match setup",
            Self::Exit => "Exit",
            Self::YesLeave => "Yes, leave",
            Self::YesExit => "Yes, exit",
            Self::YesGiveUp => "Yes, give up",
            Self::Keep => "Keep the match",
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
    /// What is typed into the field under the lines, if there is one: the address of the host.
    pub field: Option<String>,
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

/// The addresses of `all` that `reach` can use, as a guest types them. `None` if there are none.
pub(super) fn joined(all: &[HostAddress], reach: Reach) -> Option<String> {
    let texts: Vec<String> = all
        .iter()
        .filter(|known| known.reach == reach)
        .map(|known| known.address.to_string())
        .collect();
    (!texts.is_empty()).then(|| texts.join(" or "))
}

/// What a host on `port` with `addresses` passes on to a friend at home, in a VPN and elsewhere.
fn ways_to_join(port: u16, addresses: &[HostAddress]) -> Vec<String> {
    let mut lines = vec![match joined(addresses, Reach::Home) {
        Some(home) => format!("In your home network, the other player joins {home}"),
        None => "This computer has no address in a home network.".into(),
    }];
    if let Some(private) = joined(addresses, Reach::PrivateNetwork) {
        lines.push(format!(
            "Only inside the same VPN or virtual network: {private}"
        ));
    }
    if let Some(public) = joined(addresses, Reach::Everywhere) {
        lines.push(format!(
            "For a friend outside your home who has IPv6 too, allow UDP port {port} to this computer \
             in your router's IPv6 firewall. They join {public}"
        ));
        lines.push(format!(
            "If that does not work, forward UDP port {port} over IPv4 in your router to this computer."
        ));
    } else {
        lines.push(format!(
            "For a friend outside your home, forward UDP port {port} in your router to this computer."
        ));
    }
    lines.push(format!(
        "They join your internet address with :{port} after it. Your router's page shows it, or \
         a web search for \"what is my IP\"."
    ));
    lines
}

/// The sign of a host on `port` that nobody has joined, for [`QUIET_NOTICE`] if `quiet` and
/// nobody has got through to it.
pub(super) fn hosting_sign(
    port: u16,
    shown: &ShownAddresses,
    last_guest: Option<&LastGuest>,
    quiet: bool,
) -> Sign {
    let addresses = shown.now();
    let mut lines = if addresses.is_empty() {
        vec![
            "This computer has no address in a network, so nobody can join. Connect it to one, \
             and its address appears here."
                .into(),
        ]
    } else {
        ways_to_join(port, addresses)
    };
    // Before the addresses, which look as they did.
    lines.splice(0..0, shown.change_words());
    if quiet && !addresses.is_empty() {
        lines.push(format!(
            "Nobody has asked to join yet. One of you hosts and the other joins: if both pressed \
             Host, one of you cancels and picks \"{}\". If your friend has tried to join, check \
             1. the address they typed; 2. the firewall of this computer, which must let the game \
             in; 3. outside your home, UDP port {port} in your router.",
            Pane::Join.label()
        ));
    }
    lines.extend(last_guest.map(last_guest_words));
    if let Some(LastGuest::TurnedAway(Refusal::Build(_))) = last_guest {
        lines.push(SAME_VERSION_NOTE.into());
    }
    Sign {
        title: "Waiting for a player".into(),
        lines,
        buttons: match (joined(addresses, Reach::Everywhere), shown.is_copied()) {
            (None, _) => &[NetButton::Cancel],
            (Some(_), false) => &[NetButton::Cancel, NetButton::Copy],
            (Some(_), true) => &[NetButton::Cancel, NetButton::Copied],
        },
        aloud: addresses
            .iter()
            .map(|known| known.address.to_string())
            .collect(),
        ..Sign::default()
    }
}

/// What a waiting host reads about the last guest that got no match.
fn last_guest_words(guest: &LastGuest) -> String {
    match guest {
        LastGuest::Gone(name) => format!("{} does not ask any more.", shown_name(name)),
        LastGuest::Unplayable(name) => format!(
            "{} cannot play this match: their game does not have the same map.",
            shown_name(name)
        ),
        LastGuest::TurnedAway(Refusal::Build(_)) => {
            "The last guest was turned away: they have another version of the game.".into()
        }
        LastGuest::TurnedAway(Refusal::Rules) => {
            "The last guest was turned away: their game data differs from yours.".into()
        }
        LastGuest::TurnedAway(Refusal::Loadout) => {
            "The last guest was turned away: their faction is not offered here.".into()
        }
        LastGuest::Barred => {
            "Somebody has tried to join, but this computer did not let the game answer them. Allow \
             the game in its firewall, or in the VPN if one is on."
                .into()
        }
        // The player has done that, and is not told.
        LastGuest::TurnedAway(Refusal::Declined) => "You declined the last guest.".into(),
    }
}

/// The lines that say what this player and `peer` play, and the place of each among the lines,
/// which are `before` them.
fn side_lines(
    own: &str,
    (peer, theirs): (&str, &Seat),
    before: usize,
    content: &SkirmishContent,
) -> ([String; 2], Vec<(usize, Option<UnitTypeId>)>) {
    let mut factions = content.factions.iter();
    let ours = factions.find(|faction| faction.loadout_slug == own);
    let theirs = offered_faction(theirs, content);
    let label = |faction: Option<&FactionChoice>| {
        faction.map_or_else(String::new, |faction| faction.label.clone())
    };
    let hall = |faction: Option<&FactionChoice>| faction.and_then(|faction| faction.hall);
    (
        [
            format!("You play {}", label(ours)),
            format!("{peer} plays {}", label(theirs)),
        ],
        vec![(before, hall(ours)), (before + 1, hall(theirs))],
    )
}

/// The sign of a host, whose player plays `own`, that `guest` wants to play with.
pub(super) fn question_sign(guest: &Guest, own: &str, content: &SkirmishContent) -> Sign {
    let name = guest.named.shown();
    let (lines, sides) = side_lines(own, (name, &guest.seat), 0, content);
    let mut lines = Vec::from(lines);
    match guest.others {
        0 => {}
        1 => lines.push("Another player asks as well.".into()),
        others => lines.push(format!("{others} other players ask as well.")),
    }
    let (title, buttons): (_, &[NetButton]) = if guest.accepted {
        (format!("{name} joins"), &[])
    } else {
        (
            format!("{name} wants to play"),
            &[NetButton::Decline, NetButton::Accept],
        )
    };
    Sign {
        title,
        lines,
        buttons,
        sides,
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

/// The sign of a guest whose question the player `host` reads, with the match of `setup`.
pub(super) fn asking_sign(setup: &MatchSetup, host: &str, content: &SkirmishContent) -> Sign {
    let mut lines = Vec::new();
    if let Some(map) = find_map(setup, content) {
        let (width, height) = map.size;
        lines.push(format!("Map: {}, {width} × {height} cells", map.title));
        lines.push(map.description.clone());
    }
    let own = setup.guest.loadout.as_str();
    let (named, sides) = side_lines(own, (host, &setup.host), lines.len(), content);
    lines.extend(named);
    lines.push(format!("The match loads as soon as {host} accepts."));
    Sign {
        title: format!("Waiting for {host} to accept"),
        lines,
        buttons: &[NetButton::Cancel],
        sides,
        ..Sign::default()
    }
}

/// The sign of a guest whose host has not put its last match away. `host` is its player's name,
/// if this guest has heard it.
pub(super) fn busy_sign(host: Option<&str>) -> Sign {
    let host = host.unwrap_or("The host");
    Sign {
        title: format!("{host} is still in a match"),
        lines: vec![format!(
            "Your question waits. {host} reads it when they wait for a player again."
        )],
        buttons: &[NetButton::Cancel],
        ..Sign::default()
    }
}

/// What a player reads in a match against `peer` that is interrupted.
///
/// Nobody here can know whether a silent game still runs, so the lines say what follows if it does
/// and if it does not, and a hint only changes which is likelier. While `peer` comes back, no time
/// is told but the `catch_up` they still need, because none runs out. A match that `is_paused` too does
/// not go on once they are back, so that is not said.
fn outage_lines(
    Outage { left, hint, coming }: Outage,
    peer: &str,
    catch_up: Option<TimeLeft>,
    is_paused: bool,
) -> Vec<String> {
    if let Some(stage) = coming {
        let mut lines = vec![coming_words(stage, catch_up)];
        if !is_paused {
            lines.push("The match goes on by itself when they are ready.".into());
        }
        lines.push(LEAVE_NOTE.into());
        return lines;
    }
    let mut lines = match hint {
        None => vec![
            format!("The connection to {peer} is interrupted."),
            "If their game was closed, they can start it again and come back.".into(),
        ],
        Some(GoneHint::PortClosed) => vec![
            format!("{peer}'s computer answers, but their game seems to be closed."),
            "They can start it again and come back into this match.".into(),
        ],
        Some(GoneHint::AsksAgain) => vec![
            format!("{peer} asks for a new match, so their game was probably started again."),
            "They may still be able to come back into this one. For a new match, leave, then host \
             again."
                .into(),
        ],
        Some(GoneHint::Forgotten) => vec![
            format!(
                "{peer}'s game does not know this match any more. It was probably started again."
            ),
            "They may still be able to come back into this one. For a new match, leave, then join \
             them again."
                .into(),
        ],
    };
    let mut patience = String::from(if is_paused {
        "The match waits for them for "
    } else {
        "The match goes on by itself when they are back. It waits for "
    });
    write_clock(&mut patience, left);
    patience.push_str(" more.");
    lines.push(patience);
    lines.push(LEAVE_NOTE.into());
    lines
}

/// What a host reads whose guest `peer` may look for it at an address it does not have any more.
pub(super) fn own_move_line(peer: &str) -> String {
    format!(
        "If your router was started again, your internet address may have changed. If {peer} joined by a \
         number, tell {peer} the new one: they can type it into their game. A web search for \"what is my \
         IP\" on this computer shows it. A name is looked up again by itself."
    )
}

/// What a guest reads whose host `peer` may have a new address, above the field for that. While the host
/// is looked for by a name (`is_named`), nothing needs typing yet.
pub(super) fn host_move_line(peer: &str, is_named: bool) -> String {
    if is_named {
        return format!(
            "If that does not find {peer}, ask {peer} for their address in numbers and type it here:"
        );
    }
    format!(
        "If {peer}'s router was started again, their address may have changed. Ask {peer} for the new \
         one and type it here:"
    )
}

/// The title of the field for the address of `peer`, who hosts.
pub(super) fn host_field(peer: &str) -> String {
    format!("Address of {peer}'s game")
}

/// What a player reads if no address was found for the name `host`. No system tells reliably whether there
/// is no such name or nobody could be asked: the standard library gives words and no code for it on Linux
/// and macOS, and Windows calls a name unknown in either case. So this is true and of use in both.
pub(super) fn unknown_name(host: &str) -> String {
    format!(
        "No computer was found by the name {host}. Check the name. If it is right, try again in a moment, \
         or type the number, like 192.168.1.20."
    )
}

/// How the search for `peer` at `address` stands.
pub(super) fn search_line(search: Search, peer: &str, address: &JoinAddress) -> Option<String> {
    match search {
        Search::Asked if address.is_name() => Some(format!(
            "Looking for {peer} at {} too, and still where they were before. The name is looked up again \
             every 15 seconds.",
            address.host
        )),
        Search::Asked => Some(format!(
            "Looking for {peer} at {address} too, and still where they were before."
        )),
        Search::Unknown => Some(format!(
            "No computer was found by the name {}. Check the name. If it is right, just wait: it is looked up \
             again every 15 seconds.",
            address.host
        )),
        Search::SamePlace if address.is_name() => Some(format!(
            "The name {} still leads to the address where {peer} was before. Nobody answers there \
             yet. The name is looked up again every 15 seconds.",
            address.host
        )),
        Search::SamePlace => Some(format!(
            "{address} is the address where {peer} was before. Nobody answers there yet."
        )),
        Search::Found => None,
    }
}

/// What a player reads of the other one, who is at `stage` of the way back and needs `catch_up` for
/// the rest of the match's past, if that can be told.
fn coming_words(stage: ReturnStage, catch_up: Option<TimeLeft>) -> String {
    match stage {
        ReturnStage::Asks => "Their game is open again and is looking for this match.".into(),
        ReturnStage::Receives => "Their game is open again and is loading this match.".into(),
        ReturnStage::Replays { done, of } => {
            let percent = u64::from(done.0) * 100 / u64::from(of.0.max(1));
            let left = catch_up.map(|left| format!(". {}", left.words()));
            format!(
                "Their game is catching up: {percent} %{}",
                left.unwrap_or_default()
            )
        }
    }
}

/// The sign of a match that stands still, or `None` while it runs. `catch_up` is how long `peer` still
/// needs who comes back, if that can be told.
pub(super) fn stand_sign(stand: Stand, peer: &str, catch_up: Option<TimeLeft>) -> Option<Sign> {
    let waiting = |lines| Sign {
        title: format!("Waiting for {peer}"),
        lines,
        buttons: &[NetButton::Leave],
        ..Sign::default()
    };
    Some(match stand {
        Stand::Running => return None,
        // Without a button: it would go away under the pointer, and the match menu leads out.
        Stand::Resuming { left } => Sign {
            title: format!("The match goes on in {left}"),
            lines: vec![
                format!("You and {peer} are both here again."),
                "You can look around. Orders you give now count when it goes on.".into(),
            ],
            ..Sign::default()
        },
        Stand::PeerLoads => waiting(vec!["Their game is still loading.".into()]),
        Stand::Late { outage } => {
            let lines = outage.map(|outage| outage_lines(outage, peer, catch_up, false));
            let mut sign = waiting(lines.unwrap_or_else(|| {
                let notice = OUTAGE_NOTICE.as_secs();
                vec![format!(
                    "If this lasts longer than {notice} seconds, you can leave without losing."
                )]
            }));
            if outage.is_some_and(|outage| outage.coming.is_some()) {
                sign.title = format!("{peer} is coming back");
            }
            sign
        }
        Stand::Paused {
            by_us,
            by_peer,
            left,
            outage,
        } => {
            let who = match (by_us, by_peer) {
                (true, true) => format!("You and {peer} paused the match."),
                (true, false) => "You paused the match.".into(),
                (false, _) => format!("{peer} paused the match."),
            };
            let mut lines = vec![who];
            if let Some(outage) = outage {
                let mut time = format!("Once {peer} is back, the pause can last ");
                write_clock(&mut time, left);
                time.push_str(" more.");
                lines.push(time);
                lines.extend(outage_lines(outage, peer, catch_up, true));
            } else {
                let mut time = String::from("It goes on by itself in ");
                write_clock(&mut time, left);
                lines.push(time);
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

/// Why a match against `peer` is over that had stood interrupted for `stood` here when it ended. The
/// other side may have stopped waiting before this one, whose player then has not waited so long.
fn waited_words(peer: &str, stood: Duration) -> String {
    if stood + OUTAGE_ROUNDING < OUTAGE_LIMIT {
        return format!(
            "{peer}'s game says that it heard nothing from this one and stopped waiting."
        );
    }
    let minutes = OUTAGE_LIMIT.as_secs() / 60;
    format!("The match waited {minutes} minutes for {peer}, but they did not come back.")
}

/// What is said of a player who gave an interrupted match up that had stood for `stood` here. The last word
/// of one who is heard, or to a computer that slept, tells of an interruption that this game has not seen.
fn interrupted_words(stood: Option<Duration>) -> &'static str {
    if stood.is_some_and(|stood| !stood.is_zero()) {
        "The match was interrupted when they did."
    } else {
        "Their game says that the match was interrupted when they did."
    }
}

/// Why a match did not start that both sides had agreed on.
fn not_loaded_words() -> String {
    let minutes = LOADING_LIMIT.as_secs() / 60;
    // A pause before the first tick counts too.
    format!("After {minutes} minutes it was still loading, or paused before it began.")
}

/// What is said of `peer`, who left with a word of the end that this side's match does not bear out.
fn disputed_words(peer: &str) -> String {
    format!(
        "{peer} left. Their game says that the match was decided before, but in this game it was not."
    )
}

/// What a guest checks whom nobody answers at `address`, in the order of the host's own list in
/// [`hosting_sign`].
fn checks(address: &JoinAddress) -> String {
    let port = address.port;
    let mut words = format!(
        "Check 1. the address, {address}, and that the host is still waiting; 2. the firewall of \
         the host's computer, which must let the game in; 3. outside the host's home, UDP port \
         {port} in the host's router."
    );
    // Many routers do not lead their own internet address back into the home.
    let is_home = |ip: Ipv4Addr| ip.is_private();
    if !address.host.parse().is_ok_and(is_home) {
        words.push_str(" In the host's home, join the home address instead.");
    }
    words
}

/// The words for the end of a session: a short title and what follows from it. `own` is this
/// player's name if the match had begun on screen, `stood` how long it was interrupted when it ended, if
/// its first tick had run, `address` the one a guest asked, and `detail` whatever else is known.
pub(super) fn end_words(
    reason: &EndReason,
    (own, stood): (Option<&str>, Option<Duration>),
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
            let why = "Their game does not have the same map.";
            return (format!("{peer} does not play this match"), vec![why.into()]);
        }
        EndReason::PeerGaveUp => {
            let mut lines = vec![interrupted_words(stood).to_owned()];
            lines.extend(no_winner());
            lines.extend(detail.map(str::to_owned));
            return (format!("{peer} left the match"), lines);
        }
        EndReason::Unanswered => {
            let why = "They may have stopped waiting for a player. Ask them, then join again.";
            return (format!("{peer} does not answer any more"), vec![why.into()]);
        }
        EndReason::Refused(Refusal::Declined) => {
            return (format!("{peer} declined to play"), Vec::new());
        }
        EndReason::NoMatch(outcome) => outcome_sign(*outcome, peer),
        EndReason::Disputed(_) => {
            let mut lines = vec![disputed_words(peer)];
            lines.extend(no_winner());
            ("The two games do not agree on the end", lines)
        }
        EndReason::NotLoaded => {
            return ("The match did not start".into(), vec![not_loaded_words()]);
        }
        EndReason::TimedOut => {
            if own.is_none() {
                return (format!("The connection to {peer} was lost"), Vec::new());
            }
            if let Some(stood) = stood {
                let mut lines = vec![waited_words(peer, stood)];
                lines.extend(no_winner());
                ("Connection lost", lines)
            } else {
                let why = format!("The connection to {peer} was lost before it began.");
                ("The match did not start", vec![why])
            }
        }
        EndReason::NoAnswer => ("Nobody answers at this address", vec![checks(address)]),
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
            lines.push(format!("The difference was found at tick {}.", desync.tick.0));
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
