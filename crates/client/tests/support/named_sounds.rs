//! Sounds that can be told apart by what the mixer is told: every name has a clip of its own length.

use std::fmt::Write as _;
use std::sync::mpsc::Receiver;

use client::sound::catalog::Sounds;
use client::sound::mixer::Command;

/// Frames of the first name's clip, three tenths of a second; each further name has one more.
const SHORTEST: usize = 14_400;

/// A steady level of `frames` frames as a mono WAV file of 16 bits.
fn clip(frames: usize) -> Vec<u8> {
    let (rate, data) = (48_000_u32, 2 * u32::try_from(frames).expect("a short clip"));
    let mut bytes = b"RIFF".to_vec();
    bytes.extend((36 + data).to_le_bytes());
    bytes.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    bytes.extend(rate.to_le_bytes());
    bytes.extend((2 * rate).to_le_bytes());
    bytes.extend(b"\x02\0\x10\0data");
    bytes.extend(data.to_le_bytes());
    bytes.extend([0, 0x20].repeat(frames));
    bytes
}

/// A sound for each of `names`.
pub fn sounds(names: &[&str]) -> Sounds {
    sounds_and_shots(names, "")
}

/// A sound for each of `names`, and the entries `shots` of the catalog's list of that name.
pub fn sounds_and_shots(names: &[&str], shots: &str) -> Sounds {
    sounds_and_own(names, &[], &format!("shots: [{shots}]"))
}

/// A sound for each of `names`, of which `loops` are loops, and the lists `own` of the catalog that give
/// single units their sounds.
pub fn sounds_and_own(names: &[&str], loops: &[&str], own: &str) -> Sounds {
    let root = tempfile::tempdir().expect("a directory");
    let path = |part: &str| root.path().join(part);
    std::fs::create_dir(path("catalog")).expect("a directory");
    std::fs::create_dir(path("audio")).expect("a directory");
    let mut entries = String::new();
    for (index, name) in names.iter().enumerate() {
        std::fs::write(path(&format!("audio/{index}.wav")), clip(SHORTEST + index))
            .expect("a clip");
        let looped = loops.contains(name);
        let numbers = format!("gain: 1.0, repeat: 0.0, at_once: 4, loop: {looped}");
        writeln!(
            entries,
            r#"(name: "{name}", files: ["{index}.wav"], {numbers}),"#
        )
        .expect("a string takes everything");
    }
    let catalog = format!("(format_version: 1, voices: 32, {own}, sounds: [{entries}])");
    std::fs::write(path("catalog/sounds.ron"), catalog).expect("a catalog");
    Sounds::load(root.path()).expect("the catalog is valid")
}

/// Which of `names` have started since this was last asked, in order.
pub fn started<'a>(commands: &Receiver<Command>, names: &[&'a str]) -> Vec<&'a str> {
    let name = |command| match command {
        Command::Start { clip, .. } => Some(names[clip.frames() - SHORTEST]),
        _ => None,
    };
    commands.try_iter().filter_map(name).collect()
}

/// Which of `names` start and end, by the commands for the mixer.
#[derive(Debug, Default)]
pub struct Playing<'a> {
    /// Every sound that started, in order.
    pub started: Vec<&'a str>,
    /// The loops that sound now, by voice.
    pub loops: Vec<(u32, &'a str)>,
}

impl<'a> Playing<'a> {
    /// Takes in what the mixer was told since this was last asked.
    pub fn listen(&mut self, commands: &Receiver<Command>, names: &[&'a str]) {
        for command in commands.try_iter() {
            match command {
                Command::Start {
                    voice,
                    clip,
                    looped,
                    ..
                } => {
                    let name = names[clip.frames() - SHORTEST];
                    self.started.push(name);
                    if looped {
                        self.loops.push((voice, name));
                    }
                }
                Command::Stop { voice } => self.loops.retain(|(loop_, _)| *loop_ != voice),
                _ => {}
            }
        }
    }
}
