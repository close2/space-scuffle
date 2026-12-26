//! Letters borrowed from the fonts of this computer.
//!
//! # Responsibility
//! The game ships Latin letters, and egui's own add Greek, Cyrillic and signs. A player's name may
//! hold others, above all Chinese, Japanese and Korean ones, whose fonts are too large to ship.
//! [`Borrowing`] looks for installed fonts that have them, on a thread of its own because that reads
//! every installed font, and [`needs_shaping`] names the scripts no font helps with.
//!
//! # How it fits
//! [`HudFonts`](super::look::HudFonts) asks, and hands what is found to egui behind its own letters.
//!
//! # Invariants
//! - Every letter is looked for once, and at most [`MOST_FONTS`] fonts are kept: one may take 20 MB.
//! - A font is taken only if the reader egui uses accepts it, since egui panics on any other.

use std::collections::BTreeSet;
use std::sync::mpsc::{sync_channel, Receiver, TryRecvError};
use std::sync::Mutex;

use ab_glyph::{Font as _, FontRef};
use bevy_egui::egui;
use fontdb::{Database, FaceInfo, Style};

/// Most fonts borrowed while the game runs: names of two players in different scripts need two.
const MOST_FONTS: usize = 4;

/// Parts of the names of fonts that draw a sign for "no letter" for every letter.
const STAND_INS: [&str; 3] = ["LastResort", "Last Resort", "Blank"];

/// The search for letters the game lacks.
#[derive(Debug, Default)]
pub struct Borrowing {
    asked: BTreeSet<char>,
    borrowed: usize,
    search: Option<Mutex<Receiver<Vec<egui::FontData>>>>,
}

impl Borrowing {
    /// Looks for `missing` letters, unless they were looked for before or a search is on.
    pub fn seek(&mut self, missing: impl Iterator<Item = char>) {
        if self.is_on() {
            return;
        }
        let new: BTreeSet<char> = missing
            .filter(|letter| !self.asked.contains(letter))
            .collect();
        if new.is_empty() {
            return;
        }
        self.asked.extend(&new);
        let most = MOST_FONTS.saturating_sub(self.borrowed);
        if most == 0 {
            return;
        }
        let (sender, receiver) = sync_channel(1);
        self.search = Some(Mutex::new(receiver));
        std::thread::spawn(move || {
            let mut installed = Database::new();
            installed.load_system_fonts();
            // Nobody listens once the game has closed.
            let _ = sender.send(fonts_with(&installed, new, most));
        });
    }

    /// Whether a search is on.
    #[must_use]
    pub const fn is_on(&self) -> bool {
        self.search.is_some()
    }

    /// Whether `letter` was looked for.
    #[must_use]
    pub fn has_asked(&self, letter: char) -> bool {
        self.asked.contains(&letter)
    }

    /// The fonts a search has found, once.
    pub fn take_found(&mut self) -> Vec<egui::FontData> {
        let Some(receiver) = self
            .search
            .as_mut()
            .and_then(|search| search.get_mut().ok())
        else {
            return Vec::new();
        };
        let found = match receiver.try_recv() {
            Err(TryRecvError::Empty) => return Vec::new(),
            Ok(found) => found,
            Err(TryRecvError::Disconnected) => Vec::new(),
        };
        self.search = None;
        self.borrowed += found.len();
        found
    }
}

/// Whether `letter` belongs to a script whose letters join, reorder or run from right to left.
/// egui sets one letter after another from the left, which makes such words unreadable in any font.
#[must_use]
pub const fn needs_shaping(letter: char) -> bool {
    matches!(letter,
        // Hebrew, Arabic, Syriac, Thaana, N'Ko and their neighbours.
        '\u{0590}'..='\u{08FF}'
        // The scripts of India and Sri Lanka.
        | '\u{0900}'..='\u{0DFF}'
        // Tibetan, Burmese, Khmer and Mongolian.
        | '\u{0F00}'..='\u{109F}' | '\u{1780}'..='\u{18AF}'
        // Ready-made joined forms of Hebrew and Arabic.
        | '\u{FB1D}'..='\u{FDFF}' | '\u{FE70}'..='\u{FEFE}'
        | '\u{10800}'..='\u{10FFF}' | '\u{1E800}'..='\u{1EFFF}')
}

/// At most `most` fonts of `installed` that together have as many of `letters` as can be had.
fn fonts_with(
    installed: &Database,
    mut letters: BTreeSet<char>,
    most: usize,
) -> Vec<egui::FontData> {
    let mut found = Vec::new();
    while found.len() < most && !letters.is_empty() {
        let best = installed
            .faces()
            .filter(|face| face.style == Style::Normal && !is_stand_in(face))
            .map(|face| (letters_of(installed, face, &letters), face))
            .filter(|(had, _)| !had.is_empty())
            .max_by_key(|(had, face)| (had.len(), likeness(face)));
        let Some((had, face)) = best else {
            break;
        };
        letters.retain(|letter| !had.contains(letter));
        let data = installed.with_face_data(face.id, |bytes, index| egui::FontData {
            index,
            ..egui::FontData::from_owned(bytes.to_vec())
        });
        found.extend(data);
    }
    found
}

/// Whether `face` only marks letters that no font has.
fn is_stand_in(face: &FaceInfo) -> bool {
    let named = |name: &str| STAND_INS.iter().any(|part| name.contains(part));
    named(&face.post_script_name) || face.families.iter().any(|(family, _)| named(family))
}

/// How well `face` goes with the HUD's letters, which have no serifs and a medium weight: more is
/// better.
fn likeness(face: &FaceInfo) -> (bool, bool, std::cmp::Reverse<u16>) {
    let has_serifs = |(family, _): &(String, _)| {
        ["Serif", "Song", "Ming", "Mincho", "Batang"]
            .iter()
            .any(|part| family.contains(part))
    };
    (
        !face.families.iter().any(has_serifs),
        !face.monospaced,
        std::cmp::Reverse(face.weight.0.abs_diff(500)),
    )
}

/// Those of `letters` that `face` has an outline for, as egui would draw them.
fn letters_of(installed: &Database, face: &FaceInfo, letters: &BTreeSet<char>) -> Vec<char> {
    let had = installed.with_face_data(face.id, |bytes, index| {
        let font = FontRef::try_from_slice_and_index(bytes, index).ok()?;
        font.units_per_em()?;
        let has = |letter: &char| {
            let glyph = font.glyph_id(*letter);
            glyph.0 != 0 && font.outline(glyph).is_some()
        };
        Some(letters.iter().copied().filter(has).collect())
    });
    had.flatten().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The game's own letters stand for the installed ones, which differ between computers.
    #[test]
    fn a_font_is_borrowed_for_the_letters_it_has_and_none_for_the_others() {
        let mut installed = Database::new();
        let shipped = concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/fonts");
        installed.load_fonts_dir(shipped);
        assert!(installed.len() >= 2, "both weights of the HUD's letters");
        let found = |letters: &str| fonts_with(&installed, letters.chars().collect(), 4).len();
        assert_eq!(found("Zoë"), 1, "one font has them all");
        assert_eq!(found("Z李"), 1);
        assert_eq!(found("李"), 0);
        assert_eq!(fonts_with(&installed, BTreeSet::from(['Z']), 0).len(), 0);
    }

    #[test]
    fn a_letter_is_looked_for_once() {
        let mut borrowing = Borrowing::default();
        borrowing.seek("".chars());
        assert!(!borrowing.is_on(), "nothing is missing");
        borrowing.asked.insert('李');
        borrowing.seek("李".chars());
        assert!(!borrowing.is_on() && borrowing.has_asked('李'));
        borrowing.borrowed = MOST_FONTS;
        borrowing.seek("王".chars());
        assert!(!borrowing.is_on() && borrowing.has_asked('王'));
        assert_eq!(borrowing.take_found().len(), 0);
    }

    #[test]
    fn scripts_that_join_or_run_from_the_right_need_shaping() {
        assert!("שلनမខ".chars().all(needs_shaping));
        assert!(!"aëЖλ李かカ한ไ…🙂".chars().any(needs_shaping));
    }
}
