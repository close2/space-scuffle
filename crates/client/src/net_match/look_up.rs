//! Finding out what address a computer's name stands for, without holding up a frame.
//!
//! # Responsibility
//! [`NameServer`] looks names up on threads of their own, because a name can take seconds, and
//! [`LookUp`] is asked every frame whether one is done. An address in numbers is known at once.
//!
//! # Invariants
//! - No name is looked up twice at a time. Whoever asks for one that is being looked up waits for the
//!   same answer, so a silent name server has one thread waiting for it however often it is asked.

use std::fmt;
use std::io;
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use bevy::prelude::Resource;
use lockstep::UdpLink;

/// Who says what a name and a port stand for.
type Source = dyn Fn(&str, u16) -> io::Result<Vec<SocketAddr>> + Send + Sync;

/// Whom this client asks for the address of a name: the operating system, or a list of a test's own.
#[derive(Resource, Clone, Default)]
pub struct NameServer {
    /// In place of the operating system.
    source: Option<Arc<Source>>,
    /// The names that are being looked up.
    running: Arc<Mutex<Vec<Arc<Question>>>>,
}

impl fmt::Debug for NameServer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NameServer")
            .field("is_own", &self.source.is_some())
            .finish_non_exhaustive()
    }
}

/// A name that is looked up, and what was found.
#[derive(Debug)]
struct Question {
    host: String,
    port: u16,
    answer: OnceLock<io::Result<Vec<SocketAddr>>>,
}

impl NameServer {
    /// One that answers with what `source` says of a name and a port. It may take its time.
    #[must_use]
    pub fn of(
        source: impl Fn(&str, u16) -> io::Result<Vec<SocketAddr>> + Send + Sync + 'static,
    ) -> Self {
        Self {
            source: Some(Arc::new(source)),
            running: Arc::default(),
        }
    }

    /// What `host` at `port` stands for, as [`UdpLink::look_up`] gives it. Can take seconds.
    pub(crate) fn places(&self, host: &str, port: u16) -> io::Result<Vec<SocketAddr>> {
        match &self.source {
            Some(source) if host.parse::<IpAddr>().is_err() => {
                UdpLink::look_up(&source(host, port)?[..])
            }
            _ => UdpLink::look_up((host, port)),
        }
    }

    /// Begins to look up `host` at `port`, unless that is being done already. `is_name` says whether
    /// it is a name and no address in numbers.
    pub(crate) fn look_up(&self, host: &str, port: u16, is_name: bool) -> LookUp {
        let question = || {
            Arc::new(Question {
                host: host.to_owned(),
                port,
                answer: OnceLock::new(),
            })
        };
        if !is_name {
            return LookUp(question()).answered(UdpLink::look_up((host, port)));
        }
        let mut running = self.running.lock().unwrap_or_else(PoisonError::into_inner);
        let is_same = |it: &&Arc<Question>| it.host == host && it.port == port;
        if let Some(known) = running.iter().find(is_same) {
            return LookUp(Arc::clone(known));
        }
        let question = question();
        running.push(Arc::clone(&question));
        let (names, asked) = (self.clone(), Arc::clone(&question));
        std::thread::spawn(move || {
            let found = names.places(&asked.host, asked.port);
            let mut running = names.running.lock().unwrap_or_else(PoisonError::into_inner);
            running.retain(|it| !Arc::ptr_eq(it, &asked));
            LookUp(asked).answered(found);
        });
        LookUp(question)
    }
}

/// What a [`LookUp`] has found so far.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Found {
    /// Nothing yet: ask again next frame.
    Pending,
    /// Every address it is asked at, at most [`lockstep::MAX_PLACES`].
    At(Vec<SocketAddr>),
    /// No address was found: there is no such name, or nobody could be asked.
    Nowhere,
}

/// A computer that is being looked up.
#[derive(Debug)]
pub(crate) struct LookUp(Arc<Question>);

impl LookUp {
    /// This one, which has `found` that. Only the first answer counts.
    fn answered(self, found: io::Result<Vec<SocketAddr>>) -> Self {
        self.0.answer.get_or_init(|| found);
        self
    }

    /// What is known by now.
    pub(crate) fn found(&self) -> Found {
        match self.0.answer.get() {
            None => Found::Pending,
            Some(Ok(places)) => Found::At(places.clone()),
            Some(Err(_)) => Found::Nowhere,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;
    use std::time::{Duration, Instant};

    /// Waits for the thread of `looking`.
    fn answer(looking: &LookUp) -> Found {
        let begun = Instant::now();
        while looking.found() == Found::Pending && begun.elapsed() < Duration::from_secs(60) {
            std::thread::yield_now();
        }
        looking.found()
    }

    #[test]
    fn a_name_is_looked_up_once_at_a_time_however_often_it_is_asked_for() {
        let (asked, questions) = channel();
        let (say, answers) = channel();
        let answers = Mutex::new(answers);
        let names = NameServer::of(move |host, port| {
            asked.send(host.to_owned()).ok();
            let answers = answers.lock().unwrap_or_else(PoisonError::into_inner);
            answers.recv().ok();
            Ok(vec![([10, 0, 0, 1], port).into()])
        });
        let first = names.look_up("ada.example", 7250, true);
        // Whoever gives up does not end the question for the next one.
        drop(names.look_up("ada.example", 7250, true));
        let second = names.look_up("ada.example", 7250, true);
        assert_eq!(first.found(), Found::Pending);
        say.send(()).ok();
        let place = Found::At(vec![([10, 0, 0, 1], 7250).into()]);
        assert_eq!([answer(&first), answer(&second)], [place, answer(&first)]);
        assert_eq!(questions.try_iter().count(), 1);

        let later = names.look_up("ada.example", 7250, true);
        say.send(()).ok();
        assert_ne!(answer(&later), Found::Pending);
        assert_eq!(
            questions.try_iter().count(),
            1,
            "asked anew once it is done"
        );
        assert_ne!(
            names.look_up("10.0.0.2", 7250, false).found(),
            Found::Pending
        );
        assert_eq!(questions.try_iter().count(), 0, "a number is no name");
    }
}
