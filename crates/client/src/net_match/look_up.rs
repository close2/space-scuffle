//! Finding out what address a computer's name stands for, without holding up a frame.
//!
//! # Responsibility
//! [`LookUp`] runs [`UdpLink::look_up`] on a thread of its own, because a name can take seconds, and is
//! asked every frame whether it is done. An address in numbers is known at once.

use std::io;
use std::net::SocketAddr;
use std::sync::mpsc::{sync_channel, Receiver, TryRecvError};
use std::sync::Mutex;

use lockstep::UdpLink;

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
pub(crate) struct LookUp(Mutex<Receiver<io::Result<Vec<SocketAddr>>>>);

impl LookUp {
    /// Begins to look up `host` at `port`. `is_name` says whether it is a name and no address in
    /// numbers.
    pub(crate) fn new(host: &str, port: u16, is_name: bool) -> Self {
        let (sender, receiver) = sync_channel(1);
        let host = host.to_owned();
        let look = move || {
            // Nobody listens when the answer is not wanted any more.
            let _ = sender.send(UdpLink::look_up((host.as_str(), port)));
        };
        if is_name {
            std::thread::spawn(look);
        } else {
            look();
        }
        Self(Mutex::new(receiver))
    }

    /// What is known by now. The answer is given once.
    pub(crate) fn found(&mut self) -> Found {
        let receiver = self.0.get_mut();
        match receiver.map_or(Err(TryRecvError::Disconnected), |it| it.try_recv()) {
            Err(TryRecvError::Empty) => Found::Pending,
            Ok(Ok(places)) => Found::At(places),
            Ok(Err(_)) | Err(TryRecvError::Disconnected) => Found::Nowhere,
        }
    }
}
