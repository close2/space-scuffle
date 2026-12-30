//! The audio device: opened, watched and given up on a thread of its own.
//!
//! # Responsibility
//! [`play`] starts that thread, which owns the output stream. The game sends its commands and never
//! waits: opening a device can take seconds, and one that has gone away reports so thousands of times
//! (2.5 GB of messages in one capture, plan 42).
//!
//! # Without a device
//! The first error of a stream ends it. Whether one went away, as headphones do, or there never was
//! one, the default device is tried again: a few times soon, then every [`STEADY`] for as long as the
//! game runs. The log says that the sound is lost and that it is back, and nothing of the tries
//! between. A device that does not hold for [`SETTLED`] is no news again.
//!
//! What the game asks to hear while there is no device is dropped, not played late.
//!
//! # Another default device
//! cpal does not tell when the system's default output changes while the old one goes on, as when
//! headphones are plugged in. So the thread asks every [`LOOK`] for the default device's name and
//! opens anew when it is another. On Linux the name is always `default`, and the sound server
//! follows by itself.
//!
//! # On Linux
//! ALSA writes some eight lines on stderr at every attempt that fails, and offers no safe way to stop
//! it. After the soon tries an attempt is therefore made only when the list of sound cards is another
//! than at the last one, and else every five minutes ([`SPARED`]).

use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use bevy::log::{info, warn};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample};

use super::mixer::Mixer;

/// Waits before the first attempts to open a device again.
const SOON: [Duration; 5] = [
    Duration::from_millis(200),
    Duration::from_secs(1),
    Duration::from_secs(3),
    Duration::from_secs(10),
    Duration::from_secs(30),
];

/// The wait between the attempts after those.
const STEADY: Duration = Duration::from_secs(30);

/// Attempts in a row that are left out while the list of sound cards stays as it was, where there is
/// such a list.
const SPARED: u32 = 9;

/// How long a stream must have played for its end to count as a new misfortune.
const SETTLED: Duration = Duration::from_secs(60);

/// How often the commands that come in without a device are cleared away.
const CLEARING: Duration = Duration::from_millis(50);

/// How often the system is asked for its default output while a stream plays.
const LOOK: Duration = Duration::from_secs(2);

/// Why nothing can be played.
#[derive(Debug, thiserror::Error)]
enum DeviceError {
    #[error("this computer has no audio output")]
    None,
    #[error("the audio output names no format: {0}")]
    Format(#[from] cpal::DefaultStreamConfigError),
    #[error("the audio output takes samples of the unknown kind {0}")]
    Samples(SampleFormat),
    #[error("the audio output cannot be opened: {0}")]
    Build(#[from] cpal::BuildStreamError),
    #[error("the audio output does not start: {0}")]
    Start(#[from] cpal::PlayStreamError),
    #[error("the audio output stopped: {0}")]
    Lost(cpal::StreamError),
}

/// Plays what `mixer` gives on the system's default device until the program ends.
///
/// # Errors
/// The operating system's, when it refuses the thread.
pub fn play(mixer: Mixer) -> std::io::Result<()> {
    std::thread::Builder::new()
        .name("sound".into())
        .spawn(move || watch(&Arc::new(Mutex::new(mixer)), &Computer))?;
    Ok(())
}

/// What the watching thread asks of the computer it runs on.
trait System {
    /// A stream that plays until it is dropped.
    type Stream;

    /// Opens the default device and starts it on `mixer`; its errors go to `report`. Gives the
    /// device's name too, where it tells one.
    fn open(
        &self,
        mixer: &Arc<Mutex<Mixer>>,
        report: Sender<cpal::StreamError>,
    ) -> Result<(Self::Stream, Option<String>), DeviceError>;

    /// The name of the device that is the default now, where it tells one.
    fn default_name(&self) -> Option<String>;

    /// The list of sound cards, where an attempt that fails is worth sparing while it stays.
    fn cards(&self) -> Option<String>;

    /// Waits at most `longest` for the first error a stream reports.
    fn listen(
        &self,
        lost: &Receiver<cpal::StreamError>,
        longest: Duration,
    ) -> Option<cpal::StreamError>;

    fn pause(&self, time: Duration);

    fn now(&self) -> Instant;

    /// Tells the log.
    fn tell(&self, news: News<'_>);
}

/// What the log hears of the sound.
enum News<'a> {
    /// The first device was opened.
    Playing,
    Lost(&'a DeviceError),
    Back,
}

/// What the log has been told, so that it hears of one loss once and of one return once.
#[derive(PartialEq)]
enum Told {
    Nothing,
    Lost,
    Back,
}

/// Keeps a stream on the default device playing, for as long as the game sends commands.
fn watch<S: System>(mixer: &Arc<Mutex<Mixer>>, system: &S) {
    let mut told = Told::Nothing;
    let mut is_first = true;
    let mut soon = SOON.iter();
    loop {
        let cards = system.cards();
        let opened = system.now();
        let (report, lost) = channel();
        let error = match system.open(mixer, report) {
            Ok((stream, name)) => {
                if told == Told::Lost {
                    system.tell(News::Back);
                    told = Told::Back;
                } else if is_first {
                    system.tell(News::Playing);
                }
                is_first = false;
                let error = wait_for_end(system, &lost, name.as_deref());
                drop(stream);
                if error.is_none() || system.now() - opened > SETTLED {
                    (told, soon) = (Told::Nothing, SOON.iter());
                }
                // Another device is the default: it is opened at once.
                let Some(error) = error else {
                    continue;
                };
                DeviceError::Lost(error)
            }
            Err(error) => error,
        };
        if told == Told::Nothing {
            system.tell(News::Lost(&error));
            told = Told::Lost;
        }
        if !wait_for_attempt(mixer, system, soon.next(), cards.as_deref()) {
            return;
        }
    }
}

/// Waits until the stream of the device called `name` reports an error, which is returned, or until
/// another device is the default.
fn wait_for_end<S: System>(
    system: &S,
    lost: &Receiver<cpal::StreamError>,
    name: Option<&str>,
) -> Option<cpal::StreamError> {
    loop {
        if let Some(error) = system.listen(lost, LOOK) {
            return Some(error);
        }
        let other = |now: String| name.is_some_and(|name| name != now);
        if system.default_name().is_some_and(other) {
            return None;
        }
    }
}

/// Waits until the next attempt is due: `soon`, or else after [`STEADY`], or longer while the sound
/// `cards` of the last attempt are all there are. False when the game has gone meanwhile.
fn wait_for_attempt<S: System>(
    mixer: &Arc<Mutex<Mixer>>,
    system: &S,
    soon: Option<&Duration>,
    cards: Option<&str>,
) -> bool {
    if let Some(&wait) = soon {
        return idle(mixer, system, wait);
    }
    for _ in 0..=SPARED {
        if !idle(mixer, system, STEADY) {
            return false;
        }
        if cards.is_none() || system.cards().as_deref() != cards {
            break;
        }
    }
    true
}

/// Lets `time` pass without a device, dropping what the game asks to hear. False when the game has
/// gone.
fn idle<S: System>(mixer: &Arc<Mutex<Mixer>>, system: &S, time: Duration) -> bool {
    let until = system.now() + time;
    while system.now() < until {
        if !mixer.lock().unwrap_or_else(PoisonError::into_inner).skip() {
            return false;
        }
        system.pause(CLEARING);
    }
    true
}

/// The computer the game runs on.
struct Computer;

impl System for Computer {
    type Stream = cpal::Stream;

    fn open(
        &self,
        mixer: &Arc<Mutex<Mixer>>,
        report: Sender<cpal::StreamError>,
    ) -> Result<(cpal::Stream, Option<String>), DeviceError> {
        open(mixer, report)
    }

    fn default_name(&self) -> Option<String> {
        cpal::default_host().default_output_device()?.name().ok()
    }

    fn cards(&self) -> Option<String> {
        cfg!(target_os = "linux")
            .then(|| std::fs::read_to_string("/proc/asound/cards").unwrap_or_default())
    }

    fn listen(
        &self,
        lost: &Receiver<cpal::StreamError>,
        longest: Duration,
    ) -> Option<cpal::StreamError> {
        match lost.recv_timeout(longest) {
            Ok(error) => Some(error),
            Err(RecvTimeoutError::Timeout) => None,
            // A stream that dropped its end of the channel without a word is gone as well.
            Err(RecvTimeoutError::Disconnected) => Some(cpal::StreamError::DeviceNotAvailable),
        }
    }

    fn pause(&self, time: Duration) {
        std::thread::sleep(time);
    }

    fn now(&self) -> Instant {
        Instant::now()
    }

    fn tell(&self, news: News<'_>) {
        match news {
            News::Playing => info!("Sound device: yes"),
            News::Lost(error) => warn!("The game is silent: {error}"),
            News::Back => info!("The sound is back"),
        }
    }
}

/// Opens the default device and starts it on `mixer`; its errors go to `report`.
fn open(
    mixer: &Arc<Mutex<Mixer>>,
    report: Sender<cpal::StreamError>,
) -> Result<(cpal::Stream, Option<String>), DeviceError> {
    let device = cpal::default_host()
        .default_output_device()
        .ok_or(DeviceError::None)?;
    let config = device.default_output_config()?;
    let format = config.sample_format();
    let config = config.config();
    let mixer = Arc::clone(mixer);
    let name = device.name().ok();
    let stream = match format {
        SampleFormat::I8 => stream::<i8>(&device, &config, mixer, report),
        SampleFormat::I16 => stream::<i16>(&device, &config, mixer, report),
        SampleFormat::I32 => stream::<i32>(&device, &config, mixer, report),
        SampleFormat::U8 => stream::<u8>(&device, &config, mixer, report),
        SampleFormat::U16 => stream::<u16>(&device, &config, mixer, report),
        SampleFormat::F32 => stream::<f32>(&device, &config, mixer, report),
        SampleFormat::F64 => stream::<f64>(&device, &config, mixer, report),
        other => return Err(DeviceError::Samples(other)),
    }?;
    stream.play()?;
    Ok((stream, name))
}

fn stream<T: SizedSample + FromSample<f32>>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    mixer: Arc<Mutex<Mixer>>,
    report: Sender<cpal::StreamError>,
) -> Result<cpal::Stream, cpal::BuildStreamError> {
    let (channels, rate) = (usize::from(config.channels).max(1), config.sample_rate.0);
    let mut report = Some(report);
    let mut begun = false;
    device.build_output_stream(
        config,
        move |data: &mut [T], _: &cpal::OutputCallbackInfo| {
            let mut mixer = mixer.lock().unwrap_or_else(PoisonError::into_inner);
            begin(&mut begun, &mut mixer);
            fill(data, channels, rate, &mut mixer);
        },
        move |error| {
            // The first error ends the stream, so the others are of no interest; and when nobody
            // listens any more, that has happened already.
            if let Some(report) = report.take() {
                report.send(error).ok();
            }
        },
        None,
    )
}

/// Before a stream's first frames, drops what was asked for while the device was being opened,
/// which can take seconds.
fn begin(begun: &mut bool, mixer: &mut Mixer) {
    if !std::mem::replace(begun, true) {
        mixer.skip();
    }
}

/// Fills `data`, frames of `channels` samples each, with the next frames of `mixer`.
fn fill<T: SizedSample + FromSample<f32>>(
    data: &mut [T],
    channels: usize,
    rate: u32,
    mixer: &mut Mixer,
) {
    mixer.obey();
    for frame in data.chunks_mut(channels) {
        let [left, right] = mixer.frame(rate);
        match frame {
            [only] => *only = T::from_sample(f32::midpoint(left, right)),
            [first, second, others @ ..] => {
                *first = T::from_sample(left);
                *second = T::from_sample(right);
                others.fill(T::EQUILIBRIUM);
            }
            [] => {}
        }
    }
}

#[cfg(test)]
#[path = "device_tests.rs"]
mod tests;
