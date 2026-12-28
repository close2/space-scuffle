//! From a decided match over a network to the next one against the same player.
//!
//! # Responsibility
//! Owns [`LastMatch`], what is kept of a decided match: how to reach the other player again and
//! where they are, in words. [`follow_last_match`] tells the other side where this player is and
//! reads where that one is.
//!
//! # How it fits
//! ```text
//! verdict shown         the session is told the outcome, which the other player hears if their game was
//!                       closed and they come back too late (`lockstep::Outcome`)
//!                       note_decided; from now on both sides tell each other where they are
//! Play again pressed    play_again, on the result window or the setup screen: the setup screen
//!                       opens and resume_again asks for the same session, host or guest
//! both have pressed     the guest shows that it is the one of the last match, and the match loads
//!                       without a question
//! the other one parts   a guest is brought back with the reason, a host waits for anybody
//! ```
//!
//! # Invariants
//! - Where the other player is comes from the last match's own session only (`Whereabouts`), so
//!   nobody else can put a word on the result window.
//! - Only [`NetScreens::play_again`] takes the other player without a question. A host that presses
//!   `Host` is asked about everybody.

use bevy::prelude::*;
use lockstep::{MatchKey, NoWinner, Outcome, Side, Whereabouts, WonBy};
use sim_types::{MatchResult, PlayerId};

use super::names::Players;
use super::view::{NetButton, NetView, Role, Sign, Stand};
use super::{NetRequest, NetScreens};
use crate::battle_hud::result::ResultScreen;
use crate::battle_pipeline::session::BattleSession;
use crate::net_match::farewells::Farewells;
use crate::net_match::NetMatch;
use crate::skirmish::{SetupPhase, SkirmishSetup};

/// What is kept of the last decided match.
#[derive(Debug, Clone)]
pub(super) struct LastMatch {
    key: MatchKey,
    players: Players,
    /// What opened its session.
    request: NetRequest,
    /// Whether this player is still in that session.
    is_here: bool,
    /// The last word of where the other player is.
    peer: Option<Whereabouts>,
    /// Whether the other player's game is not heard at present.
    is_silent: bool,
}

impl LastMatch {
    /// Whether the other player has parted for good.
    fn is_gone(&self) -> bool {
        self.peer.is_some_and(Whereabouts::is_final)
    }

    /// Whether the other player waits for this one.
    fn is_asked_for(&self) -> bool {
        self.peer == Some(Whereabouts::Again) && !self.is_silent
    }

    /// Says where the other player is, once they have told.
    fn words(&self) -> Option<String> {
        let name = self.players.peer.shown();
        let place = self.peer?;
        if self.is_silent && !place.is_final() {
            return Some(format!("{name}'s game does not answer at the moment."));
        }
        Some(match place {
            Whereabouts::Result => format!("{name} still reads the result of the last match."),
            Whereabouts::Setup => format!("{name} is on the setup screen."),
            Whereabouts::Again => format!("{name} wants to play again."),
            Whereabouts::Elsewhere => format!("{name} has gone on to another match."),
            Whereabouts::Closed => format!("{name} has closed the game."),
        })
    }
}

impl NetScreens {
    /// Notes that the match of `key`, which this session has played, is decided.
    pub(super) fn note_decided(&mut self, key: MatchKey) {
        let was_played = matches!(
            self.view,
            NetView::Playing(_) | NetView::Ended { played: true, .. }
        );
        if !was_played || self.last.as_ref().is_some_and(|last| last.key == key) {
            return;
        }
        let request = match self.role {
            Some(Role::Host) => self.hosted.clone().map(NetRequest::Host),
            Some(Role::Guest) => self.joined.clone().map(NetRequest::Join),
            None => None,
        };
        if let Some((request, players)) = request.zip(self.players.clone()) {
            self.last = Some(LastMatch {
                key,
                players,
                request,
                is_here: true,
                peer: None,
                is_silent: false,
            });
        }
    }

    /// Notes where the other player of the last match is, or that nothing is heard of them.
    pub(super) fn note_peer(&mut self, place: Option<Whereabouts>) {
        if let Some(last) = &mut self.last {
            last.is_silent = place.is_none();
            last.peer = place.or(last.peer);
        }
    }

    /// Whether this session has played a decided match, after which the result window offers
    /// another one.
    #[must_use]
    pub fn has_decided_match(&self) -> bool {
        self.last.as_ref().is_some_and(|last| last.is_here)
    }

    /// Whether the other player of the last match can still be waited for.
    #[must_use]
    pub fn can_play_again(&self) -> bool {
        self.last.as_ref().is_some_and(|last| !last.is_gone())
    }

    /// What the result window says of the other player: nothing while they read theirs.
    #[must_use]
    pub fn result_note(&self) -> Option<String> {
        let last = self.last.as_ref().filter(|last| last.is_here)?;
        let is_news = last.is_silent || last.peer != Some(Whereabouts::Result);
        is_news.then(|| last.words()).flatten()
    }

    /// What the setup screen says beside its choices when the other player of the last match waits
    /// for this one.
    #[must_use]
    pub fn setup_note(&self) -> Option<String> {
        let last = self.last.as_ref()?;
        (!self.is_on() && last.is_asked_for())
            .then(|| last.words())
            .flatten()
    }

    /// Goes on to another match with the player of the last one, on the same port or address and
    /// with the same names, factions and map, as soon as the setup screen is open.
    pub fn play_again(&mut self) {
        if self.can_play_again() {
            self.leave();
            self.wants_again = true;
        }
    }

    /// Hosts or asks once more if [`Self::play_again`] was asked for and nothing else since.
    /// Returns whether it did.
    pub(super) fn resume_again(&mut self) -> bool {
        if !std::mem::take(&mut self.wants_again) || self.is_on() {
            return false;
        }
        let Some(last) = &self.last else {
            return false;
        };
        let (key, players) = (last.key, last.players.clone());
        match last.request.clone() {
            NetRequest::Host(mut request) => {
                request.last_match = Some(key);
                self.wait_for_guest(request, None);
            }
            NetRequest::Join(mut request) => {
                request.last_match = Some(key);
                self.ask_host(request);
            }
            _ => return false,
        }
        self.players = Some(players);
        true
    }

    /// The key of the last match if `request` is to the host of it, who may be waiting for this
    /// player.
    pub(super) fn key_for(&self, request: &NetRequest) -> Option<MatchKey> {
        let last = self.last.as_ref().filter(|last| !last.is_gone())?;
        let is_same = match (request, &last.request) {
            (NetRequest::Join(now), NetRequest::Join(then)) => now.address == then.address,
            (NetRequest::Host(now), NetRequest::Host(then)) => now.port == then.port,
            _ => false,
        };
        is_same.then_some(last.key)
    }

    /// Whether the session that is being arranged is the next one with the player of the last
    /// match, who is waited for by name.
    fn expects_last(&self) -> bool {
        match self.role {
            Some(Role::Host) => self.hosted.as_ref().and_then(|it| it.last_match),
            Some(Role::Guest) => self.joined.as_ref().and_then(|it| it.last_match),
            None => None,
        }
        .is_some()
    }

    /// Why a guest need not wait for its last host any longer, if that one has parted.
    pub(super) fn waits_in_vain(&self) -> Option<String> {
        let is_waiting = matches!(
            self.view,
            NetView::Joining { .. } | NetView::Busy | NetView::Asking { .. }
        );
        let last = self.last.as_ref().filter(|last| last.is_gone())?;
        (is_waiting && self.expects_last())
            .then(|| last.words())
            .flatten()
    }

    /// The first lines of the sign of a player who waits for the one of the last match: where that
    /// one is, and what happens next.
    fn expecting(&self) -> Option<(&LastMatch, Vec<String>)> {
        let last = self.last.as_ref().filter(|_| self.expects_last())?;
        let mut lines = Vec::from_iter(last.words());
        if !last.is_gone() {
            let name = last.players.peer.shown();
            lines.push(format!(
                "The match loads as soon as {name} plays again too."
            ));
        }
        Some((last, lines))
    }

    /// Puts whom a host waits for before the lines of its `sign`.
    pub(super) fn name_expected_guest(&self, sign: &mut Sign) {
        if let Some((last, lines)) = self.expecting() {
            if !last.is_gone() {
                sign.title = format!("Waiting for {}", last.players.peer.shown());
            }
            sign.lines.splice(0..0, lines);
        }
    }

    /// The sign of a guest that waits for its last host.
    pub(super) fn expected_host_sign(&self) -> Option<Sign> {
        let (last, lines) = self.expecting()?;
        Some(Sign {
            title: format!("Waiting for {}", last.players.peer.shown()),
            lines,
            buttons: &[NetButton::Cancel],
            ..Sign::default()
        })
    }

    /// Forgets that this player is in the session of the last match, which is being left.
    pub(super) fn part_from_last(&mut self) {
        self.wants_again = false;
        if let Some(last) = &mut self.last {
            last.is_here = false;
        }
    }

    /// Where this player is, for the other one of the last match.
    fn own_place(&self, setup: SetupPhase) -> Whereabouts {
        let is_here = self.last.as_ref().is_some_and(|last| last.is_here);
        match (self.role, &self.view) {
            _ if is_here => Whereabouts::Result,
            _ if self.wants_again => Whereabouts::Again,
            (None, _) if matches!(setup, SetupPhase::Open | SetupPhase::Opening) => {
                Whereabouts::Setup
            }
            // Until the other side is in the next match too, it may not know of it.
            (Some(_), NetView::Playing(stand)) if !matches!(stand, Stand::PeerLoads) => {
                Whereabouts::Elsewhere
            }
            (Some(_), _) if self.returns => Whereabouts::Again,
            // A match against the computer, or a session for somebody else.
            _ => Whereabouts::Elsewhere,
        }
    }
}

/// How a match of `own` and `peer` with this `result` ended for `own`, once it has. `defeated` and
/// `has_surrendered` say so of a player.
fn outcome(
    result: MatchResult,
    [own, peer]: [PlayerId; 2],
    defeated: impl Fn(PlayerId) -> bool,
    has_surrendered: impl Fn(PlayerId) -> bool,
) -> Option<Outcome> {
    Some(match result {
        MatchResult::InProgress => return None,
        MatchResult::Victory { winner, .. } => {
            let (winner, loser) = if winner == own {
                (Side::Own, peer)
            } else {
                (Side::Peer, own)
            };
            let by = if has_surrendered(loser) {
                WonBy::Surrender
            } else {
                WonBy::Destruction
            };
            Outcome::Won { winner, by }
        }
        // A stalemate defeats nobody.
        MatchResult::Draw { .. } if defeated(own) => Outcome::Nobody(NoWinner::BothFell),
        MatchResult::Draw { .. } => Outcome::Nobody(NoWinner::Stalemate),
    })
}

/// Tells the session of `net` how its match ended, once the player reads it in `result`.
fn tell_outcome(net: &mut NetMatch, battle: &BattleSession, result: &ResultScreen) {
    // The battle of an earlier match may still show its own result.
    if result.verdict().is_none() || !net.drives(battle.commands.generation()) {
        return;
    }
    let Some((own, peer)) = net.local_seat().zip(net.peer_seat()) else {
        return;
    };
    let presented = battle.frames.presented();
    let defeated = |player: PlayerId| {
        let slot = player.slot();
        slot.is_some_and(|slot| presented.players[slot.index()].defeated)
    };
    let outcome = outcome(
        presented.match_result,
        [own.slot.id(), peer.slot.id()],
        defeated,
        |player| result.has_surrendered(player),
    );
    if let Some(outcome) = outcome {
        net.set_outcome(outcome);
    }
}

/// Keeps the two players of a decided match in touch. Allocates nothing but once for each match.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
pub(in crate::skirmish) fn follow_last_match(
    mut screens: ResMut<'_, NetScreens>,
    mut net: Option<ResMut<'_, NetMatch>>,
    mut farewells: ResMut<'_, Farewells>,
    setup: Res<'_, SkirmishSetup>,
    result: Res<'_, ResultScreen>,
    battle: Res<'_, BattleSession>,
) {
    if let Some(net) = &mut net {
        tell_outcome(net, &battle, &result);
    }
    let key = net.as_ref().and_then(|net| net.match_key());
    if let Some(key) = key.filter(|_| result.verdict().is_some()) {
        screens.note_decided(key);
    }
    let Some(key) = screens.last.as_ref().map(|last| last.key) else {
        return;
    };
    let place = screens.own_place(setup.phase());
    let mut peer = None;
    if let Some(net) = &mut net {
        net.tell_whereabouts(key, place);
        peer = net.peer_whereabouts(key);
    }
    farewells.tell_whereabouts(key, place);
    if place.is_final() {
        // They have been told. Whoever comes back from here on asks like anybody else.
        screens.last = None;
        return;
    }
    screens.note_peer(peer.or_else(|| farewells.peer_whereabouts(key)));
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim_types::Tick;

    #[test]
    fn what_the_other_player_is_told_is_what_this_one_reads() {
        let players @ [own, peer] = [PlayerId(1), PlayerId(0)];
        let nobody = |_: PlayerId| false;
        let tick = Tick(9);
        let won = |winner| MatchResult::Victory { winner, tick };
        let told = |winner, by| Some(Outcome::Won { winner, by });
        for (winner, loser, side) in [(own, peer, Side::Own), (peer, own, Side::Peer)] {
            assert_eq!(
                outcome(won(winner), players, |it| it == loser, nobody),
                told(side, WonBy::Destruction)
            );
            assert_eq!(
                outcome(won(winner), players, |it| it == loser, |it| it == loser),
                told(side, WonBy::Surrender)
            );
        }
        let draw = MatchResult::Draw { tick };
        let stalemate = Some(Outcome::Nobody(NoWinner::Stalemate));
        assert_eq!(outcome(draw, players, nobody, nobody), stalemate);
        let both_fell = Some(Outcome::Nobody(NoWinner::BothFell));
        assert_eq!(outcome(draw, players, |_| true, nobody), both_fell);
        assert_eq!(
            outcome(MatchResult::InProgress, players, nobody, nobody),
            None
        );
    }
}
