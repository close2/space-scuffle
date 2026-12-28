//! The extra production lines a structure gives the structure beside it, as catalog data.
//!
//! `StarCraft` II 5.0.14's Reactor lets the building it is attached to train two units at a time.
//! This module names that as a plain capability of the module's own row, so no code names a module
//! or a building (charter §3.3).
//!
//! # How it fits
//! `sim_core`'s catalog reads `extra_lines` from `structures.ron` and checks it against the
//! complete catalog. `sim_core::production` pairs each module with one touching structure and
//! runs that structure's queue on the added lines.

use serde::{Deserialize, Serialize};

/// What a module adds to the one structure it serves.
///
/// A finished module serves one finished structure of its owner whose footprint shares an edge
/// with its own over at least one cell. That structure then trains the first `1 + lines` units of
/// its queue at the same time. A structure is served by at most one module.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExtraLinesSpec {
    /// Units trained at the same time beyond the first; at least 1.
    pub lines: u8,
    /// Slugs of the structures the module can serve, each of the module's faction and training
    /// something; at least one, none twice.
    pub serves: Vec<String>,
}
