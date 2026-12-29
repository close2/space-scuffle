//! Chooses what is heard of all that asks to be.
//!
//! # Responsibility
//! [`GameSounds`] is asked for sounds by name ([`GameSounds::ask`]) or told of effects that sound as
//! long as they live ([`GameSounds::follow`]). Once a frame [`GameSounds::direct`] picks what is
//! heard and tells the [`super::mixer`].
//!
//! # The choice
//! A fight asks for far more than an ear can take. What counts is how loud a sound would arrive
//! (its own gain, and how near the middle of the view it is) divided by how many of the same kind sound
//! already, so that one explosion is heard among thirty rifles. The best are taken first. A sound waits out
//! its `repeat`, and where its `at_once` or the voices are used up, it replaces the weakest there, if it is
//! clearly stronger ([`TAKES_OVER`]).
//!
//! What is not of the battle is told apart: it is always heard whole, it takes the place of the weakest
//! sound of the battle when the voices are used up, and no sound of the battle takes its place. The units'
//! own answers ([`Place::Unit`]) come one at a time: while one sounds, the next is dropped.
//!
//! # Invariants
//! - Nothing here reaches the simulation, and the random choices come from a source of its own.
//! - No sound is asked for twice by one event, and what could not be heard at its moment is not
//!   made up for, except loops, which are heard as soon as there is room for them.
//! - A steady frame allocates nothing: every list has its room from the start.

use std::hash::{BuildHasher, Hasher};
use std::sync::mpsc::{SyncSender, TrySendError};
use std::sync::Arc;

use bevy::math::Vec3;
use bevy::prelude::Resource;

use super::catalog::{Sound, SoundId, Sounds, MOST_VOICES};
use super::hearing::Hearing;
use super::mixer::Command;
use crate::effects::pool::EffectHandle;

/// The most asked sounds that wait for their moment, and the most effects followed.
const MOST_WAITING: usize = 512;

/// The most asked sounds beside those of the battle, which have their room even when a battle asks for
/// more than [`MOST_WAITING`].
const MOST_BESIDE: usize = 32;

/// How much stronger than the weakest voice a sound must be to take its place.
const TAKES_OVER: f32 = 1.25;

/// How far the pitch of a sound that plays once is moved up or down at random, as a part of it.
const PITCH_SPREAD: f64 = 0.04;

/// The smallest change of a loop's loudness in an ear that is worth a message.
const AUDIBLE_CHANGE: f32 = 0.01;

/// Where a sound comes from.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Place {
    /// The interface: heard whole, wherever the camera is.
    Interface,
    /// The answer of a unit the player selects or commands: heard as the interface is, but only one
    /// at a time.
    Unit,
    /// A point of the battle, in world space.
    At(Vec3),
}

impl Place {
    const fn role(self) -> Role {
        match self {
            Self::Interface => Role::Interface,
            Self::Unit => Role::Unit,
            Self::At(_) => Role::Battle,
        }
    }
}

/// Which sounds a voice competes with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Role {
    Battle,
    Interface,
    Unit,
}

/// A sound asked for whose moment has not come.
#[derive(Debug, Clone, Copy)]
struct Waiting {
    sound: SoundId,
    place: Place,
    /// Its moment, seconds of the clock [`GameSounds::direct`] is given.
    due: f64,
}

/// An effect that sounds as long as it lives.
#[derive(Debug, Clone, Copy)]
struct Followed {
    sound: SoundId,
    effect: EffectHandle,
    voice: Option<u32>,
}

/// What the mixer is playing, as far as the game knows.
#[derive(Debug, Clone, Copy)]
struct Voice {
    number: u32,
    sound: SoundId,
    role: Role,
    /// How loud it arrives.
    loudness: f32,
    /// How strongly it was chosen.
    strength: f32,
    /// When it is over, seconds; infinite for a loop.
    ends: f64,
    ears: [f32; 2],
}

/// What a sound did last.
#[derive(Debug, Clone, Copy)]
struct Last {
    started: f64,
    clip: usize,
}

/// A sound that could start in this frame.
#[derive(Debug, Clone, Copy)]
struct Candidate {
    sound: SoundId,
    role: Role,
    hearing: Hearing,
    /// How loud it would arrive.
    loudness: f32,
    /// The same, less the more of its kind sound already.
    strength: f32,
    /// Its place among the followed effects, for a loop.
    followed: Option<usize>,
}

/// How an effect that is followed is heard now.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Presence {
    /// It is over.
    Gone,
    /// It lives, but not where the player hears it.
    Unheard,
    /// It is heard so.
    Heard(Hearing),
}

/// The sounds of the running game. A client without sound has no such resource.
#[derive(Resource, Debug)]
pub struct GameSounds {
    sounds: Sounds,
    commands: SyncSender<Command>,
    waiting: Vec<Waiting>,
    followed: Vec<Followed>,
    voices: Vec<Voice>,
    candidates: Vec<Candidate>,
    /// By [`SoundId`]; `None` for one not heard yet.
    last: Vec<Option<Last>>,
    next_voice: u32,
    /// A factor on everything that the mixer has not been told yet.
    new_volume: Option<f32>,
    random: Random,
}

impl GameSounds {
    /// The sounds of `sounds`, played by whoever receives `commands`.
    #[must_use]
    pub fn new(sounds: Sounds, commands: SyncSender<Command>) -> Self {
        Self {
            waiting: Vec::with_capacity(MOST_WAITING + MOST_BESIDE),
            followed: Vec::with_capacity(MOST_WAITING),
            voices: Vec::with_capacity(MOST_VOICES),
            candidates: Vec::with_capacity(2 * MOST_WAITING + MOST_BESIDE),
            last: vec![None; sounds.len()],
            next_voice: 0,
            new_volume: None,
            random: Random::from_system(),
            sounds,
            commands,
        }
    }

    /// Sets the factor on everything.
    pub fn set_volume(&mut self, factor: f32) {
        self.new_volume = Some(factor);
    }

    /// Asks for the sound called `name` at `place` at the moment `due` (seconds of the clock
    /// [`Self::direct`] is given; one that has passed is now). A name nobody made a sound for yet is
    /// silent, and so is a loop: that needs something to belong to ([`Self::follow`]).
    pub fn ask(&mut self, name: &str, place: Place, due: f64) {
        let sound = self.sounds.id(name);
        let once = sound.filter(|&id| !self.sounds.sound(id).looped);
        let room = match place.role() {
            Role::Battle => MOST_WAITING,
            Role::Interface | Role::Unit => MOST_WAITING + MOST_BESIDE,
        };
        if let Some(sound) = once.filter(|_| self.waiting.len() < room) {
            self.waiting.push(Waiting { sound, place, due });
        }
    }

    /// Whether the sound called `name` goes on for as long as what it belongs to; `None` when
    /// nobody made it yet.
    #[must_use]
    pub fn is_loop(&self, name: &str) -> Option<bool> {
        let id = self.sounds.id(name)?;
        Some(self.sounds.sound(id).looped)
    }

    /// Lets the loop called `name` sound for as long as `effect` lives.
    pub fn follow(&mut self, name: &str, effect: EffectHandle) {
        let sound = self.sounds.id(name);
        let looped = sound.filter(|&id| self.sounds.sound(id).looped);
        if let Some(sound) = looped.filter(|_| self.followed.len() < MOST_WAITING) {
            self.followed.push(Followed {
                sound,
                effect,
                voice: None,
            });
        }
    }

    /// Drops what the battle asked for and nobody heard yet: its moment lies in a past that was
    /// skipped, or in a battle that is over.
    pub fn forget_battle(&mut self) {
        self.waiting
            .retain(|waiting| waiting.place.role() != Role::Battle);
    }

    /// Picks what is heard from `now` on, in seconds of a clock that runs with real time.
    /// `hear` says how a place is heard and `presence` how a followed effect is.
    pub fn direct(
        &mut self,
        now: f64,
        hear: impl Fn(Vec3) -> Option<Hearing>,
        presence: impl Fn(EffectHandle) -> Presence,
    ) {
        if let Some(factor) = self.new_volume {
            // Told again in the next frame if the mixer has no room for it now.
            if self.commands.try_send(Command::Volume(factor)).is_ok() {
                self.new_volume = None;
            }
        }
        self.voices.retain(|voice| voice.ends > now);
        self.candidates.clear();
        self.tend_loops(presence);
        self.collect_due(now, hear);
        let mut candidates = std::mem::take(&mut self.candidates);
        candidates.sort_unstable_by(|a, b| b.strength.total_cmp(&a.strength));
        for candidate in &candidates {
            self.consider(candidate, now);
        }
        self.candidates = candidates;
    }

    /// Ends the loops whose effect is over or out of hearing, moves the others, and makes
    /// candidates of those that could be heard and are not.
    fn tend_loops(&mut self, presence: impl Fn(EffectHandle) -> Presence) {
        let mut index = 0;
        while index < self.followed.len() {
            let Followed {
                sound,
                effect,
                voice,
            } = self.followed[index];
            let at = voice.and_then(|number| self.voices.iter().position(|v| v.number == number));
            let presence = presence(effect);
            let Presence::Heard(hearing) = presence else {
                // A loop nobody could be told to end is tried again in the next frame.
                let ended = at.is_none_or(|at| self.stop(at));
                if ended {
                    self.followed[index].voice = None;
                }
                if ended && presence == Presence::Gone {
                    self.followed.swap_remove(index);
                } else {
                    index += 1;
                }
                continue;
            };
            let gain = self.sounds.sound(sound).gain;
            if let Some(at) = at {
                self.turn(at, hearing.ears(gain));
                let loudness = hearing.loudness * gain;
                self.voices[at].loudness = loudness;
                self.voices[at].strength = loudness;
            } else {
                self.followed[index].voice = None;
                self.add_candidate((sound, Role::Battle), hearing, Some(index));
            }
            index += 1;
        }
    }

    /// Makes candidates of the sounds whose moment has come and that can be heard.
    fn collect_due(&mut self, now: f64, hear: impl Fn(Vec3) -> Option<Hearing>) {
        let mut index = 0;
        while index < self.waiting.len() {
            let Waiting { sound, place, due } = self.waiting[index];
            if due > now {
                index += 1;
                continue;
            }
            self.waiting.swap_remove(index);
            let hearing = match place {
                Place::Interface | Place::Unit => Some(Hearing::INTERFACE),
                Place::At(point) => hear(point),
            };
            if let Some(hearing) = hearing {
                self.add_candidate((sound, place.role()), hearing, None);
            }
        }
    }

    fn add_candidate(
        &mut self,
        (sound, role): (SoundId, Role),
        hearing: Hearing,
        followed: Option<usize>,
    ) {
        #[expect(clippy::cast_precision_loss, reason = "a few dozen voices")]
        let alike = self.voices.iter().filter(|v| v.sound == sound).count() as f32;
        let loudness = hearing.loudness * self.sounds.sound(sound).gain;
        self.candidates.push(Candidate {
            sound,
            role,
            hearing,
            loudness,
            strength: loudness / (1.0 + alike),
            followed,
        });
    }

    /// Starts `candidate` if its turn has come and there is a voice for it.
    fn consider(&mut self, candidate: &Candidate, now: f64) {
        let &Candidate {
            sound: id,
            role,
            loudness,
            strength,
            followed,
            ..
        } = candidate;
        if role == Role::Unit && self.voices.iter().any(|voice| voice.role == Role::Unit) {
            return;
        }
        let sound = self.sounds.sound(id);
        let too_soon = |last: Last| now - last.started < sound.repeat;
        if followed.is_none() && self.last[id.0].is_some_and(too_soon) {
            return;
        }
        let alike = self.voices.iter().filter(|v| v.sound == id).count();
        // Among its own kind only loudness counts; among all, also how rare it is.
        let weakest = if alike >= sound.at_once {
            let kind = self.voices.iter().enumerate();
            let ranks = kind.filter(|(_, voice)| voice.sound == id);
            Some((loudness, lowest(ranks.map(|(at, v)| (at, v.loudness)))))
        } else if self.voices.len() >= self.sounds.voices() {
            let battle = self.voices.iter().enumerate();
            let ranks = battle.filter(|(_, voice)| voice.role == Role::Battle);
            let strength = match role {
                Role::Battle => strength,
                Role::Interface | Role::Unit => f32::INFINITY,
            };
            Some((strength, lowest(ranks.map(|(at, v)| (at, v.strength)))))
        } else {
            None
        };
        if let Some((own, weakest)) = weakest {
            let beaten = weakest.filter(|&(_, rank)| own > rank * TAKES_OVER);
            if !beaten.is_some_and(|(at, _)| self.stop(at)) {
                return;
            }
        }
        let started = self.start(candidate, now);
        if let (Some(index), Some(voice)) = (followed, started) {
            self.followed[index].voice = Some(voice);
        }
    }

    /// Starts a variant of `candidate`'s sound that is not the last one, and returns its voice.
    fn start(&mut self, candidate: &Candidate, now: f64) -> Option<u32> {
        let id = candidate.sound;
        let Sound {
            clips,
            gain,
            looped,
            ..
        } = self.sounds.sound(id);
        let index = self
            .random
            .variant(clips.len(), self.last[id.0].map(|last| last.clip));
        let pitch = if *looped {
            1.0
        } else {
            1.0 + PITCH_SPREAD * (2.0 * self.random.part() - 1.0)
        };
        let (number, clip) = (self.next_voice, &clips[index]);
        let ears = candidate.hearing.ears(*gain);
        let ends = if *looped {
            f64::INFINITY
        } else {
            now + clip.seconds() / pitch
        };
        let command = Command::Start {
            voice: number,
            clip: Arc::clone(clip),
            ears,
            pitch,
            looped: *looped,
        };
        // Nobody can play it now, and later it would be late.
        self.commands.try_send(command).ok()?;
        self.next_voice = number.wrapping_add(1);
        self.last[id.0] = Some(Last {
            started: now,
            clip: index,
        });
        self.voices.push(Voice {
            number,
            sound: id,
            role: candidate.role,
            loudness: candidate.loudness,
            strength: candidate.strength,
            ends,
            ears,
        });
        Some(number)
    }

    /// Ends the voice at `at` of the list; whether the mixer knows. When there is no mixer any
    /// more, nothing sounds and the voice is ended too.
    fn stop(&mut self, at: usize) -> bool {
        let voice = self.voices[at].number;
        let told = self.commands.try_send(Command::Stop { voice });
        let ended = !matches!(told, Err(TrySendError::Full(_)));
        if ended {
            self.voices.swap_remove(at);
        }
        ended
    }

    /// Changes the loudness of the voice at `at` of the list, if one could hear the difference.
    fn turn(&mut self, at: usize, ears: [f32; 2]) {
        let Voice {
            number: voice,
            ears: before,
            ..
        } = self.voices[at];
        let differs = |ear: usize| (ears[ear] - before[ear]).abs() > AUDIBLE_CHANGE;
        if (differs(0) || differs(1))
            && self
                .commands
                .try_send(Command::Turn { voice, ears })
                .is_ok()
        {
            self.voices[at].ears = ears;
        }
    }
}

/// The entry with the lowest rank.
fn lowest(ranks: impl Iterator<Item = (usize, f32)>) -> Option<(usize, f32)> {
    ranks.min_by(|(_, a), (_, b)| a.total_cmp(b))
}

/// A small random source for variants and pitches (splitmix64). It is seeded anew in every run and has
/// nothing to do with the simulation's.
#[derive(Debug)]
struct Random(u64);

impl Random {
    fn from_system() -> Self {
        Self(std::hash::RandomState::new().build_hasher().finish())
    }

    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut mixed = self.0;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        mixed ^ (mixed >> 31)
    }

    /// A number from 0 to below 1.
    fn part(&mut self) -> f64 {
        let high = (self.next() >> 32) as u32;
        f64::from(high) / 4_294_967_296.0
    }

    /// One of `count` variants, not `last` if there is another.
    fn variant(&mut self, count: usize, last: Option<usize>) -> usize {
        let Some(last) = last.filter(|_| count > 1) else {
            return self.below(count);
        };
        let other = self.below(count - 1);
        other + usize::from(other >= last)
    }

    /// A whole number from 0 to below `count`, which is at least 1.
    fn below(&mut self, count: usize) -> usize {
        #[expect(
            clippy::cast_precision_loss,
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a sound has a handful of variants"
        )]
        let index = (self.part() * count as f64) as usize;
        index
    }
}

#[cfg(test)]
mod tests;
