//! What the setup screen says in its strip: that something went wrong, or how a match ended.

use std::fmt;
use std::ops::Deref;

/// The tone of a [`Notice`], which decides how its strip looks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    /// Something went wrong: the strip of a refusal.
    Fault,
    /// How a match ended: won, lost or without a winner. A strip in the panel's own style.
    Result,
}

/// One sentence or a few for the player, with the tone they are said in. Reads as its words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    words: String,
    tone: Tone,
}

impl Notice {
    /// `words` about something that went wrong.
    #[must_use]
    pub fn fault(words: impl Into<String>) -> Self {
        Self {
            words: words.into(),
            tone: Tone::Fault,
        }
    }

    /// `words` that tell how a match ended.
    #[must_use]
    pub fn result(words: impl Into<String>) -> Self {
        Self {
            words: words.into(),
            tone: Tone::Result,
        }
    }

    /// The tone the words are said in.
    #[must_use]
    pub const fn tone(&self) -> Tone {
        self.tone
    }
}

impl Deref for Notice {
    type Target = str;

    fn deref(&self) -> &str {
        &self.words
    }
}

impl fmt::Display for Notice {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.words)
    }
}
