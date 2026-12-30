//! Who plays what: names, slugs, content digests and the agreed match.
//!
//! # Responsibility
//! The values both sides must agree on before a match, and the checks that make text from a peer
//! safe to show and safe to look up.
//!
//! # Invariants
//! - A [`Label`] holds no control character, nothing that reorders the text around it and no letter
//!   that is drawn as nothing, so it can be drawn as it is, and none looks empty but one of blanks.
//! - A [`Slug`] holds only `a-z`, `0-9`, `_` and `-`, so it can never be a path. A client looks
//!   it up among the maps and loadouts it already has.

use crate::wire::{Reader, WireError, Writer};
use std::fmt;
use xxhash_rust::xxh64::Xxh64;

/// Longest label, in bytes of UTF-8.
const LABEL_LIMIT: usize = 64;

/// Longest slug, in bytes.
const SLUG_LIMIT: usize = 64;

/// Why a text is neither a [`Label`] nor a [`Slug`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum LabelError {
    /// The text is empty or longer than 64 bytes.
    #[error("a name must have 1 to 64 bytes, not {0}")]
    Length(usize),
    /// The text holds a character the kind of name does not allow.
    #[error("a name may not hold {0:?}")]
    Character(char),
}

/// A short text for people to read, such as a player's name or a build's version.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Label(String);

impl Label {
    /// Checks `text`.
    ///
    /// # Errors
    /// Refuses an empty or long text, and one that could disturb the text around it.
    pub fn new(text: &str) -> Result<Self, LabelError> {
        check(text, LABEL_LIMIT, |letter| {
            // Zero-width marks, and the marks that embed, override or isolate a direction.
            let disturbs = matches!(letter,
                '\u{061C}' | '\u{200B}'..='\u{200F}' | '\u{2028}'..='\u{202E}'
                | '\u{2060}'..='\u{206F}' | '\u{FEFF}' | '\u{FFF9}'..='\u{FFFB}');
            // Letters without a picture: the soft hyphen, a joiner, fillers and tags.
            let is_unseen = matches!(letter,
                '\u{00AD}' | '\u{034F}' | '\u{115F}' | '\u{1160}' | '\u{17B4}' | '\u{17B5}'
                | '\u{180B}'..='\u{180F}' | '\u{2800}' | '\u{3164}' | '\u{FFA0}'
                | '\u{E0000}'..='\u{E0FFF}');
            !letter.is_control() && !disturbs && !is_unseen
        })?;
        Ok(Self(text.to_owned()))
    }

    /// The text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub(crate) fn write(&self, writer: &mut Writer) {
        writer.text(&self.0);
    }

    pub(crate) fn read(reader: &mut Reader<'_>) -> Result<Self, WireError> {
        const WHAT: &str = "a label";
        Self::new(reader.text(LABEL_LIMIT, WHAT)?).map_err(|_| WireError::OutOfRange(WHAT))
    }
}

impl fmt::Display for Label {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// The catalog name of a map or a start loadout.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Slug(String);

impl Slug {
    /// Checks `text`.
    ///
    /// # Errors
    /// Refuses an empty or long text, and any character but `a-z`, `0-9`, `_` and `-`.
    pub fn new(text: &str) -> Result<Self, LabelError> {
        check(
            text,
            SLUG_LIMIT,
            |letter| matches!(letter, 'a'..='z' | '0'..='9' | '_' | '-'),
        )?;
        Ok(Self(text.to_owned()))
    }

    /// The text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub(crate) fn write(&self, writer: &mut Writer) {
        writer.text(&self.0);
    }

    pub(crate) fn read(reader: &mut Reader<'_>) -> Result<Self, WireError> {
        const WHAT: &str = "a slug";
        Self::new(reader.text(SLUG_LIMIT, WHAT)?).map_err(|_| WireError::OutOfRange(WHAT))
    }
}

impl fmt::Display for Slug {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

fn check(text: &str, limit: usize, allows: impl Fn(char) -> bool) -> Result<(), LabelError> {
    if text.is_empty() || text.len() > limit {
        return Err(LabelError::Length(text.len()));
    }
    match text.chars().find(|&letter| !allows(letter)) {
        Some(letter) => Err(LabelError::Character(letter)),
        None => Ok(()),
    }
}

/// A digest of the files whose content decides how a match runs: the rule catalogs, or a map.
///
/// It tells honest players that their files differ. It is no protection against a forger, who can
/// send any number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RulesDigest(pub u64);

impl RulesDigest {
    /// Digests `files`, given as name and content, in the order given. Carriage returns are left
    /// out, so a checkout with Windows line ends equals one without.
    #[must_use]
    pub fn of_files<'a>(files: impl IntoIterator<Item = (&'a str, &'a [u8])>) -> Self {
        let mut hasher = Xxh64::new(0);
        for (name, content) in files {
            let mut length = 0_u64;
            for part in content.split(|&byte| byte == b'\r') {
                hasher.update(part);
                length += part.len() as u64;
            }
            // The lengths close each file, so no byte can move into its neighbour unseen.
            hasher.update(&length.to_le_bytes());
            hasher.update(name.as_bytes());
            hasher.update(&(name.len() as u64).to_le_bytes());
        }
        Self(hasher.digest())
    }
}

/// What a machine plays with. Two machines can play together only when both parts are equal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Identity {
    /// The simulation's version. Programs whose simulation code differs must have different ones,
    /// or their match comes apart; the client puts a digest of that code into it.
    pub build: Label,
    /// The digest of the rule catalogs.
    pub rules: RulesDigest,
}

/// One player's place in the match.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Seat {
    /// Player slot, 0 to 7: the start position, the owner of the units and their colour.
    pub slot: sim_types::PlayerSlot,
    /// Name to show.
    pub name: Label,
    /// Start loadout, which is also the faction.
    pub loadout: Slug,
}

impl Seat {
    fn write(&self, writer: &mut Writer) {
        writer.byte(self.slot.id().0);
        self.name.write(writer);
        self.loadout.write(writer);
    }

    fn read(reader: &mut Reader<'_>) -> Result<Self, WireError> {
        let slot = reader.byte()?;
        Ok(Self {
            slot: sim_types::PlayerSlot::new(slot).ok_or(WireError::OutOfRange("a slot"))?,
            name: Label::read(reader)?,
            loadout: Slug::read(reader)?,
        })
    }
}

/// Everything both machines need to build the same starting world.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MatchSetup {
    /// The map, by the name of its file.
    pub map: Slug,
    /// Digest of the map file.
    pub map_digest: RulesDigest,
    /// Seed of the simulation's random numbers.
    pub seed: u64,
    /// The hosting player.
    pub host: Seat,
    /// The player who joined.
    pub guest: Seat,
}

impl MatchSetup {
    /// Appends the setup, encoded as the offer carries it, to `bytes`.
    pub fn encode(&self, bytes: &mut Vec<u8>) {
        let mut writer = Writer::appending(std::mem::take(bytes));
        self.write(&mut writer);
        *bytes = writer.into_bytes();
    }

    /// Reads a setup from the front of `bytes` and returns it with what follows it.
    ///
    /// # Errors
    /// [`WireError::Truncated`] when `bytes` ends early, or the first malformed field.
    pub fn decode(bytes: &[u8]) -> Result<(Self, &[u8]), WireError> {
        let mut reader = Reader::new(bytes);
        let setup = Self::read(&mut reader)?;
        Ok((setup, reader.rest()))
    }

    pub(crate) fn write(&self, writer: &mut Writer) {
        self.map.write(writer);
        writer.digest(self.map_digest.0);
        writer.digest(self.seed);
        self.host.write(writer);
        self.guest.write(writer);
    }

    pub(crate) fn read(reader: &mut Reader<'_>) -> Result<Self, WireError> {
        let setup = Self {
            map: Slug::read(reader)?,
            map_digest: RulesDigest(reader.digest()?),
            seed: reader.digest()?,
            host: Seat::read(reader)?,
            guest: Seat::read(reader)?,
        };
        if setup.host.slot == setup.guest.slot {
            return Err(WireError::OutOfRange("the guest's slot"));
        }
        Ok(setup)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slug_is_never_a_path() {
        assert!(Slug::new("showcase_canyon-2").is_ok());
        for text in ["../secret", "a/b", "a.b", "C:", "A", ""] {
            assert!(Slug::new(text).is_err(), "{text:?}");
        }
        assert_eq!(Slug::new(&"a".repeat(65)), Err(LabelError::Length(65)));
    }

    #[test]
    fn a_label_reads_as_written_or_is_refused() {
        assert!(Label::new("Zoë 2 (mobile)").is_ok());
        for text in [
            "",
            "a\nb",
            "a\u{202E}b",
            "a\u{200B}",
            "\u{7}",
            "\u{61C}a",
            "\u{3164}",
            "\u{E0041}",
        ] {
            assert!(Label::new(text).is_err(), "{text:?}");
        }
    }

    #[test]
    fn a_digest_sees_content_names_and_borders_but_not_line_ends() {
        let digest = |files: &[(&str, &[u8])]| RulesDigest::of_files(files.iter().copied());
        let base = digest(&[("a", b"one\ntwo"), ("b", b"three")]);
        assert_eq!(digest(&[("a", b"one\r\ntwo"), ("b", b"three")]), base);
        assert_ne!(digest(&[("a", b"one\ntwo"), ("b", b"thre")]), base);
        assert_ne!(digest(&[("a", b"one\ntwo"), ("c", b"three")]), base);
        assert_ne!(digest(&[("a", b"one\ntwot"), ("b", b"hree")]), base);
    }
}
