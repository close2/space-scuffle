//! The audio device: opened, watched and given up on a thread of its own.
//!
//! # Responsibility
//! [`play`] starts that thread, which owns the output stream. The game sends its commands and never
//! waits: opening a device can take seconds, and one that has gone away reports so thousands of times
//! (2.5 GB of messages in one capture, plan 42).
//!
//! # Without a device
//! The first error of a stream ends it. When there never was a device the game stays silent; when
//! one went away, as headphones do, the default device is tried again a few times. The log says so
//! once in a run of the game, whatever happens after.

use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use bevy::log::{debug, warn};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample};

use super::mixer::Mixer;

/// Waits before the attempts to open a device again after one went away.
const AGAIN_AFTER: [Duration; 5] = [
    Duration::from_millis(200),
    Duration::from_secs(1),
    Duration::from_secs(3),
    Duration::from_secs(10),
    Duration::from_secs(30),
];

/// How long a stream must have played for its end to count as a new misfortune.
const SETTLED: Duration = Duration::from_secs(60);

/// How often the commands that come in without a device are cleared away.
const CLEARING: Duration = Duration::from_millis(50);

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
        .spawn(move || watch(&Arc::new(Mutex::new(mixer)), &AGAIN_AFTER, open))?;
    Ok(())
}

/// Keeps a stream that `open` gives playing, and tries again after each of `waits` when one that
/// played has ended. Returns when there is no device to be had, which
/// drops the mixer, so that the game finds nobody to send commands to.
fn watch<S>(
    mixer: &Arc<Mutex<Mixer>>,
    waits: &[Duration],
    open: impl Fn(&Arc<Mutex<Mixer>>, Sender<cpal::StreamError>) -> Result<S, DeviceError>,
) {
    let mut said = false;
    let mut had_one = false;
    let mut attempts = waits.iter();
    loop {
        let opened = Instant::now();
        let (report, lost) = channel();
        let error = match open(mixer, report) {
            Ok(stream) => {
                had_one = true;
                debug!("Sound is played on the default audio output");
                let error = wait_for_loss(&lost);
                drop(stream);
                error
            }
            Err(error) => error,
        };
        if said {
            debug!("Still no sound: {error}");
        } else {
            warn!("The game is silent: {error}");
            said = true;
        }
        if opened.elapsed() > SETTLED {
            attempts = waits.iter();
        }
        let Some(wait) = attempts.next().filter(|_| had_one) else {
            return;
        };
        let until = Instant::now() + *wait;
        while Instant::now() < until {
            mixer.lock().unwrap_or_else(PoisonError::into_inner).skip();
            std::thread::sleep(CLEARING);
        }
    }
}

/// Waits for the first error a stream reports.
fn wait_for_loss(lost: &Receiver<cpal::StreamError>) -> DeviceError {
    // A stream that dropped its end of the channel without a word is gone as well.
    DeviceError::Lost(lost.recv().unwrap_or(cpal::StreamError::DeviceNotAvailable))
}

/// Opens the default device and starts it on `mixer`; its errors go to `report`.
fn open(
    mixer: &Arc<Mutex<Mixer>>,
    report: Sender<cpal::StreamError>,
) -> Result<cpal::Stream, DeviceError> {
    let device = cpal::default_host()
        .default_output_device()
        .ok_or(DeviceError::None)?;
    let config = device.default_output_config()?;
    let format = config.sample_format();
    let config = config.config();
    let mixer = Arc::clone(mixer);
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
    Ok(stream)
}

fn stream<T: SizedSample + FromSample<f32>>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    mixer: Arc<Mutex<Mixer>>,
    report: Sender<cpal::StreamError>,
) -> Result<cpal::Stream, cpal::BuildStreamError> {
    let (channels, rate) = (usize::from(config.channels).max(1), config.sample_rate.0);
    let mut report = Some(report);
    device.build_output_stream(
        config,
        move |data: &mut [T], _: &cpal::OutputCallbackInfo| {
            fill(
                data,
                channels,
                rate,
                &mut mixer.lock().unwrap_or_else(PoisonError::into_inner),
            );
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
#[allow(clippy::unwrap_used)]
mod tests {
    use std::cell::Cell;
    use std::sync::mpsc::{sync_channel, TrySendError};

    use super::super::clip::Clip;
    use super::super::mixer::Command;
    use super::*;

    #[test]
    fn without_a_device_the_thread_ends_at_once_and_sending_never_waits() {
        let (send, receive) = sync_channel(1);
        let mixer = Arc::new(Mutex::new(Mixer::new(receive, 2)));
        let tries = Cell::new(0);
        watch::<()>(&mixer, &AGAIN_AFTER, |_, _| {
            tries.set(tries.get() + 1);
            Err(DeviceError::None)
        });
        assert_eq!(tries.get(), 1);
        drop(mixer);
        let sent = send.try_send(Command::Volume(1.0));
        assert!(matches!(sent, Err(TrySendError::Disconnected(_))));
    }

    #[test]
    fn a_device_that_goes_away_is_opened_again() {
        let (_send, receive) = sync_channel(1);
        let mixer = Arc::new(Mutex::new(Mixer::new(receive, 2)));
        let tries = Cell::new(0);
        watch(&mixer, &[Duration::from_millis(1); 3], |_, report| {
            tries.set(tries.get() + 1);
            if tries.get() == 1 {
                // A device that is gone says so again and again.
                for _ in 0..1_000 {
                    report.send(cpal::StreamError::DeviceNotAvailable).unwrap();
                }
                return Ok(());
            }
            Err(DeviceError::None)
        });
        assert_eq!(tries.get(), 4);
    }

    #[test]
    fn every_layout_of_loudspeakers_gets_its_frames() {
        let filled = |channels: usize| {
            let (send, receive) = sync_channel(1);
            let mut mixer = Mixer::new(receive, 2);
            send.send(Command::Start {
                voice: 1,
                clip: Arc::new(Clip::new(vec![16_384; 2], 1, 1_000).unwrap()),
                ears: [1.0, 0.0],
                pitch: 1.0,
                looped: false,
            })
            .unwrap();
            let mut data = vec![7_i16; channels * 2];
            fill(&mut data, channels, 1_000, &mut mixer);
            data
        };
        assert_eq!(filled(1), [8_192, 8_192]);
        assert_eq!(filled(2), [16_384, 0, 16_384, 0]);
        assert_eq!(filled(4), [16_384, 0, 0, 0, 16_384, 0, 0, 0]);
    }
}
