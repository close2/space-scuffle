//! Adds the sounding clips up to what the loudspeakers play.
//!
//! # Responsibility
//! [`Mixer`] carries out the [`Command`]s the game sends and gives one stereo frame after the other.
//! It runs on the thread of the audio device ([`super::device`]) and knows nothing of the battle.
//!
//! # Invariants
//! - It allocates and waits for nothing after [`Mixer::new`]: the device's thread must not be late.
//! - Its output stays within -1 to 1 however many sounds there are.
//! - A change of loudness while a clip sounds takes [`FADE`] seconds, so that it does not click.

use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::Arc;

use super::clip::Clip;

/// Seconds a sounding clip takes from silence to full loudness and back.
const FADE: f64 = 0.02;

/// The level above which the sum of all sounds is pressed together instead of cut off.
const KNEE: f32 = 0.8;

/// What the game tells the mixer. Voices are numbered by the game; no number is used twice.
#[derive(Debug, Clone)]
pub enum Command {
    /// Plays a clip.
    Start {
        /// The new voice.
        voice: u32,
        /// What it plays.
        clip: Arc<Clip>,
        /// Factors for the left and the right ear.
        ears: [f32; 2],
        /// Factor on its speed, and so on its pitch.
        pitch: f64,
        /// Whether it begins again at its end, until it is stopped.
        looped: bool,
    },
    /// Changes how loud a voice is in each ear.
    Turn {
        /// Which voice; one that has ended is no error.
        voice: u32,
        /// Factors for the left and the right ear.
        ears: [f32; 2],
    },
    /// Fades a voice out and ends it.
    Stop {
        /// Which voice; one that has ended is no error.
        voice: u32,
    },
    /// Sets the factor on everything.
    Volume(f32),
}

/// One sounding clip.
#[derive(Debug)]
struct Voice {
    number: u32,
    clip: Arc<Clip>,
    /// Frames of the clip already played.
    at: f64,
    /// Frames of the clip a second.
    speed: f64,
    /// Factors for the ears now, and those they are on the way to.
    ears: [f32; 2],
    wanted: [f32; 2],
    looped: bool,
    stopping: bool,
}

impl Voice {
    /// The clip between two of its frames, or `None` at its end.
    fn sample(&mut self) -> Option<[f32; 2]> {
        #[expect(clippy::cast_precision_loss, reason = "clips last seconds")]
        let length = self.clip.frames() as f64;
        if self.at >= length {
            if !self.looped {
                return None;
            }
            self.at %= length;
        }
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a place inside the clip"
        )]
        let (index, part) = (self.at as usize, self.at.fract() as f32);
        let here = self.clip.frame(index)?;
        let after = if self.looped { 0 } else { index };
        let next = self.clip.frame(index + 1).or(self.clip.frame(after))?;
        Some([0, 1].map(|ear| here[ear] + (next[ear] - here[ear]) * part))
    }

    /// The next frame at `rate` frames a second, or `None` when the voice has ended.
    fn next(&mut self, rate: f64) -> Option<[f32; 2]> {
        #[expect(clippy::cast_possible_truncation, reason = "a small factor")]
        let step = (1.0 / (FADE * rate)) as f32;
        for (now, wanted) in self.ears.iter_mut().zip(self.wanted) {
            *now += (wanted - *now).clamp(-step, step);
        }
        if self.stopping && self.ears[0].max(self.ears[1]) <= 0.0 {
            return None;
        }
        let sample = self.sample()?;
        self.at += self.speed / rate;
        Some([sample[0] * self.ears[0], sample[1] * self.ears[1]])
    }
}

/// The sounding clips and the way commands come in.
#[derive(Debug)]
pub struct Mixer {
    commands: Receiver<Command>,
    voices: Vec<Voice>,
    volume: f32,
    wanted_volume: f32,
}

impl Mixer {
    /// A silent mixer that takes `commands` and plays at most `most` clips at once. What is fading
    /// out counts too, so `most` should be twice what the game means to be heard.
    #[must_use]
    pub fn new(commands: Receiver<Command>, most: usize) -> Self {
        Self {
            commands,
            voices: Vec::with_capacity(most),
            volume: 1.0,
            wanted_volume: 1.0,
        }
    }

    /// Carries out every command that has come in. Call it before a run of [`Self::frame`]s.
    /// False when nobody can send any more: the game has gone.
    pub fn obey(&mut self) -> bool {
        loop {
            let command = match self.commands.try_recv() {
                Ok(command) => command,
                Err(error) => return error == TryRecvError::Empty,
            };
            match command {
                Command::Start {
                    voice,
                    clip,
                    ears,
                    pitch,
                    looped,
                } => {
                    if self.voices.len() == self.voices.capacity() {
                        continue;
                    }
                    self.voices.push(Voice {
                        number: voice,
                        at: 0.0,
                        speed: f64::from(clip.rate()) * pitch,
                        clip,
                        // A loop fades in; a shot must not lose its beginning.
                        ears: if looped { [0.0; 2] } else { ears },
                        wanted: ears,
                        looped,
                        stopping: false,
                    });
                }
                Command::Turn { voice, ears } => {
                    if let Some(voice) = self.voice(voice).filter(|voice| !voice.stopping) {
                        voice.wanted = ears;
                    }
                }
                Command::Stop { voice } => {
                    if let Some(voice) = self.voice(voice) {
                        voice.stopping = true;
                        voice.wanted = [0.0; 2];
                    }
                }
                Command::Volume(volume) => self.wanted_volume = volume,
            }
        }
    }

    fn voice(&mut self, number: u32) -> Option<&mut Voice> {
        self.voices.iter_mut().find(|voice| voice.number == number)
    }

    /// Carries out the commands without playing: what was to sound while there was no device is
    /// over when there is one again. Only loops, which still belong to something, stay. False when
    /// the game has gone, as [`Self::obey`].
    pub fn skip(&mut self) -> bool {
        let sent_to = self.obey();
        self.voices.retain(|voice| voice.looped && !voice.stopping);
        self.volume = self.wanted_volume;
        sent_to
    }

    /// The next frame, left and right, of a device that plays `rate` of them a second.
    pub fn frame(&mut self, rate: u32) -> [f32; 2] {
        let rate = f64::from(rate.max(1));
        let mut sum = [0.0; 2];
        self.voices.retain_mut(|voice| {
            let Some(frame) = voice.next(rate) else {
                return false;
            };
            sum[0] += frame[0];
            sum[1] += frame[1];
            true
        });
        #[expect(clippy::cast_possible_truncation, reason = "a small factor")]
        let step = (1.0 / (FADE * rate)) as f32;
        self.volume += (self.wanted_volume - self.volume).clamp(-step, step);
        sum.map(|side| pressed(side * self.volume))
    }

    /// Whether no clip sounds.
    #[must_use]
    pub fn is_silent(&self) -> bool {
        self.voices.is_empty()
    }
}

/// `level` unchanged up to [`KNEE`], and above it bent so that it never reaches 1.
fn pressed(level: f32) -> f32 {
    let over = level.abs() - KNEE;
    if over <= 0.0 {
        return level;
    }
    let room = 1.0 - KNEE;
    (KNEE + room * (over / room).tanh()).copysign(level)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::sync::mpsc::{sync_channel, SyncSender};

    use super::*;

    const RATE: u32 = 1_000;

    fn mixer() -> (SyncSender<Command>, Mixer) {
        let (send, receive) = sync_channel(64);
        (send, Mixer::new(receive, 4))
    }

    /// A clip of `frames` frames at half the full level.
    fn start(voice: u32, frames: usize, looped: bool) -> Command {
        Command::Start {
            voice,
            clip: Arc::new(Clip::new(vec![16_384; frames], 1, RATE).unwrap()),
            ears: [1.0, 0.5],
            pitch: 1.0,
            looped,
        }
    }

    #[test]
    fn a_clip_plays_once_in_both_ears_from_its_first_frame() {
        let (send, mut mixer) = mixer();
        send.send(start(1, 3, false)).unwrap();
        mixer.obey();
        for _ in 0..3 {
            assert_eq!(mixer.frame(RATE), [0.5, 0.25]);
        }
        assert_eq!(mixer.frame(RATE), [0.0, 0.0]);
        assert!(mixer.is_silent());
    }

    #[test]
    fn a_device_of_another_rate_and_another_pitch_change_the_length() {
        for (rate, pitch, frames) in [(RATE * 2, 1.0, 200), (RATE, 2.0, 50)] {
            let (send, mut mixer) = mixer();
            let Command::Start { clip, ears, .. } = start(1, 100, false) else {
                return;
            };
            send.send(Command::Start {
                voice: 1,
                clip,
                ears,
                pitch,
                looped: false,
            })
            .unwrap();
            mixer.obey();
            let heard = (0..400).take_while(|_| mixer.frame(rate)[0] > 0.0).count();
            assert_eq!(heard, frames);
        }
    }

    #[test]
    fn a_loop_goes_on_until_it_is_stopped_and_fades() {
        let (send, mut mixer) = mixer();
        send.send(start(1, 3, true)).unwrap();
        mixer.obey();
        let first = mixer.frame(RATE)[0];
        assert!(first > 0.0 && first < 0.1, "it fades in: {first}");
        for _ in 0..100 {
            mixer.frame(RATE);
        }
        assert_eq!(mixer.frame(RATE), [0.5, 0.25]);
        send.send(Command::Stop { voice: 1 }).unwrap();
        mixer.obey();
        let after = mixer.frame(RATE)[0];
        assert!(after < 0.5 && after > 0.4, "it fades out: {after}");
        for _ in 0..30 {
            mixer.frame(RATE);
        }
        assert!(mixer.is_silent());
    }

    #[test]
    fn many_loud_sounds_stay_within_the_range() {
        let (send, mut mixer) = mixer();
        for voice in 0..9 {
            send.send(start(voice, 9, false)).unwrap();
        }
        mixer.obey();
        assert_eq!(mixer.voices.len(), 4, "no more than there is room for");
        let [left, right] = mixer.frame(RATE);
        assert!(left > KNEE && left <= 1.0, "{left}");
        assert!(right > KNEE && right < left, "{right}");
    }

    #[test]
    fn what_was_missed_without_a_device_is_not_played_later() {
        let (send, mut mixer) = mixer();
        send.send(start(1, 100, false)).unwrap();
        send.send(start(2, 100, true)).unwrap();
        send.send(Command::Volume(0.0)).unwrap();
        mixer.skip();
        assert_eq!(mixer.voices.len(), 1, "the loop alone");
        assert_eq!(mixer.frame(RATE), [0.0, 0.0], "and the volume holds");
    }
}
