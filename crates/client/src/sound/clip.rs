//! One recorded clip in memory, and the readers of the two kinds of file it can come from.
//!
//! # Responsibility
//! [`Clip::read`] decodes an Ogg Vorbis file, which the game ships, or a WAV file of 16 or 24 bits,
//! as the media repository keeps them and tests write them, into 16-bit samples.
//!
//! # Why both
//! Ogg Vorbis takes about a tenth of the space, and its decoder is locked through Bevy's audio
//! crate already. That crate's WAV reader is not, and the few lines here read all this game needs.

use std::io::Cursor;
use std::path::Path;

/// Why a file is no clip.
#[derive(Debug, thiserror::Error)]
pub enum ClipError {
    /// The file cannot be read.
    #[error("cannot be read: {0}")]
    Read(#[from] std::io::Error),
    /// The file name ends in neither `.ogg` nor `.wav`.
    #[error("is neither an .ogg nor a .wav file")]
    Kind,
    /// The Ogg Vorbis stream is damaged.
    #[error("is no Ogg Vorbis file: {0}")]
    Vorbis(#[from] lewton::VorbisError),
    /// The WAV file is damaged, or its samples are of a kind the game does not read.
    #[error("is no WAV file the game reads: {0}")]
    Wav(&'static str),
    /// Neither mono nor stereo.
    #[error("has {0} channels; a clip has one or two")]
    Channels(u16),
    /// There is nothing to hear in it.
    #[error("holds no sound")]
    Empty,
}

/// A decoded clip.
#[derive(Debug, PartialEq, Eq)]
pub struct Clip {
    /// The samples, those of the channels in turn.
    samples: Box<[i16]>,
    /// 1 or 2.
    channels: u16,
    /// Frames (one sample of every channel) a second.
    rate: u32,
}

impl Clip {
    /// A clip of `samples`, those of the `channels` in turn, `rate` frames a second.
    ///
    /// # Errors
    /// [`ClipError::Channels`] or [`ClipError::Empty`].
    pub fn new(mut samples: Vec<i16>, channels: u16, rate: u32) -> Result<Self, ClipError> {
        if !matches!(channels, 1 | 2) {
            return Err(ClipError::Channels(channels));
        }
        samples.truncate(samples.len() - samples.len() % usize::from(channels));
        if samples.is_empty() || rate == 0 {
            return Err(ClipError::Empty);
        }
        Ok(Self {
            samples: samples.into(),
            channels,
            rate,
        })
    }

    /// Decodes the file at `path`.
    ///
    /// # Errors
    /// [`ClipError`] when it cannot be read or is no clip.
    pub fn read(path: &Path) -> Result<Self, ClipError> {
        let ending = path.extension().and_then(|ending| ending.to_str());
        match ending {
            Some("ogg") => Self::from_ogg(std::fs::read(path)?),
            Some("wav") => Self::from_wav(&std::fs::read(path)?),
            _ => Err(ClipError::Kind),
        }
    }

    fn from_ogg(bytes: Vec<u8>) -> Result<Self, ClipError> {
        let length = ogg_length(&bytes);
        let mut stream = lewton::inside_ogg::OggStreamReader::new(Cursor::new(bytes))?;
        let mut samples = Vec::new();
        while let Some(packet) = stream.read_dec_packet_itl()? {
            samples.extend(packet);
        }
        let header = &stream.ident_hdr;
        if let Some(length) = length {
            samples.truncate(length.saturating_mul(header.audio_channels.into()));
        }
        Self::new(
            samples,
            header.audio_channels.into(),
            header.audio_sample_rate,
        )
    }

    fn from_wav(bytes: &[u8]) -> Result<Self, ClipError> {
        const CUT: ClipError = ClipError::Wav("it is cut off");
        if bytes.get(..4) != Some(b"RIFF") || bytes.get(8..12) != Some(b"WAVE") {
            return Err(ClipError::Wav("it does not begin as one"));
        }
        let short = |chunk: &[u8], at: usize| {
            let bytes = chunk.get(at..at + 2).and_then(|two| two.try_into().ok());
            bytes.map(u16::from_le_bytes).ok_or(CUT)
        };
        let long = |chunk: &[u8], at: usize| {
            let bytes = chunk.get(at..at + 4).and_then(|four| four.try_into().ok());
            bytes.map(u32::from_le_bytes).ok_or(CUT)
        };
        let mut format = None;
        let mut at = 12;
        while at + 8 <= bytes.len() {
            let length = usize::try_from(long(bytes, at + 4)?).map_err(|_| CUT)?;
            let end = (at + 8).checked_add(length).ok_or(CUT)?;
            let chunk = bytes.get(at + 8..end).ok_or(CUT)?;
            match &bytes[at..at + 4] {
                b"fmt " => {
                    // An extensible header names the kind of its samples at byte 24.
                    let kind = match short(chunk, 0)? {
                        0xFFFE => short(chunk, 24)?,
                        kind => kind,
                    };
                    if kind != 1 {
                        return Err(ClipError::Wav("its samples are not plain integers"));
                    }
                    format = Some((short(chunk, 2)?, long(chunk, 4)?, short(chunk, 14)?));
                }
                b"data" => {
                    let (channels, rate, bits) =
                        format.ok_or(ClipError::Wav("its samples come before their format"))?;
                    let width = match bits {
                        16 => 2,
                        24 => 3,
                        _ => return Err(ClipError::Wav("its samples have neither 16 nor 24 bits")),
                    };
                    // The two highest bytes of a sample are its last ones.
                    let samples = chunk
                        .chunks_exact(width)
                        .map(|sample| i16::from_le_bytes([sample[width - 2], sample[width - 1]]))
                        .collect();
                    return Self::new(samples, channels, rate);
                }
                _ => {}
            }
            // Chunks begin at even places.
            at = end + length % 2;
        }
        Err(ClipError::Wav("it holds no samples"))
    }

    /// Frames in the clip, at least one.
    #[must_use]
    pub fn frames(&self) -> usize {
        self.samples.len() / usize::from(self.channels)
    }

    /// Frames a second.
    #[must_use]
    pub const fn rate(&self) -> u32 {
        self.rate
    }

    /// How long it lasts at its own pitch, in seconds.
    #[must_use]
    #[expect(clippy::cast_precision_loss, reason = "clips last seconds")]
    pub fn seconds(&self) -> f64 {
        self.frames() as f64 / f64::from(self.rate)
    }

    /// Left and right of frame `index`, each -1 to 1; a mono clip has both alike. `None` past the end.
    #[must_use]
    pub fn frame(&self, index: usize) -> Option<[f32; 2]> {
        let channels = usize::from(self.channels);
        let at = index.checked_mul(channels)?;
        let left = *self.samples.get(at)?;
        let right = *self.samples.get(at + channels - 1)?;
        Some([left, right].map(|sample| f32::from(sample) / 32768.0))
    }
}

/// How many frames the Ogg Vorbis file `bytes` says it holds: its last page ends with their number.
/// The decoder gives more, as it always fills its last block, and in a clip of one page does not cut
/// that; a loop would then pause at every turn.
fn ogg_length(bytes: &[u8]) -> Option<usize> {
    let last = bytes.windows(4).rposition(|four| four == b"OggS")?;
    let position = bytes.get(last + 6..last + 14)?.try_into().ok()?;
    usize::try_from(i64::from_le_bytes(position)).ok()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
pub(super) mod tests {
    use super::*;

    /// A mono WAV file of `frames` samples of `bits` bits, all at half the full level.
    pub fn wav(frames: u32, rate: u32, bits: u16) -> Vec<u8> {
        let width = bits / 8;
        let data = frames * u32::from(width);
        let mut bytes = Vec::new();
        bytes.extend(b"RIFF");
        bytes.extend((36 + data).to_le_bytes());
        bytes.extend(b"WAVEfmt ");
        bytes.extend(16_u32.to_le_bytes());
        bytes.extend(1_u16.to_le_bytes());
        bytes.extend(1_u16.to_le_bytes());
        bytes.extend(rate.to_le_bytes());
        bytes.extend((rate * u32::from(width)).to_le_bytes());
        bytes.extend(width.to_le_bytes());
        bytes.extend(bits.to_le_bytes());
        bytes.extend(b"data");
        bytes.extend(data.to_le_bytes());
        for _ in 0..frames {
            bytes.extend(std::iter::repeat_n(0, usize::from(width) - 1));
            bytes.push(0x40);
        }
        bytes
    }

    #[test]
    fn both_widths_of_a_wav_file_give_the_same_clip() {
        for bits in [16, 24] {
            let clip = Clip::from_wav(&wav(480, 48_000, bits)).unwrap();
            assert_eq!((clip.frames(), clip.rate()), (480, 48_000));
            assert!((clip.seconds() - 0.01).abs() < 1e-9);
            assert_eq!(clip.frame(479), Some([0.5, 0.5]));
            assert_eq!(clip.frame(480), None);
        }
    }

    #[test]
    fn a_damaged_or_foreign_file_is_an_error() {
        let whole = wav(480, 48_000, 16);
        for length in 0..whole.len() {
            assert!(Clip::from_wav(&whole[..length]).is_err(), "{length} bytes");
        }
        assert!(matches!(
            Clip::from_wav(&wav(480, 48_000, 8)),
            Err(ClipError::Wav(_))
        ));
        assert!(matches!(
            Clip::from_wav(&wav(0, 48_000, 16)),
            Err(ClipError::Empty)
        ));
        assert!(matches!(Clip::from_ogg(whole), Err(ClipError::Vorbis(_))));
        assert!(matches!(
            Clip::new(vec![0; 12], 6, 48_000),
            Err(ClipError::Channels(6))
        ));
    }

    #[test]
    fn an_ogg_file_ends_where_its_last_page_says() {
        let page = |frames: i64| {
            let position = frames.to_le_bytes();
            [b"OggS\0\x04".as_slice(), &position, &[0; 13]].concat()
        };
        let file = [page(0), page(14_400)].concat();
        assert_eq!(ogg_length(&file), Some(14_400));
        assert_eq!(ogg_length(&page(-1)), None, "a page on which nothing ends");
        assert_eq!(ogg_length(&file[..file.len() - 20]), None);
        assert_eq!(ogg_length(b"RIFF"), None);
    }

    #[test]
    fn a_stereo_clip_keeps_its_sides() {
        let clip = Clip::new(vec![16_384, -16_384, 0], 2, 48_000).unwrap();
        assert_eq!(clip.frames(), 1, "half a frame is none");
        assert_eq!(clip.frame(0), Some([0.5, -0.5]));
    }
}
