//! The way back into a match, as the two sessions speak of it.
//!
//! # Responsibility
//! [`Returning`] is the session of the player whose game was closed, until it plays again. The rest
//! is the partner's part, which goes on beside its running match. `rejoin` has the whole picture.
//!
//! # Invariants
//! - A [`Message::Return`] or [`Message::GiveUp`] without the proof of this match changes nothing and
//!   is not answered.
//! - The partner drops the old connection only when the record is asked for with the token of its
//!   offer, so by somebody who has the proof and receives at the address the record goes to.
//! - Whoever comes back speaks to the address the partner had. A partner that has moved shows with its
//!   hello that it waits ([`waiting_proof`]) and is answered where it is now. It is written to there
//!   once its offer, a newer update or the news of the end came from there, which all need this
//!   session's token. So does one that is asked at a second address (`UdpLink::look_at`).
//! - A returning side that hears nothing for [`PLACE_NOTICE`] says its [`Message::Return`] again beside
//!   the rest, because it may have moved and nothing else shows the partner where it is before it
//!   plays. The partner believes it only once the address it knows has been silent for
//!   [`PLACE_SILENCE`]: while the player is heard there, a late copy from elsewhere changes nothing.
//! - Of two players who both come back neither has the match. Each answers the other's
//!   [`Message::Return`], and the answer, not the question, ends a way back: only an answer is keyed to
//!   the session that runs now, so a late copy of an earlier question ends nothing.
//! - Another [`Message::Return`] of a new session is always heard, so a second crash on the way
//!   back is no worse than the first. A way back that ends before any of the record has come says no
//!   goodbye, so that there can be another.

use super::{EndReason, Lockstep, Phase, Role, Stage, MAX_REPLIES, OUTAGE_LIMIT, RECORD_PAUSE};
use crate::again::{renewed, MatchKey};
use crate::door::QUESTION_SILENCE;
use crate::farewell::Farewell;
use crate::giving_up::gives_up;
use crate::gone::Suspicion;
use crate::identity::MatchSetup;
use crate::link::Link;
use crate::message::{Coming, Goodbye, Message, Piece, OPEN_KEY};
use crate::outcome::{NoWinner, Outcome, Side};
use crate::play::{Desync, Play, Standing, Turn, Violation};
use crate::rejoin::{comes_back, read_package, write_package, History, RejoinError, ReturnStage};
use crate::transfer::{Arrivals, Shipment};
use sim_types::Tick;
use std::time::Duration;

/// How long a returning side hears nothing before it shows again where it is. The parts of a record
/// that do not arrive are sent twice a second.
const PLACE_NOTICE: Duration = Duration::from_secs(3);

/// How long the returning side must be silent at the address the partner knows before the partner looks
/// for it elsewhere. It speaks five times a second.
const PLACE_SILENCE: Duration = Duration::from_secs(1);

/// How the match of two players ended who both want back into it.
const BOTH_CLOSED: Outcome = Outcome::Nobody(NoWinner::BothClosed);

/// How the match of a player ended who does not come back into it.
const GAVE_UP: Outcome = Outcome::Nobody(NoWinner::GaveUp(Side::Own));

/// The session of a player who comes back.
#[derive(Debug)]
pub(super) struct Returning {
    key: MatchKey,
    /// The connection to the partner, once it has offered the match. It is `answered` once the
    /// record is on its way.
    pub(super) link: Option<Box<Link>>,
    arrivals: Arrivals,
    /// What the record holds, once it is here.
    replay: Option<(Standing, History)>,
}

impl Returning {
    const fn stage(&self) -> ReturnStage {
        match (&self.replay, &self.link) {
            (Some((_, history)), _) => {
                let (done, of) = history.progress();
                ReturnStage::Replays { done, of }
            }
            (None, Some(link)) if link.answered => ReturnStage::Receives,
            (None, _) => ReturnStage::Asks,
        }
    }

    pub(super) fn phase(&self) -> Phase<'_> {
        match (&self.replay, &self.link) {
            (Some(_), Some(link)) => Phase::Replaying(&link.setup),
            _ => Phase::Returning,
        }
    }

    /// Whether the partner has let this session in.
    pub(super) fn is_heard(&self) -> bool {
        self.stage() != ReturnStage::Asks
    }

    /// Why the way back ends once the partner has been silent for `silence`, if it does, and what the
    /// partner is told. Before any of the record has come it is told nothing: it may have let this
    /// session in all the same, and a goodbye would end the match that the player may ask for again.
    /// Until then this side asks for as long as any partner waits. A caller that knows since when this
    /// one does ends that sooner ([`Lockstep::stop_looking`]).
    pub(super) fn ending(&self, silence: Duration) -> Option<(EndReason, Option<Goodbye>)> {
        let (limit, reason, goodbye) = if self.is_heard() {
            (OUTAGE_LIMIT, EndReason::TimedOut, Some(Goodbye::TimedOut))
        } else {
            (OUTAGE_LIMIT, EndReason::NoAnswer, None)
        };
        (silence >= limit).then_some((reason, goodbye))
    }

    /// What this session, whose token is `token`, says again and again.
    pub(super) fn speak(&self, token: u64) -> Vec<u8> {
        match &self.link {
            Some(link) if link.answered => {
                let replay = self.replay.as_ref();
                let replayed = replay.map_or(Tick(0), |(_, history)| history.progress().0);
                Message::Coming(self.arrivals.coming(replayed)).encode(link.peer_token)
            }
            _ => self.ask(token),
        }
    }

    /// The request for the record, with the pass of the partner's offer once there is one.
    fn ask(&self, token: u64) -> Vec<u8> {
        let message = Message::Return {
            token,
            proof: self.key.proof(token),
            pass: self.link.as_ref().map_or(0, |link| link.peer_token),
        };
        message.encode(OPEN_KEY)
    }

    /// What shows a partner who has not been heard for `silence` where this session is, whose token is
    /// `token`, if [`Self::speak`] does not do so already.
    pub(super) fn show_place(&self, token: u64, silence: Duration) -> Option<Vec<u8>> {
        (self.is_heard() && silence >= PLACE_NOTICE).then(|| self.ask(token))
    }

    /// Whether `datagram` is the partner's first offer, an update newer than every one before, or the
    /// word that the match is over in place of an offer, so that it was sent from where the partner is
    /// now.
    pub(super) fn is_news(&self, datagram: &[u8], token: u64) -> bool {
        match (Message::decode(datagram, token), &self.link) {
            (Ok(Message::Offer { .. } | Message::Over(_)), None) => true,
            (Ok(Message::Update(update)), Some(link)) => update.sequence > link.newest,
            _ => false,
        }
    }

    /// The answer to the other player of the match, whose game was closed too and who asks this one,
    /// whose token is `token`, to be let in. A partner that has let this session in has the match, so
    /// nobody else is answered then.
    fn answer_return(&self, datagram: &[u8], token: u64) -> Option<Vec<u8>> {
        let (theirs, _) = comes_back(self.key, datagram)?;
        (theirs != token && !self.is_heard())
            .then(|| Message::Over(Some(BOTH_CLOSED)).encode(theirs))
    }

    /// The answer to a hello from an unknown address, if it is the partner's: what this session,
    /// whose token is `token`, says to the address it knows. It is shorter than the hello.
    pub(super) fn answer_waiting(&self, datagram: &[u8], token: u64) -> Option<Vec<u8>> {
        let Ok(Message::Hello {
            token: theirs,
            again: Some(proof),
            ..
        }) = Message::decode(datagram, OPEN_KEY)
        else {
            return None;
        };
        (proof == waiting_proof(self.key, theirs)).then(|| self.speak(token))
    }
}

/// What a guest in the interrupted match of `key`, whose session has `token`, shows with its hello:
/// that it waits there. It differs from [`MatchKey::proof`], which it does not give away: whoever
/// has that one may take a player's place.
pub(crate) fn waiting_proof(key: MatchKey, token: u64) -> u64 {
    renewed(key.proof(token), 0)
}

impl Lockstep {
    /// Makes this new session the way back into the match of `key`, which this player's game was
    /// closed in. It must be opened in the role and with the settings it had in that match.
    ///
    /// Once the partner has answered and sent the record, the phase is [`Phase::Replaying`]. The
    /// partner waits for up to [`OUTAGE_LIMIT`], if this side is heard: go on calling
    /// [`Self::advance`] and [`Self::outgoing`] between the ticks run again.
    #[must_use]
    pub fn coming_back(mut self, key: MatchKey) -> Self {
        self.stage = Stage::Returning(Box::new(Returning {
            key,
            link: None,
            arrivals: Arrivals::default(),
            replay: None,
        }));
        self
    }

    /// Returning side: looks for the partner no longer, with [`EndReason::TimedOut`]. The partner is told
    /// nothing and waits on, so this side may ask again with another session. Does nothing once this
    /// side plays again.
    pub fn stop_looking(&mut self) {
        if matches!(self.stage, Stage::Returning(_)) {
            self.end(EndReason::TimedOut, None);
        }
    }

    /// How far a player whose game was closed is on the way back: on their own side, and on the
    /// partner's while the match waits for them. `None` if nobody comes back.
    #[must_use]
    pub fn coming_back_stage(&self) -> Option<ReturnStage> {
        match &self.stage {
            Stage::Returning(back) => Some(back.stage()),
            Stage::Linked(link) => match &link.shipment {
                Some(shipment) => Some(match shipment.replay() {
                    Some((done, of)) => ReturnStage::Replays { done, of },
                    None => ReturnStage::Receives,
                }),
                // One that asked and fell silent is gone again.
                None => link
                    .asked_at
                    .filter(|&at| self.silence.length().saturating_sub(at) < QUESTION_SILENCE)
                    .map(|_| ReturnStage::Asks),
            },
            Stage::Open | Stage::Ended { .. } => None,
        }
    }

    /// The next recorded tick to run again, with the commands as [`Self::next_tick`] gave them, so
    /// that the caller treats it alike. `None` when all are run, and outside
    /// [`Phase::Replaying`].
    pub fn next_recorded(&mut self) -> Option<Turn> {
        match &mut self.stage {
            Stage::Returning(back) => back.replay.as_mut()?.1.next_tick(),
            _ => None,
        }
    }

    /// Takes this side's place in the match again. `tick` and `checksum` are those of the world the
    /// caller has built and run through the record. If it is not the partner's world, the session ends
    /// on both sides with [`EndReason::Desync`], as in a running match.
    ///
    /// # Errors
    /// [`RejoinError::NotReplaying`] outside [`Phase::Replaying`], and [`RejoinError::WrongTick`] if
    /// not every recorded tick was run. The session is then as before, for the caller to
    /// [`Self::leave`].
    pub fn rejoin(&mut self, tick: Tick, checksum: u64) -> Result<(), RejoinError> {
        let Stage::Returning(back) = &mut self.stage else {
            return Err(RejoinError::NotReplaying);
        };
        let Some((standing, _)) = &back.replay else {
            return Err(RejoinError::NotReplaying);
        };
        if tick.0 != standing.tick {
            return Err(RejoinError::WrongTick {
                rebuilt: tick,
                partner: Tick(standing.tick),
            });
        }
        if checksum != standing.checksum {
            let desync = Desync {
                tick,
                ours: checksum,
                theirs: standing.checksum,
            };
            self.end_on_desync(Err(desync));
            return Ok(());
        }
        let parts = back.replay.take().zip(back.link.take());
        let ((standing, history), mut link) = parts.ok_or(RejoinError::NotReplaying)?;
        let new = Play::new(link.play.own(), link.play.peer());
        link.play = new.resume(standing, history.into_log());
        link.play.count_down();
        self.connect(*link);
        Ok(())
    }

    /// Returning side: answers the other player at the address it knows if their game was closed too.
    pub(super) fn answer_other_return(&mut self, datagram: &[u8]) -> bool {
        let answer = self.answer_return(datagram);
        let is_answered = answer.is_some();
        self.outbox
            .extend(answer.filter(|_| self.outbox.len() < MAX_REPLIES));
        is_answered
    }

    /// Returning side: what the partner says.
    pub(super) fn receive_record(&mut self, datagram: &[u8]) -> bool {
        let Ok(message) = Message::decode(datagram, self.token) else {
            return false;
        };
        let Stage::Returning(back) = &mut self.stage else {
            return false;
        };
        match (message, &mut back.link) {
            (Message::Over(outcome), link) if link.as_ref().is_none_or(|link| !link.answered) => {
                let (token, key) = (self.token, back.key);
                let outcome = outcome.map(Outcome::from_peer);
                self.end(EndReason::NoMatch(outcome), None);
                // The other player may still ask, and this side is the only one who can tell them.
                if let (Some(BOTH_CLOSED), Stage::Ended { farewell, .. }) =
                    (outcome, &mut self.stage)
                {
                    *farewell = Some(Farewell::giving_up(token, key, BOTH_CLOSED));
                }
            }
            (Message::Offer { token, setup }, None) => self.take_offer(token, setup),
            // A late one, perhaps from before the partner was lost and found.
            (Message::Offer { .. }, Some(_)) => {}
            (Message::Piece(piece), Some(link)) => {
                link.answered = true;
                self.silence.end();
                self.take_piece(piece);
            }
            // The partner tells how it is. While the record is missing, that does not help this side:
            // a line that takes these and not the parts, which are longer, is no better than none.
            (Message::Update(update), Some(link)) => {
                link.newest = link.newest.max(update.sequence);
                if back.replay.is_some() {
                    self.silence.end();
                }
                if let Some(reason) = update.goodbye.and_then(super::reason_of) {
                    self.end(reason, Some(Goodbye::Heard));
                }
            }
            _ => return false,
        }
        true
    }

    fn take_offer(&mut self, peer_token: u64, setup: MatchSetup) {
        let is_ours = match &self.role {
            Role::Host(host, _) => {
                let guest = &setup.guest;
                setup == super::setup_with(host, guest.name.clone(), guest.loadout.clone())
            }
            Role::Guest(guest, _) => {
                setup.guest.name == guest.name && setup.guest.loadout == guest.loadout
            }
        };
        if !is_ours {
            self.end(EndReason::Violation(Violation::Offer), None);
            return;
        }
        let mut link = Link::new(self.token, peer_token, setup, self.is_host());
        if let Stage::Returning(back) = &mut self.stage {
            link.key = back.key;
            link.answered = false;
            back.link = Some(Box::new(link));
            self.silence.end();
            self.due = true;
        }
    }

    fn take_piece(&mut self, piece: Piece) {
        let Stage::Returning(back) = &mut self.stage else {
            return;
        };
        if back.replay.is_some() || !back.arrivals.take(piece) {
            return;
        }
        self.due = true;
        let Some((package, link)) = back.arrivals.whole().zip(back.link.as_ref()) else {
            return;
        };
        back.arrivals.clear();
        match read_package(&package, link.play.own(), link.play.peer()) {
            Ok(replay) => back.replay = Some(replay),
            Err(error) => {
                let reason = EndReason::Violation(Violation::Stream(error));
                self.end(reason, Some(Goodbye::Violation));
            }
        }
    }

    /// Whether the match waits for a player who has the record or gets it.
    pub(super) fn awaits_return(&self) -> bool {
        matches!(&self.stage, Stage::Linked(link) if link.shipment.is_some())
    }

    /// Ends the way back into a match for a player who does not want it any more, before the partner
    /// has let this session in, and returns whether it was there. The partner may have sent an offer
    /// or even the record meanwhile: it understands [`Message::GiveUp`] in any case.
    pub(super) fn give_up(&mut self) -> bool {
        let Stage::Returning(back) = &self.stage else {
            return false;
        };
        if back.is_heard() {
            return false;
        }
        self.stage = Stage::Ended {
            reason: EndReason::Left,
            farewell: Some(Farewell::giving_up(self.token, back.key, GAVE_UP)),
        };
        self.outbox.clear();
        true
    }

    /// Partner: answers a player of this match who asks to come back, whatever address they ask
    /// from, and ends it for one who does not come back. Nobody else gets an answer.
    pub(super) fn answer_return(&mut self, datagram: &[u8]) -> Option<Vec<u8>> {
        let link = match &mut self.stage {
            Stage::Linked(link) => link,
            Stage::Ended { farewell, .. } => return farewell.as_ref()?.answer_return(datagram),
            Stage::Returning(back) => return back.answer_return(datagram, self.token),
            Stage::Open => return None,
        };
        if gives_up(link.key, datagram).is_some() {
            // The turn handed out is finished first. It is said again.
            if link.play.is_unfinished() {
                return None;
            }
            self.end(EndReason::PeerGaveUp, Some(Goodbye::Heard));
            return self.answer_return(datagram);
        }
        let (token, _) = comes_back(link.key, datagram)?;
        // A repeat of what the record answers.
        if token == link.peer_token || link.play.is_unfinished() {
            return None;
        }
        if !can_return(link) {
            return Some(Message::Over(link.outcome).encode(token));
        }
        link.asked_at = Some(self.silence.length());
        let offer = Message::Offer {
            token: renewed(self.token, token),
            setup: link.setup.clone(),
        };
        Some(offer.encode(token))
    }

    /// Partner: whether `datagram` asks for the record, in which case the match goes on with the
    /// session that sent it. The old connection is not heard any more.
    pub(super) fn admit_return(&mut self, datagram: &[u8]) -> bool {
        let hosting = self.is_host();
        let Stage::Linked(link) = &mut self.stage else {
            return false;
        };
        let Some((peer_token, pass)) = comes_back(link.key, datagram) else {
            return false;
        };
        let token = renewed(self.token, peer_token);
        if pass != token || peer_token == link.peer_token || !can_return(link) {
            return false;
        }
        // It is asked for again five times a second.
        if !self.record_pause.is_zero() {
            return false;
        }
        self.record_pause = RECORD_PAUSE;
        let standing = link.play.readmit();
        let package = write_package(&standing, link.play.log().unwrap_or_default());
        let mut fresh = Link::new(token, peer_token, link.setup.clone(), hosting);
        std::mem::swap(&mut fresh.play, &mut link.play);
        fresh.key = link.key;
        fresh.answered = true;
        fresh.shipment = Shipment::new(package, Tick(standing.tick));
        self.token = token;
        self.connect(fresh);
        true
    }

    /// Partner: whether `datagram` is the request of the session that gets the record, said again.
    fn repeats_return(&self, datagram: &[u8]) -> bool {
        let Stage::Linked(link) = &self.stage else {
            return false;
        };
        link.shipment.is_some()
            && comes_back(link.key, datagram) == Some((link.peer_token, self.token))
    }

    /// Partner: whether `datagram`, which came from an unknown address, shows that the player who gets
    /// the record is there now.
    pub(super) fn follow_return(&mut self, datagram: &[u8]) -> bool {
        let is_there = self.silence.length() >= PLACE_SILENCE && self.repeats_return(datagram);
        if is_there {
            self.silence.end();
            self.due = true;
        }
        is_there
    }

    /// Partner: whether `datagram`, which came from the address it knows, is a sign of life of the
    /// player who gets the record and has nothing of it yet.
    pub(super) fn hear_return_again(&mut self, datagram: &[u8]) -> bool {
        let is_heard = self.repeats_return(datagram);
        if is_heard {
            self.silence.end();
        }
        is_heard
    }

    /// Partner: how far the returning side is, and that it is there.
    pub(super) fn receive_coming(&mut self, coming: Coming) -> bool {
        if let Stage::Linked(link) = &mut self.stage {
            // A late one of a player who plays again says nothing.
            if let Some(shipment) = &mut link.shipment {
                shipment.confirm(coming);
                link.suspicion = Suspicion::default();
                self.silence.end();
            }
        }
        true
    }
}

/// Whether the match of `link` can be entered again: it is past its first tick and not decided, no
/// turn is handed out, the other player has not left and the record is whole.
fn can_return(link: &Link) -> bool {
    let play = &link.play;
    play.tick() > 0
        && !play.is_unfinished()
        && !link.peer_left
        && link.outcome.is_none()
        && play.log().is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::identity::{Identity, Label, LabelError, RulesDigest, Seat, Slug};
    use crate::message::{MAX_CHUNK, MAX_PIECES};
    use crate::session::GuestConfig;
    use crate::wire::WireError;
    use sim_types::PlayerSlot;
    use std::net::{IpAddr, Ipv4Addr};

    const PARTNER: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);

    fn setup(guest: &str) -> Result<MatchSetup, LabelError> {
        let seat = |slot: usize, name| {
            Ok::<_, LabelError>(Seat {
                slot: PlayerSlot::ALL[slot],
                name: Label::new(name)?,
                loadout: Slug::new("start")?,
            })
        };
        Ok(MatchSetup {
            map: Slug::new("canyon")?,
            map_digest: RulesDigest(1),
            seed: 1,
            host: seat(0, "Ann")?,
            guest: seat(1, guest)?,
        })
    }

    /// A returning guest that has read `messages` of a partner who has its proof and its token.
    fn after(messages: &[Message]) -> Result<Lockstep, LabelError> {
        let guest = GuestConfig {
            identity: Identity {
                build: Label::new("test")?,
                rules: RulesDigest(1),
            },
            name: Label::new("Ben")?,
            loadout: Slug::new("start")?,
        };
        let mut session = Lockstep::join(guest, 9).coming_back(MatchKey::of(1, 2));
        for message in messages {
            session.receive(PARTNER, &message.encode(9));
        }
        Ok(session)
    }

    fn part(count: usize, index: usize, bytes: Vec<u8>) -> Message {
        Message::Piece(Piece {
            count,
            index,
            bytes,
        })
    }

    #[test]
    fn a_hostile_partner_ends_the_way_back_and_nothing_else() -> Result<(), LabelError> {
        let offer = |guest| setup(guest).map(|setup| Message::Offer { token: 5, setup });
        let session = after(&[offer("Eve")?])?;
        let foreign = EndReason::Violation(Violation::Offer);
        assert_eq!(session.phase(), Phase::Ended(&foreign));

        // A record before the offer is nobody's.
        let session = after(&[part(1, 0, vec![0; 40])])?;
        assert_eq!(session.phase(), Phase::Returning);
        assert_eq!(session.dropped(), 1);

        // Claims to be long, then is of another length, then never comes whole.
        let long = part(MAX_PIECES, 1, vec![0; MAX_CHUNK]);
        let short = part(1, 0, vec![0; 40]);
        let session = after(&[offer("Ben")?, long, short])?;
        assert_eq!(session.coming_back_stage(), Some(ReturnStage::Receives));

        // Four billion ticks in a few bytes.
        let mut bytes = vec![0xFF, 0xFF, 0xFF, 0xFF, 0x0F];
        bytes.extend([0; 40]);
        let mut session = after(&[offer("Ben")?, part(1, 0, bytes)])?;
        let cut = EndReason::Violation(Violation::Stream(WireError::Truncated));
        assert_eq!(session.phase(), Phase::Ended(&cut));
        let goodbye = session.outgoing().map(|it| Message::decode(&it, 5));
        let is_told = matches!(goodbye, Some(Ok(Message::Update(update)))
            if update.goodbye == Some(Goodbye::Violation));
        assert!(is_told);
        Ok(())
    }
}
