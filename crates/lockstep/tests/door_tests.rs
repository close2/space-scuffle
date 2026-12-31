//! Who gets a match with a host: its player's yes and no, guests that go or come back, several at
//! once, and strangers who want to be a nuisance.
//!
//! # Responsibility
//! Drives one host session and any number of guests over the simulated network, by the rules of
//! `UdpLink` for who is answered where. What follows the agreement is `session_tests.rs`'s.

#[path = "support/network.rs"]
mod network;

use lockstep::{
    EndReason, LastGuest, Lockstep, Phase, Refusal, ASKING_SILENCE, MAX_PER_ADDRESS,
    QUESTION_SILENCE,
};
use network::{
    guest_config, host_config, label, machine, offered, Address, AnyError, Network, TestResult,
    Weather,
};
use std::time::Duration;

const SECOND: Duration = Duration::from_secs(1);
const FRAME: Duration = Duration::from_millis(20);

/// Time for a question and its answer to arrive over the poorest of these networks.
const A_MOMENT: Duration = Duration::from_secs(3);

const HOST: Address = 0;

struct Lobby {
    host: Lockstep,
    /// The address of the host's peer, once it has one.
    peer: Option<Address>,
    /// The guests' programs and where they run.
    guests: Vec<(Address, Lockstep)>,
    /// Where copies of all that the guests say come from too, if anywhere.
    copier: Option<Address>,
    network: Network,
    now: u64,
    /// Sessions made so far, for tokens.
    made: u64,
}

impl Lobby {
    fn open(weather: Weather) -> Result<Self, AnyError> {
        Ok(Self {
            host: Lockstep::host(host_config(["a", "b"], 5)?, 1_111)?,
            peer: None,
            guests: Vec::new(),
            copier: None,
            network: Network::new(weather, 9),
            now: 0,
            made: 0,
        })
    }

    fn join(&mut self, address: Address, name: &str) -> TestResult {
        let mut config = guest_config("b")?;
        config.name = label(name)?;
        self.made += 1;
        let session = Lockstep::join(config, 2_000 + self.made);
        self.guests.push((address, session));
        Ok(())
    }

    fn run(&mut self, duration: Duration) -> TestResult {
        let end = self.now + u64::try_from(duration.as_millis())?;
        while self.now < end {
            self.now += u64::try_from(FRAME.as_millis())?;
            for (from, datagram) in self.network.arrivals(self.now, HOST) {
                self.take(from, &datagram);
            }
            self.host.advance(FRAME);
            while let Some(datagram) = self.host.outgoing() {
                if let Some(peer) = self.peer {
                    self.network.send(self.now, HOST, peer, &datagram);
                }
            }
            for (address, session) in &mut self.guests {
                for (_, datagram) in self.network.arrivals(self.now, *address) {
                    session.receive(machine(HOST), &datagram);
                }
                session.advance(FRAME);
                while let Some(datagram) = session.outgoing() {
                    self.network.send(self.now, *address, HOST, &datagram);
                    if let Some(copier) = self.copier {
                        self.network.send(self.now, copier, HOST, &datagram);
                    }
                }
            }
        }
        Ok(())
    }

    /// Gives the host a datagram, and sends its answer.
    fn take(&mut self, from: Address, datagram: &[u8]) {
        if self.peer.is_some_and(|peer| peer != from) {
            if self.host.receive_from_elsewhere(datagram) {
                self.peer = Some(from);
            } else if let Some(answer) = self.host.answer_elsewhere(machine(from), datagram) {
                self.network.send(self.now, HOST, from, &answer);
            }
            return;
        }
        self.host.receive(machine(from), datagram);
        if self.peer.is_none() {
            while let Some(answer) = self.host.outgoing() {
                self.network.send(self.now, HOST, from, &answer);
            }
            if !matches!(self.host.phase(), Phase::Waiting) {
                self.peer = Some(from);
            }
        }
    }

    /// Takes the guests away and returns the last hello of each and its address, out of the network's
    /// log.
    fn last_hellos(&mut self) -> Result<Vec<(Address, Vec<u8>)>, AnyError> {
        let guests = std::mem::take(&mut self.guests);
        let log = self.network.log.take().unwrap_or_default();
        let last_of = |(address, _): (Address, Lockstep)| {
            let own = log.iter().rfind(|(from, _, _)| *from == address);
            let (_, _, hello) = own.ok_or("a hello")?;
            Ok((address, hello.clone()))
        };
        guests.into_iter().map(last_of).collect()
    }

    /// The name in the question that stands, and how many ask behind it.
    fn question(&self) -> Option<(&str, usize)> {
        let question = self.host.question()?;
        Some((question.name.as_str(), question.others))
    }

    fn say(&mut self, yes: bool) -> TestResult {
        let id = self.host.question().ok_or("nobody asks")?.id;
        self.host.answer(id, yes);
        Ok(())
    }

    fn guest(&self, index: usize) -> Phase<'_> {
        self.guests[index].1.phase()
    }
}

#[test]
fn a_match_is_offered_after_the_hosts_yes_and_not_before() -> TestResult {
    let mut lobby = Lobby::open(Weather::ROUGH)?;
    lobby.join(1, "Ben")?;
    // However long the host's player thinks about it.
    lobby.run(600 * SECOND)?;
    assert_eq!(lobby.host.phase(), Phase::Waiting);
    assert_eq!(lobby.question(), Some(("Ben", 0)));
    let Phase::Asking(shown) = lobby.guest(0) else {
        return Err(format!("{:?}", lobby.guest(0)).into());
    };
    assert_eq!(shown.host.name.as_str(), "Ann", "it knows who decides");
    let shown = shown.clone();
    lobby.say(true)?;
    assert!(lobby.host.question().is_some_and(|it| it.accepted));
    lobby.run(A_MOMENT)?;
    assert_eq!(offered(&lobby.host), Some(shown.clone()));
    assert_eq!(offered(&lobby.guests[0].1), Some(shown));
    assert_eq!(lobby.question(), None);
    Ok(())
}

#[test]
fn a_guest_that_was_refused_may_ask_again() -> TestResult {
    let mut lobby = Lobby::open(Weather::ROUGH)?;
    lobby.join(1, "Ben")?;
    lobby.run(A_MOMENT)?;
    let first = lobby.host.question().ok_or("a question")?.id;
    lobby.say(false)?;
    assert_eq!(lobby.question(), None);
    lobby.run(A_MOMENT)?;
    let declined = EndReason::Refused(Refusal::Declined);
    assert_eq!(lobby.guest(0), Phase::Ended(&declined));
    assert_eq!(lobby.host.phase(), Phase::Waiting);
    assert_eq!(lobby.host.last_guest(), None, "the host's player knows");

    lobby.join(101, "Ben")?;
    lobby.run(A_MOMENT)?;
    assert_eq!(lobby.question(), Some(("Ben", 0)));
    // A press that was meant for the first question.
    lobby.host.answer(first, true);
    lobby.run(A_MOMENT)?;
    assert_eq!(lobby.host.phase(), Phase::Waiting);
    lobby.say(true)?;
    lobby.run(A_MOMENT)?;
    assert!(offered(&lobby.guests[1].1).is_some());
    Ok(())
}

/// How a guest goes.
type Way = fn(&mut Lobby);

#[test]
fn a_guest_that_goes_takes_its_question_with_it() -> TestResult {
    let ben = label("Ben")?;
    let gone = || LastGuest::Gone(ben.clone());
    let ways: [(Way, Duration, LastGuest); 3] = [
        (|lobby| lobby.guests[0].1.leave(), SECOND, gone()),
        (
            |lobby| lobby.guests[0].1.decline(),
            SECOND,
            LastGuest::Unplayable(ben.clone()),
        ),
        // Its program was killed.
        (|lobby| lobby.guests.clear(), QUESTION_SILENCE, gone()),
    ];
    for (go, after, last) in ways {
        // Said yes to or not, as long as the guest has not heard it.
        for accepted in [false, true] {
            let mut lobby = Lobby::open(Weather::CLEAR)?;
            lobby.join(1, "Ben")?;
            lobby.run(SECOND)?;
            go(&mut lobby);
            if accepted {
                lobby.say(true)?;
            }
            lobby.run(after + FRAME)?;
            assert_eq!(lobby.question(), None);
            assert_eq!(lobby.host.phase(), Phase::Waiting);
            assert_eq!(lobby.host.last_guest(), Some(&last));
        }
    }
    Ok(())
}

/// The host's yes and the guest's goodbye pass each other on the way.
#[test]
fn a_guest_that_goes_as_it_is_accepted_does_not_leave_the_host_loading() -> TestResult {
    let mut lobby = Lobby::open(Weather {
        delay: 100,
        ..Weather::CLEAR
    })?;
    lobby.join(1, "Ben")?;
    lobby.run(SECOND)?;
    lobby.say(true)?;
    while matches!(lobby.host.phase(), Phase::Waiting) {
        lobby.run(FRAME)?;
    }
    lobby.guests[0].1.leave();
    lobby.run(SECOND)?;
    assert_eq!(lobby.host.phase(), Phase::Ended(&EndReason::PeerLeft));
    Ok(())
}

#[test]
fn a_host_that_goes_is_missed_by_those_who_ask() -> TestResult {
    let mut lobby = Lobby::open(Weather::ROUGH)?;
    lobby.join(1, "Ben")?;
    lobby.run(A_MOMENT)?;
    lobby.network.weather.cut = true;
    lobby.run(ASKING_SILENCE + SECOND)?;
    assert_eq!(lobby.guest(0), Phase::Ended(&EndReason::Unanswered));
    Ok(())
}

/// The second one waits through the first one's match, and its question stands as soon as the
/// host waits for a player again.
#[test]
fn of_two_guests_one_plays_and_the_other_knows_that_it_waits() -> TestResult {
    let mut lobby = Lobby::open(Weather::ROUGH)?;
    lobby.join(1, "Ben")?;
    lobby.run(SECOND)?;
    // Behind the same router as the first.
    lobby.join(101, "Cid")?;
    lobby.run(A_MOMENT)?;
    assert_eq!(lobby.question(), Some(("Ben", 1)));
    assert!(matches!(lobby.guest(1), Phase::Asking(_)));
    lobby.say(true)?;
    lobby.run(A_MOMENT)?;
    assert!(offered(&lobby.guests[0].1).is_some());
    assert_eq!(lobby.guest(1), Phase::Busy);
    lobby.guests[0].1.leave();
    lobby.run(20 * SECOND)?;
    assert_eq!(lobby.host.phase(), Phase::Ended(&EndReason::PeerLeft));
    assert_eq!(lobby.guest(1), Phase::Busy, "the host reads the result");

    lobby.host = Lockstep::host(host_config(["a", "b"], 6)?, 1_112)?;
    lobby.peer = None;
    lobby.run(A_MOMENT)?;
    assert_eq!(lobby.question(), Some(("Cid", 0)));
    lobby.say(true)?;
    lobby.run(A_MOMENT)?;
    assert_eq!(offered(&lobby.guests[1].1).map(|setup| setup.seed), Some(6));
    Ok(())
}

/// A program that asks under a new name as soon as it is refused, twice at a time.
#[test]
fn a_stranger_that_insists_is_soon_hardly_heard_and_blocks_nobody() -> TestResult {
    let mut lobby = Lobby::open(Weather::CLEAR)?;
    for port in 0..20 {
        lobby.join(100 * port + 6, "Eve")?;
    }
    lobby.run(SECOND)?;
    lobby.join(1, "Ben")?;
    lobby.run(SECOND)?;
    let behind = MAX_PER_ADDRESS;
    assert_eq!(lobby.question(), Some(("Eve", behind)), "Ben is behind her");
    let mut refused = 0;
    for _ in 0..600 {
        if lobby.question().is_some_and(|(name, _)| name == "Eve") {
            lobby.say(false)?;
            refused += 1;
        }
        lobby.run(SECOND)?;
        for index in 0..lobby.guests.len() {
            if matches!(lobby.guest(index), Phase::Ended(_)) {
                let address = lobby.guests[index].0;
                assert_eq!(address % 100, 6);
                lobby.guests.remove(index);
                lobby.join(address, "Eve")?;
            }
        }
        if refused == MAX_PER_ADDRESS {
            assert_eq!(lobby.question().map(|(name, _)| name), Some("Ben"));
        }
    }
    assert!(refused <= 12, "{refused} questions in ten minutes");
    Ok(())
}

/// Programs at eight addresses take every place, and go on with their last hello whatever they are told.
/// The host's player says no to all of them.
#[test]
fn strangers_who_ask_on_after_a_no_keep_no_friend_out() -> TestResult {
    let mut lobby = Lobby::open(Weather::CLEAR)?;
    for index in 0..16 {
        lobby.join(100 * (index % 2) + 10 + index / 2, "Eve")?;
    }
    lobby.network.log = Some(Vec::new());
    lobby.run(SECOND)?;
    let last = lobby.last_hellos()?;
    let mut refused = 0;
    for step in 0..600 {
        for (address, hello) in &last {
            lobby.take(*address, hello);
        }
        lobby.run(SECOND / 5)?;
        if step == 20 {
            lobby.join(1, "Ben")?;
        }
        match lobby.question() {
            Some(("Ben", _)) => {
                assert!(refused >= 16, "all places were taken: {refused}");
                return Ok(());
            }
            Some(_) => {
                lobby.say(false)?;
                refused += 1;
            }
            None => {}
        }
    }
    Err(format!("{refused} were refused, and Ben is {:?}", lobby.guest(0)).into())
}

/// Two at one address were refused and ask on. A third there waits as long as after any no.
#[test]
fn refused_guests_keep_no_place_from_others_at_their_address() -> TestResult {
    let mut lobby = Lobby::open(Weather::CLEAR)?;
    for port in 0..2 {
        lobby.join(100 * port + 1, "Eve")?;
    }
    lobby.network.log = Some(Vec::new());
    lobby.run(SECOND)?;
    let last = lobby.last_hellos()?;
    lobby.say(false)?;
    lobby.say(false)?;
    lobby.join(201, "Ben")?;
    for _ in 0..50 {
        for (address, hello) in &last {
            lobby.take(*address, hello);
        }
        lobby.run(SECOND / 5)?;
        if lobby.question().is_some_and(|(name, _)| name == "Ben") {
            return Ok(());
        }
    }
    Err(format!("{:?}", lobby.question()).into())
}

/// Hellos with the address of somebody else as their sender.
#[test]
fn who_does_not_receive_at_its_address_gets_no_question_and_short_answers() -> TestResult {
    let mut host = Lockstep::host(host_config(["a", "b"], 5)?, 1_111)?;
    let mut first = None;
    for sender in 0..50 {
        let mut guest = Lockstep::join(guest_config("b")?, u64::from(sender));
        let hello = guest.outgoing().ok_or("a guest asks at once")?;
        host.receive(machine(sender), &hello);
        let answer = host.outgoing().ok_or("a pass")?;
        assert!(answer.len() < hello.len());
        assert_eq!(host.outgoing(), None, "one for one");
        first.get_or_insert((guest, answer));
    }
    assert_eq!(host.question(), None);
    // What one address was given does not serve at another.
    let (mut guest, pass) = first.ok_or("a guest")?;
    guest.receive(machine(HOST), &pass);
    let hello = guest.outgoing().ok_or("the pass is used at once")?;
    host.receive(machine(1), &hello);
    assert_eq!(host.question(), None);
    host.receive(machine(0), &hello);
    assert!(host.question().is_some());
    Ok(())
}

/// A second port of the guest's own router, or a program beside it, sends copies of all it says. The
/// host may take one of them for the hello that its yes is for.
#[test]
fn a_guest_whose_hellos_are_copied_gets_its_match_in_whatever_order_they_arrive() -> TestResult {
    let weather = Weather {
        delay: 10,
        jitter: 60,
        ..Weather::CLEAR
    };
    for seed in 0..1_000 {
        let mut lobby = Lobby::open(weather)?;
        lobby.network = Network::new(weather, seed);
        lobby.copier = Some(101);
        lobby.join(1, "Ben")?;
        lobby.run(SECOND)?;
        lobby.say(true)?;
        lobby.run(A_MOMENT)?;
        assert!(offered(&lobby.host).is_some(), "seed {seed}");
        assert!(offered(&lobby.guests[0].1).is_some(), "seed {seed}");
        lobby.copier = None;
        lobby.run(SECOND)?;
        assert_eq!(lobby.peer, Some(1), "seed {seed}");
    }
    Ok(())
}

/// The guest's router, or the network it is in, changes just as the host says yes.
#[test]
fn a_guest_that_moves_before_the_offer_arrives_gets_it_where_it_is() -> TestResult {
    for now_at in [101, 2] {
        let mut lobby = Lobby::open(Weather::CLEAR)?;
        lobby.network.log = Some(Vec::new());
        lobby.join(1, "Ben")?;
        lobby.run(SECOND)?;
        lobby.say(true)?;
        let log = lobby.network.log.take().unwrap_or_default();
        let hello = log.iter().rfind(|(from, _, _)| *from == 1);
        let (_, _, hello) = hello.ok_or("a hello")?;
        lobby.take(1, hello);
        assert_eq!(lobby.peer, Some(1));

        // At another machine its pass is worth nothing, so a forged sender gets no offer.
        let answer = lobby.host.answer_elsewhere(machine(2), hello);
        assert!(answer.is_some_and(|answer| answer.len() < hello.len() / 2));
        lobby.guests[0].0 = now_at;
        lobby.run(A_MOMENT)?;
        assert!(offered(&lobby.guests[0].1).is_some(), "at {now_at}");
        assert_eq!(lobby.peer, Some(now_at));
    }
    Ok(())
}
