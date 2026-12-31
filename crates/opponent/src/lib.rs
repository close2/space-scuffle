//! # Opponent: a scripted computer player
//!
//! Plays one slot of a match the way a person does: it looks at what its player may see and
//! answers with `PlayerCommand`s. It mines, builds, trains an army and attacks until the match ends
//! (plan `2026-12-21-scripted-opponent`).
//!
//! # Parts
//! - `script`: the authored RON script and its resolved form, [`Strategy`].
//! - `level`: strength levels, which slow any strategy down.
//! - `library`: scripts on disk and the scenario's [`OpponentSlot`]s.
//! - `brain`: [`Opponent`], the state of one computer player, and the order of a decision.
//! - `sight`: the only door to the world; it shows what the player may know.
//! - `turn`: the budget and the orders of one decision.
//! - `ground`: what the map tells every player: connected ground and resource fields.
//! - `forces`: units of both sides, weighed.
//! - `alarm`, `militia`: trouble at home, and the workers that answer it without an army.
//! - `casting`, `spells`: when the army uses its abilities, and what each is good for.
//! - `quicken`: energy spent on faster production.
//! - `economy`, `building`, `expansion`, `army`, `wave`, `search`: the decisions themselves.
//!
//! # Invariants
//! - It knows only what its player may know, and changes the match only through commands. The
//!   simulation has no code for it.
//! - Deterministic on every platform: fixed point, sorted collections and one seeded generator.
//!   `clippy.toml` bans floats, hashed collections and clocks in this crate.
//! - No unit, structure or faction is named here (charter §3.3).

#![forbid(unsafe_code)]
#![warn(missing_docs)]

mod alarm;
mod army;
mod brain;
mod building;
mod casting;
mod economy;
mod error;
mod exits;
mod expansion;
mod forces;
mod ground;
mod level;
mod library;
mod militia;
mod quicken;
mod script;
mod search;
mod sight;
mod spells;
mod surrender;
mod turn;
mod wave;

pub use brain::Opponent;
pub use error::OpponentError;
pub use ground::{field_beside, Field};
pub use level::{Level, LevelSet, LEVELS_FILE, LEVELS_FORMAT_VERSION};
pub use library::{
    load_opponents, LoadedOpponent, OpponentSlot, ScriptEntry, ScriptLibrary, SCRIPTS_DIRECTORY,
};
pub use script::{
    ArmyFirst, AttackPlan, CastingPlan, ExpansionPlan, Goal, MilitiaPlan, OpponentScript, Recipe,
    ScriptGoal, ScriptShare, Share, Strategy, Subject, SurrenderPlan, SCRIPT_FORMAT_VERSION,
};
