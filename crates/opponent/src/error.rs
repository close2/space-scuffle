//! Why an opponent cannot be loaded.
//!
//! # Responsibility
//! The one error type of the crate. Every variant names the file or the authored value at fault,
//! so a script's author can mend it without reading Rust.
//!
//! # Invariants
//! - Errors arise only while loading. A running opponent has none: an order the simulation
//!   refuses is simply decided again later.

use std::path::PathBuf;

/// Failure to load or validate a script or an opponent slot.
#[derive(Debug, thiserror::Error)]
pub enum OpponentError {
    /// A script file or the scripts directory could not be read.
    #[error("cannot read opponent script {path}: {source}")]
    Io {
        /// The path that failed.
        path: PathBuf,
        /// The filesystem's error.
        #[source]
        source: std::io::Error,
    },
    /// A script has invalid RON syntax or fields.
    #[error("invalid opponent script {path}: {source}")]
    Ron {
        /// The script.
        path: PathBuf,
        /// The parser's error.
        #[source]
        source: Box<ron::error::SpannedError>,
    },
    /// A script or the levels file declares a schema version this build does not read.
    #[error("unsupported opponent file version {0}")]
    Version(u32),
    /// A script names something the catalogs do not hold.
    #[error("opponent script names unknown {role} {slug:?}")]
    UnknownIdentity {
        /// The script field that names it.
        role: &'static str,
        /// The unknown slug.
        slug: String,
    },
    /// A script names a unit or structure that cannot fill the role it is given.
    #[error("{slug:?} cannot be the opponent script's {role}")]
    Unsuitable {
        /// The script field that names it.
        role: &'static str,
        /// The slug.
        slug: String,
    },
    /// A script holds a number outside its meaning, such as a count of zero.
    #[error("opponent script field {0} is out of range")]
    OutOfRange(&'static str),
    /// A slot, or the levels file's default, names a strength level the file does not hold.
    #[error("unknown opponent level {0:?}")]
    UnknownLevel(String),
    /// A computer-controlled slot is not one of the scenario's players, or is named twice.
    #[error("opponent slot {0} is not a player of the scenario, or is listed twice")]
    Slot(u8),
    /// A script is written for another start loadout than the slot's.
    #[error("opponent script {path} plays {script:?}, but slot {slot} starts with {player:?}")]
    Loadout {
        /// The script.
        path: PathBuf,
        /// The slot it was given to.
        slot: u8,
        /// The loadout the script is written for.
        script: String,
        /// The loadout of the slot's player.
        player: String,
    },
}
