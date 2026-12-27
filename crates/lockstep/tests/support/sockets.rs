//! Frames over real sockets, where the time of the session is the test's and delivery is not.
//!
//! # Responsibility
//! A frame of simulated time takes microseconds, so hundreds of them are over before a busy or a
//! slow system has delivered one datagram. [`run_until`] gives the datagrams real time, and waits
//! for what only the other side can bring about.
//!
//! # How it fits
//! Shared by the tests over real sockets through `#[path]`, beside `network.rs`, which it needs.

use crate::network::{AnyError, TestResult};
use std::thread::sleep;
use std::time::Duration;

/// Pause after each frame that only lets session time pass.
const PAUSE: Duration = Duration::from_millis(2);

/// Most frames of real length in which something that must arrive is waited for: 30 s at the
/// shortest frame of these tests. Only a datagram that never comes takes so long.
const MEETING_FRAMES: usize = 1_500;

/// Runs `frames` frames with a short pause after each, then frames of `length` in real time until
/// one says that it is there. `frame` runs one and says so.
///
/// Gives up without an error after [`MEETING_FRAMES`]: the caller's assertions, which follow, say
/// what is still missing.
pub fn run_until(
    frames: usize,
    length: Duration,
    mut frame: impl FnMut() -> Result<bool, AnyError>,
) -> TestResult {
    let mut is_there = false;
    for _ in 0..frames {
        is_there = frame()?;
        sleep(PAUSE);
    }
    for _ in 0..MEETING_FRAMES {
        if is_there {
            break;
        }
        sleep(length);
        is_there = frame()?;
    }
    Ok(())
}
