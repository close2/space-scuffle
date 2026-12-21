//! Whole-matrix mode of the trace tool: every battle on every seed, as one table, and the
//! comparison of two such tables.
//!
//! # Responsibility
//! [`run_matrix`] plays every battle of a matchup matrix on each selected seed with
//! [`BattleRun`], judges each run with the shared expectation check ([`Expected::holds`]), and
//! writes `<out>/matrix.csv` (one row per battle and seed, [`CSV_HEADER`]) and `<out>/matrix.md`
//! (per-battle summary, the expectation failures, and with `--compare` the battles that moved
//! against an earlier `matrix.csv`, or the line "bit-identical to <file>") It also writes
//! `<out>/reversal_classes.csv` ([`reversal_classes_csv`]): each run's reversals per class of plan
//! `2026-11-19-crowd-edge-steering` §1.2, a measurement that is never read back. With `--compare` it
//! also writes `<out>/restate.csv` and `<out>/restate.md`, the broken claims
//! classified against the compared run ([`super::restate`]).
//!
//! # How it fits
//! The measurement step of every package of plan `2026-11-04-combat-sc2-alignment` (D-5): a rule
//! or data change is run on the whole matrix and compared with the previous step's table. Battles
//! are played by the same [`BattleRun`] and judged by the same [`Expected::holds`] as the matrix
//! test `sc2_who_wins_matchup_matrix_tests.rs`, so a seed of record fails here exactly when it
//! fails there. No per-tick trace is kept: 50 battles on 20 seeds would write gigabytes, and
//! `--battle` mode ([`super::cli::run`]) traces any one battle in depth.
//!
//! # Invariants
//! - Rows are in fixture order, then seed order, whatever the number of worker threads: each
//!   run is a pure function of battle, catalog and seed, and results are placed by index.
//! - Every value in `matrix.csv` is printed exactly (survivors and ticks as integers, lead hull as
//!   the exact decimal form of the fixed-point `SimScalar`), so two tables are compared as text:
//!   a battle "moved" iff one of its rows differs or exists in one table only.
//! - A battle name that would break the CSV (a comma, quote or line break) is an error, never a
//!   silently shifted column.
//! - The blocking columns ([`super::blocking`], plan `2026-11-09-friendly-blocking` WP1) are a
//!   measurement of the same run, not part of its outcome: two tables are compared on the outcome
//!   columns only, and a table written before those columns existed ([`LEGACY_CSV_HEADER`]) is
//!   still read, with no blocking figures. The last two columns split the reversals into
//!   proposal-caused and contact-caused ones (plan `2026-11-19-crowd-edge-steering` D-5); a table
//!   written before them ([`UNSPLIT_CSV_HEADER`]) is read with its reversals unsplit.
//! - The contact checks ([`super::contact_checks`], plan `2026-11-24-solver-retarget-and-shoving`
//!   §5.1: D-SHOVE, D-R10, D-CHURN and the counters of its behaviour checks; then
//!   evidence `2026-11-25-solver-pair-cache` §2: D-SHOVE-E, B7′'s engaged unit-ticks, the
//!   enemy-overlap ticks and the friend overlap, appended last) are the last [`CHECK_COLUMNS`]
//!   columns, a measurement like the blocking columns; a table written before them
//!   ([`SPLIT_CSV_HEADER`]) is read without them. The columns of plan
//!   `2026-11-26-friend-crowd-overlap` ([`CrowdChecks`]: B6 with the spawn state, B6 over the pairs
//!   the solver corrects, B8, the solver's extended ticks) come after them; a table written
//!   before them ([`CONTACT_CSV_HEADER`]) is read without them, and its `friend_overlap` and
//!   `friend_overlap_ticks` include the starting state.
//! - The columns of plan `2026-11-27-gated-movement` (`WP0a`: H-1's held-moved counts, M1 and
//!   M1-hi, and the cost probes; [`MovementChecks`]) come last of all, [`MOVEMENT_COLUMNS`] of
//!   them; a table written before them ([`CROWD_CSV_HEADER`]) is read without them. The cost
//!   probes and H-2 as repaired (`gate_rays`, `orbit_refusals`, `terrain_transfers`,
//!   `*_shove_e_pair`, [`RETIRED_MOVEMENT_CELLS`]) read the deleted `Gated` pipeline's probes
//!   (owner answer Q0150 (a)): they are written empty and not read, so every table, before and
//!   after, keeps its columns in place.

use super::blocking::{BlockingMeter, BlockingMetrics};
use super::cli::{
    create_dir, load_catalogs, load_matrix, read, source_line, write, RunError, TraceArgs,
};
use super::contact_checks::{
    ContactChecks, ContactMeter, CrowdChecks, MovementChecks, MovementSide, SideChecks,
};
use super::reversal_class::ReversalClassCounts;
use crate::matchup::{Battle, BattleRun, Expected, Matrix, Outcome};
use sim_core::catalog::RuntimeCatalogs;
use sim_types::SimScalar;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

/// The header line of `matrix.csv`: [`CROWD_CSV_HEADER`], then the columns of plan
/// `2026-11-27-gated-movement` ([`MovementChecks`]).
pub const CSV_HEADER: &str = "battle,seed,of_record,end_tick,blue_survivors,red_survivors,\
blue_lead_hull,red_lead_hull,expectation_met,blocked_attacker_ticks,reversals,stall_giveups,\
proposal_reversals,contact_reversals,blue_shove,red_shove,blue_r10_leash,blue_r10_terrain,\
blue_r10_unruled,blue_r10_free,red_r10_leash,red_r10_terrain,red_r10_unruled,red_r10_free,\
blue_churn_explained,blue_churn_unexplained,red_churn_explained,red_churn_unexplained,\
blue_blocked,red_blocked,blue_shots,red_shots,blue_unit_ticks,red_unit_ticks,enemy_overlap,\
blue_shove_e,red_shove_e,blue_engaged_ticks,red_engaged_ticks,enemy_overlap_ticks,friend_overlap,\
friend_overlap_ticks,friend_overlap_with_spawn,friend_overlap_corrected,\
friend_overlap_corrected_ticks,blue_standing_able,red_standing_able,blue_standing_able_cross,\
red_standing_able_cross,solver_extended_ticks,solver_extended_iterations,blue_held_moved_ticks,\
red_held_moved_ticks,blue_held_moved_max,red_held_moved_max,blue_moving_ticks,red_moving_ticks,\
blue_reversals,red_reversals,blue_reversals_hi,red_reversals_hi,gate_rays,orbit_refusals,\
terrain_transfers,blue_held_moved_first_contact_ticks,red_held_moved_first_contact_ticks,\
blue_held_moved_clean_ticks,red_held_moved_clean_ticks,blue_held_moved_clean_max,\
red_held_moved_clean_max,blue_shove_e_pair,red_shove_e_pair,blue_hold_moved_clean_ticks,\
red_hold_moved_clean_ticks,blue_hold_moved_clean_max,red_hold_moved_clean_max,\
blue_hold_moved_first_contact_ticks,red_hold_moved_first_contact_ticks,blue_attack_moved_ticks,\
red_attack_moved_ticks,blue_attack_moved_max,red_attack_moved_max,blue_attack_left_band_ticks,\
red_attack_left_band_ticks";

/// The header of a `matrix.csv` written before the columns of the plan's Amendment 3 (`WP0a`'s
/// [`MovementChecks`] without the first-contact split and the repaired H-2). Still read; the
/// later columns then read as zero.
pub const WP0A_CSV_HEADER: &str = "battle,seed,of_record,end_tick,blue_survivors,red_survivors,\
blue_lead_hull,red_lead_hull,expectation_met,blocked_attacker_ticks,reversals,stall_giveups,\
proposal_reversals,contact_reversals,blue_shove,red_shove,blue_r10_leash,blue_r10_terrain,\
blue_r10_unruled,blue_r10_free,red_r10_leash,red_r10_terrain,red_r10_unruled,red_r10_free,\
blue_churn_explained,blue_churn_unexplained,red_churn_explained,red_churn_unexplained,\
blue_blocked,red_blocked,blue_shots,red_shots,blue_unit_ticks,red_unit_ticks,enemy_overlap,\
blue_shove_e,red_shove_e,blue_engaged_ticks,red_engaged_ticks,enemy_overlap_ticks,friend_overlap,\
friend_overlap_ticks,friend_overlap_with_spawn,friend_overlap_corrected,\
friend_overlap_corrected_ticks,blue_standing_able,red_standing_able,blue_standing_able_cross,\
red_standing_able_cross,solver_extended_ticks,solver_extended_iterations,blue_held_moved_ticks,\
red_held_moved_ticks,blue_held_moved_max,red_held_moved_max,blue_moving_ticks,red_moving_ticks,\
blue_reversals,red_reversals,blue_reversals_hi,red_reversals_hi,gate_rays,orbit_refusals,\
terrain_transfers";

/// The header of a `matrix.csv` written before the columns of plan `2026-11-27-gated-movement`:
/// [`CONTACT_CSV_HEADER`], then the columns of plan `2026-11-26-friend-crowd-overlap`
/// ([`CrowdChecks`]). Still read by `--compare`.
pub const CROWD_CSV_HEADER: &str = "battle,seed,of_record,end_tick,blue_survivors,red_survivors,\
blue_lead_hull,red_lead_hull,expectation_met,blocked_attacker_ticks,reversals,stall_giveups,\
proposal_reversals,contact_reversals,blue_shove,red_shove,blue_r10_leash,blue_r10_terrain,\
blue_r10_unruled,blue_r10_free,red_r10_leash,red_r10_terrain,red_r10_unruled,red_r10_free,\
blue_churn_explained,blue_churn_unexplained,red_churn_explained,red_churn_unexplained,\
blue_blocked,red_blocked,blue_shots,red_shots,blue_unit_ticks,red_unit_ticks,enemy_overlap,\
blue_shove_e,red_shove_e,blue_engaged_ticks,red_engaged_ticks,enemy_overlap_ticks,friend_overlap,\
friend_overlap_ticks,friend_overlap_with_spawn,friend_overlap_corrected,\
friend_overlap_corrected_ticks,blue_standing_able,red_standing_able,blue_standing_able_cross,\
red_standing_able_cross,solver_extended_ticks,solver_extended_iterations";

/// The header of a `matrix.csv` written before the columns of plan
/// `2026-11-26-friend-crowd-overlap`: [`SPLIT_CSV_HEADER`], then the contact checks of plan
/// `2026-11-24-solver-retarget-and-shoving` ([`ContactChecks`]), still read by `--compare`.
pub const CONTACT_CSV_HEADER: &str = "battle,seed,of_record,end_tick,blue_survivors,\
red_survivors,blue_lead_hull,red_lead_hull,expectation_met,blocked_attacker_ticks,reversals,\
stall_giveups,proposal_reversals,contact_reversals,blue_shove,red_shove,blue_r10_leash,\
blue_r10_terrain,blue_r10_unruled,blue_r10_free,red_r10_leash,red_r10_terrain,red_r10_unruled,\
red_r10_free,blue_churn_explained,blue_churn_unexplained,red_churn_explained,\
red_churn_unexplained,blue_blocked,red_blocked,blue_shots,red_shots,blue_unit_ticks,\
red_unit_ticks,enemy_overlap,blue_shove_e,red_shove_e,blue_engaged_ticks,red_engaged_ticks,\
enemy_overlap_ticks,friend_overlap,friend_overlap_ticks";

/// The header of a `matrix.csv` written before the contact checks, still read by `--compare`.
pub const SPLIT_CSV_HEADER: &str = "battle,seed,of_record,end_tick,blue_survivors,\
red_survivors,blue_lead_hull,red_lead_hull,expectation_met,blocked_attacker_ticks,reversals,\
stall_giveups,proposal_reversals,contact_reversals";

/// The header of a `matrix.csv` written before the reversal split, still read by `--compare`.
pub const UNSPLIT_CSV_HEADER: &str = "battle,seed,of_record,end_tick,blue_survivors,\
red_survivors,blue_lead_hull,red_lead_hull,expectation_met,blocked_attacker_ticks,reversals,\
stall_giveups";

/// The header of a `matrix.csv` written before the blocking columns, still read by `--compare`.
pub const LEGACY_CSV_HEADER: &str = "battle,seed,of_record,end_tick,blue_survivors,\
red_survivors,blue_lead_hull,red_lead_hull,expectation_met";

/// Outcome columns of `matrix.csv`, the whole of a legacy row.
const OUTCOME_COLUMNS: usize = 9;

/// Columns of a `matrix.csv` written before the reversal split: the outcome, then the three
/// blocking counters.
const UNSPLIT_COLUMNS: usize = 12;

/// Columns of a `matrix.csv` written before the contact checks: the outcome, the three blocking
/// counters, then the reversal split.
const SPLIT_COLUMNS: usize = 14;

/// Contact-check columns of a row written before plan `2026-11-26-friend-crowd-overlap`.
const CONTACT_COLUMNS: usize = 28;

/// The columns of plan `2026-11-26-friend-crowd-overlap` ([`CrowdChecks`]).
const CROWD_COLUMNS: usize = 9;

/// Contact-check columns at the end of a current row ([`ContactChecks`]).
const CHECK_COLUMNS: usize = CONTACT_COLUMNS + CROWD_COLUMNS;

/// Columns of a `matrix.csv` written before the columns of plan `2026-11-27-gated-movement`:
/// [`SPLIT_COLUMNS`], then the contact checks.
const CHECKED_COLUMNS: usize = SPLIT_COLUMNS + CHECK_COLUMNS;

/// Columns of plan `2026-11-27-gated-movement` at the end of a current row ([`MovementChecks`]).
pub const MOVEMENT_COLUMNS: usize = 33;

/// The columns of [`MOVEMENT_COLUMNS`] a row written before the plan's Amendment 3a has.
pub const A3_MOVEMENT_COLUMNS: usize = 21;

/// The columns of [`MOVEMENT_COLUMNS`] a row written before the plan's Amendment 3 has.
pub const WP0A_MOVEMENT_COLUMNS: usize = 13;

/// The cells of [`MOVEMENT_COLUMNS`], by index, that read the deleted `Gated` pipeline's probes
/// (the cost probes and both sides' H-2 as repaired): written empty, never read.
pub const RETIRED_MOVEMENT_CELLS: [usize; 5] = [10, 11, 12, 19, 20];

/// Columns of `matrix.csv`: [`CHECKED_COLUMNS`], then the columns of plan
/// `2026-11-27-gated-movement`.
const CSV_COLUMNS: usize = CHECKED_COLUMNS + MOVEMENT_COLUMNS;

/// One battle played on one seed.
#[derive(Debug, Clone, PartialEq)]
pub struct MatrixRow {
    /// The battle's name.
    pub battle: String,
    /// The world seed.
    pub seed: u64,
    /// Whether the seed is one of the fixture's seeds of record (those the matrix test plays).
    pub of_record: bool,
    /// Ticks played when the battle stopped (a side gone, or the tick limit).
    pub end_tick: u32,
    /// Survivors and lead-unit hull at the end.
    pub outcome: Outcome,
    /// Whether the outcome meets the battle's expectation ([`Expected::holds`]).
    pub expectation_met: bool,
    /// Both sides' blocking counters over the run; `None` for a row read from a legacy table.
    pub blocking: Option<BlockingMetrics>,
    /// Whether `blocking` splits its reversals into proposal- and contact-caused ones; `false`
    /// for a row read from a table written before the split, whose split counters read zero.
    pub reversal_split: bool,
    /// The contact checks of the run (plan `2026-11-24-solver-retarget-and-shoving` §5.1);
    /// `None` for a row read from a table written before them.
    pub checks: Option<ContactChecks>,
    /// The columns of plan `2026-11-27-gated-movement` (`WP0a`); `None` for a row read from a
    /// table written before them.
    pub movement: Option<MovementChecks>,
    /// Both sides' reversals per class ([`super::reversal_class`]), written to
    /// `reversal_classes.csv` and never to `matrix.csv`; `None` for a row read from a table.
    pub classes: Option<ReversalClassCounts>,
}

impl MatrixRow {
    /// The row as one line of `matrix.csv`, without the line break; an absent hull is empty,
    /// and so are the blocking cells of a row without blocking figures.
    #[must_use]
    pub fn csv_line(&self) -> String {
        let blocking = self.blocking.map_or_else(
            || ",,".to_owned(),
            |b| {
                format!(
                    "{},{},{}",
                    b.blocked_attacker_ticks, b.reversals, b.stall_giveups
                )
            },
        );
        let split = match self.blocking {
            Some(b) if self.reversal_split => {
                format!("{},{}", b.proposal_reversals, b.contact_reversals)
            }
            _ => ",".to_owned(),
        };
        let checks = self
            .checks
            .map_or_else(|| ",".repeat(CHECK_COLUMNS - 1), |c| checks_cells(&c));
        let movement = self
            .movement
            .map_or_else(|| ",".repeat(MOVEMENT_COLUMNS - 1), |m| movement_cells(&m));
        format!(
            "{},{blocking},{split},{checks},{movement}",
            self.outcome_line()
        )
    }

    /// The outcome columns of the row, the part two tables are compared on.
    #[must_use]
    pub fn outcome_line(&self) -> String {
        let hull = |value: Option<SimScalar>| value.map_or_else(String::new, |v| v.0.to_string());
        format!(
            "{},{},{},{},{},{},{},{},{}",
            self.battle,
            self.seed,
            self.of_record,
            self.end_tick,
            self.outcome.blue,
            self.outcome.red,
            hull(self.outcome.blue_lead_hull),
            hull(self.outcome.red_lead_hull),
            self.expectation_met
        )
    }

    /// Parses one line of `matrix.csv` (not the header): [`CSV_COLUMNS`] cells,
    /// [`SPLIT_COLUMNS`] plus [`CONTACT_COLUMNS`] for a table written before the columns of plan
    /// `2026-11-26-friend-crowd-overlap`, [`SPLIT_COLUMNS`] for one written before the contact
    /// checks, [`UNSPLIT_COLUMNS`] for a table written before the reversal split, or
    /// [`OUTCOME_COLUMNS`] for a legacy table, whose row has no blocking figures.
    ///
    /// # Errors
    /// A description of the first malformed cell.
    pub fn from_csv_line(line: &str) -> Result<Self, String> {
        let cells: Vec<&str> = line.split(',').collect();
        let columns = [
            CSV_COLUMNS,
            CHECKED_COLUMNS + A3_MOVEMENT_COLUMNS,
            CHECKED_COLUMNS + WP0A_MOVEMENT_COLUMNS,
            CHECKED_COLUMNS,
            SPLIT_COLUMNS + CONTACT_COLUMNS,
            SPLIT_COLUMNS,
            UNSPLIT_COLUMNS,
            OUTCOME_COLUMNS,
        ];
        if !columns.contains(&cells.len()) {
            return Err(format!("{} cells, expected {CSV_COLUMNS}", cells.len()));
        }
        let movement = match cells.get(CHECKED_COLUMNS..) {
            Some(rest)
                if [MOVEMENT_COLUMNS, A3_MOVEMENT_COLUMNS, WP0A_MOVEMENT_COLUMNS]
                    .contains(&rest.len())
                    && rest.iter().any(|c| !c.is_empty()) =>
            {
                Some(parse_movement(rest)?)
            }
            _ => None,
        };
        let cells = &cells[..cells.len().min(CHECKED_COLUMNS)];
        let checks = match cells.get(SPLIT_COLUMNS..) {
            Some(rest) if rest.len() >= CONTACT_COLUMNS && rest.iter().any(|c| !c.is_empty()) => {
                Some(parse_checks(rest)?)
            }
            _ => None,
        };
        let cells = &cells[..cells.len().min(SPLIT_COLUMNS)];
        let (blocking, split) = match cells.get(OUTCOME_COLUMNS..) {
            Some([] | ["", "", ""] | ["", "", "", "", ""]) => (None, false),
            Some([ticks, reversals, giveups, rest @ ..]) if !ticks.is_empty() => {
                let split = match rest {
                    [proposal, contact] if !(proposal.is_empty() && contact.is_empty()) => Some((
                        cell(proposal, "proposal_reversals")?,
                        cell(contact, "contact_reversals")?,
                    )),
                    _ => None,
                };
                let (proposal_reversals, contact_reversals) = split.unwrap_or((0, 0));
                let metrics = BlockingMetrics {
                    blocked_attacker_ticks: cell(ticks, "blocked_attacker_ticks")?,
                    reversals: cell(reversals, "reversals")?,
                    proposal_reversals,
                    contact_reversals,
                    stall_giveups: cell(giveups, "stall_giveups")?,
                };
                if split.is_some()
                    && proposal_reversals.checked_add(contact_reversals) != Some(metrics.reversals)
                {
                    return Err("reversals: not the sum of the split".to_owned());
                }
                (Some(metrics), split.is_some())
            }
            _ => return Err("blocking cells: all empty or all filled".to_owned()),
        };
        Ok(Self {
            battle: cells[0].to_owned(),
            seed: cell(cells[1], "seed")?,
            of_record: cell(cells[2], "of_record")?,
            end_tick: cell(cells[3], "end_tick")?,
            outcome: Outcome {
                blue: cell(cells[4], "blue_survivors")?,
                red: cell(cells[5], "red_survivors")?,
                blue_lead_hull: hull_cell(cells[6], "blue_lead_hull")?,
                red_lead_hull: hull_cell(cells[7], "red_lead_hull")?,
            },
            expectation_met: cell(cells[8], "expectation_met")?,
            blocking,
            reversal_split: split,
            checks,
            movement,
            classes: None,
        })
    }
}

/// The contact-check cells of a row, in [`CSV_HEADER`] order: distances to four decimals, the
/// overlap to six, counts as integers.
pub(crate) fn checks_cells(checks: &ContactChecks) -> String {
    let [blue, red] = &checks.sides;
    let mut cells = vec![format!("{:.4}", blue.shove), format!("{:.4}", red.shove)];
    for side in [blue, red] {
        cells.extend(side.r10.iter().map(u32::to_string));
    }
    for side in [blue, red] {
        cells.extend(side.churn.iter().map(u32::to_string));
    }
    for pick in [
        |s: &SideChecks| s.blocked,
        |s: &SideChecks| s.shots,
        |s: &SideChecks| s.unit_ticks,
    ] {
        cells.push(pick(blue).to_string());
        cells.push(pick(red).to_string());
    }
    cells.push(format!("{:.6}", checks.enemy_overlap));
    cells.push(format!("{:.4}", blue.shove_e));
    cells.push(format!("{:.4}", red.shove_e));
    cells.push(blue.engaged_ticks.to_string());
    cells.push(red.engaged_ticks.to_string());
    cells.push(checks.enemy_overlap_ticks.to_string());
    cells.push(format!("{:.6}", checks.friend_overlap));
    cells.push(checks.friend_overlap_ticks.to_string());
    match checks.crowd {
        Some(crowd) => {
            cells.push(format!("{:.6}", crowd.friend_overlap_with_spawn));
            cells.push(format!("{:.6}", crowd.corrected_overlap));
            cells.push(crowd.corrected_overlap_ticks.to_string());
            cells.extend(crowd.standing_able.iter().map(u32::to_string));
            cells.extend(crowd.standing_able_cross.iter().map(u32::to_string));
            cells.push(crowd.extended_ticks.to_string());
            cells.push(crowd.extended_iterations.to_string());
        }
        None => cells.extend(std::iter::repeat_n(String::new(), CROWD_COLUMNS)),
    }
    cells.join(",")
}

/// Parses the contact-check cells of a row: [`CHECK_COLUMNS`], or [`CONTACT_COLUMNS`] for a row
/// written before the columns of plan `2026-11-26-friend-crowd-overlap` (or with those cells
/// empty), which reads without them.
fn parse_checks(cells: &[&str]) -> Result<ContactChecks, String> {
    let int = |index: usize| cell::<u32>(cells[index], "contact checks");
    let real = |index: usize| cell::<f64>(cells[index], "contact checks");
    let mut sides = [SideChecks::default(); 2];
    for (side, checks) in sides.iter_mut().enumerate() {
        checks.shove = real(side)?;
        for (column, count) in checks.r10.iter_mut().enumerate() {
            *count = int(2 + 4 * side + column)?;
        }
        for (column, count) in checks.churn.iter_mut().enumerate() {
            *count = int(10 + 2 * side + column)?;
        }
        checks.blocked = int(14 + side)?;
        checks.shots = int(16 + side)?;
        checks.unit_ticks = int(18 + side)?;
        checks.shove_e = real(21 + side)?;
        checks.engaged_ticks = int(23 + side)?;
    }
    Ok(ContactChecks {
        sides,
        enemy_overlap: real(20)?,
        enemy_overlap_ticks: int(25)?,
        friend_overlap: real(26)?,
        friend_overlap_ticks: int(27)?,
        crowd: parse_crowd(&cells[CONTACT_COLUMNS..])?,
    })
}

/// Parses the [`CROWD_COLUMNS`] cells of plan `2026-11-26-friend-crowd-overlap`: `None` when the
/// row has none or they are all empty.
fn parse_crowd(cells: &[&str]) -> Result<Option<CrowdChecks>, String> {
    if cells.iter().all(|c| c.is_empty()) {
        return Ok(None);
    }
    if cells.len() != CROWD_COLUMNS {
        return Err(format!(
            "{} crowd cells, expected {CROWD_COLUMNS}",
            cells.len()
        ));
    }
    let int = |index: usize| cell::<u32>(cells[index], "crowd checks");
    let real = |index: usize| cell::<f64>(cells[index], "crowd checks");
    Ok(Some(CrowdChecks {
        friend_overlap_with_spawn: real(0)?,
        corrected_overlap: real(1)?,
        corrected_overlap_ticks: int(2)?,
        standing_able: [int(3)?, int(4)?],
        standing_able_cross: [int(5)?, int(6)?],
        extended_ticks: int(7)?,
        extended_iterations: int(8)?,
    }))
}

/// The cells of plan `2026-11-27-gated-movement` of a row, in [`CSV_HEADER`] order: the largest
/// displacement to nine decimals (below the 2⁻²⁰ of H-1 it would read as zero at four),
/// counts as integers.
pub(crate) fn movement_cells(movement: &MovementChecks) -> String {
    let [blue, red] = &movement.sides;
    let mut cells = Vec::with_capacity(MOVEMENT_COLUMNS);
    cells.push(blue.held_moved_ticks.to_string());
    cells.push(red.held_moved_ticks.to_string());
    cells.push(format!("{:.9}", blue.held_moved_max));
    cells.push(format!("{:.9}", red.held_moved_max));
    for pick in [
        |s: &MovementSide| s.moving_ticks,
        |s: &MovementSide| s.reversals,
        |s: &MovementSide| s.reversals_hi,
    ] {
        cells.push(pick(blue).to_string());
        cells.push(pick(red).to_string());
    }
    // The retired cost probes (`RETIRED_MOVEMENT_CELLS`).
    cells.extend([String::new(), String::new(), String::new()]);
    for pick in [
        |s: &MovementSide| s.held_moved_first_contact_ticks,
        |s: &MovementSide| s.held_moved_clean_ticks,
    ] {
        cells.push(pick(blue).to_string());
        cells.push(pick(red).to_string());
    }
    cells.push(format!("{:.9}", blue.held_moved_clean_max));
    cells.push(format!("{:.9}", red.held_moved_clean_max));
    // The retired H-2 as repaired (`RETIRED_MOVEMENT_CELLS`).
    cells.extend([String::new(), String::new()]);
    cells.push(blue.hold_moved_clean_ticks.to_string());
    cells.push(red.hold_moved_clean_ticks.to_string());
    cells.push(format!("{:.9}", blue.hold_moved_clean_max));
    cells.push(format!("{:.9}", red.hold_moved_clean_max));
    for pick in [
        |s: &MovementSide| s.hold_moved_first_contact_ticks,
        |s: &MovementSide| s.attack_moved_ticks,
    ] {
        cells.push(pick(blue).to_string());
        cells.push(pick(red).to_string());
    }
    cells.push(format!("{:.9}", blue.attack_moved_max));
    cells.push(format!("{:.9}", red.attack_moved_max));
    cells.push(blue.attack_left_band_ticks.to_string());
    cells.push(red.attack_left_band_ticks.to_string());
    cells.join(",")
}

/// Parses the [`MOVEMENT_COLUMNS`] cells of plan `2026-11-27-gated-movement` of a row, or the
/// [`WP0A_MOVEMENT_COLUMNS`] of a row written before its Amendment 3 (the later ones zero).
fn parse_movement(cells: &[&str]) -> Result<MovementChecks, String> {
    let int = |index: usize| cell::<u32>(cells[index], "movement checks");
    let real = |index: usize| cell::<f64>(cells[index], "movement checks");
    let amended = cells.len() >= A3_MOVEMENT_COLUMNS;
    let owner_guided = cells.len() == MOVEMENT_COLUMNS;
    let mut sides = [MovementSide::default(); 2];
    for (side, counts) in sides.iter_mut().enumerate() {
        counts.held_moved_ticks = int(side)?;
        counts.held_moved_max = real(2 + side)?;
        counts.moving_ticks = int(4 + side)?;
        counts.reversals = int(6 + side)?;
        counts.reversals_hi = int(8 + side)?;
        if amended {
            counts.held_moved_first_contact_ticks = int(13 + side)?;
            counts.held_moved_clean_ticks = int(15 + side)?;
            counts.held_moved_clean_max = real(17 + side)?;
        }
        if owner_guided {
            counts.hold_moved_clean_ticks = int(21 + side)?;
            counts.hold_moved_clean_max = real(23 + side)?;
            counts.hold_moved_first_contact_ticks = int(25 + side)?;
            counts.attack_moved_ticks = int(27 + side)?;
            counts.attack_moved_max = real(29 + side)?;
            counts.attack_left_band_ticks = int(31 + side)?;
        }
    }
    Ok(MovementChecks { sides })
}

/// Parses the cell `text` of column `column`.
fn cell<T: std::str::FromStr>(text: &str, column: &str) -> Result<T, String> {
    text.parse()
        .map_err(|_| format!("{column}: cannot read `{text}`"))
}

/// Parses a lead-hull cell: empty for a dead lead unit, otherwise an exact decimal.
fn hull_cell(text: &str, column: &str) -> Result<Option<SimScalar>, String> {
    if text.is_empty() {
        return Ok(None);
    }
    let value = text
        .parse()
        .map_err(|_| format!("{column}: cannot read `{text}`"))?;
    Ok(Some(SimScalar(value)))
}

/// `matrix.csv` for `rows`, header first.
#[must_use]
pub fn matrix_csv(rows: &[MatrixRow]) -> String {
    let mut out = String::from(CSV_HEADER);
    out.push('\n');
    for row in rows {
        out.push_str(&row.csv_line());
        out.push('\n');
    }
    out
}

/// Reads the rows of the `matrix.csv` text `text`, which came from `path`.
///
/// # Errors
/// [`RunError::Csv`] if the header is neither [`CSV_HEADER`] nor [`LEGACY_CSV_HEADER`], or a
/// row is malformed.
pub fn parse_matrix_csv(path: &Path, text: &str) -> Result<Vec<MatrixRow>, RunError> {
    let error = |line: usize, reason: String| RunError::Csv {
        path: path.to_owned(),
        line,
        reason,
    };
    let mut lines = text.lines();
    if !matches!(
        lines.next(),
        Some(
            CSV_HEADER
                | WP0A_CSV_HEADER
                | CROWD_CSV_HEADER
                | CONTACT_CSV_HEADER
                | SPLIT_CSV_HEADER
                | UNSPLIT_CSV_HEADER
                | LEGACY_CSV_HEADER
        )
    ) {
        return Err(error(1, format!("the header is not `{CSV_HEADER}`")));
    }
    lines
        .enumerate()
        .filter(|(_, line)| !line.is_empty())
        .map(|(index, line)| {
            MatrixRow::from_csv_line(line).map_err(|reason| error(index + 2, reason))
        })
        .collect()
}

/// The comparison of a whole-matrix run with an earlier `matrix.csv`.
#[derive(Debug, Clone, PartialEq)]
pub struct Comparison {
    /// The earlier `matrix.csv`.
    pub file: PathBuf,
    /// Its rows.
    pub before: Vec<MatrixRow>,
    /// Battles with a row that differs or exists in one table only: in the order of this run,
    /// then those only in the earlier table, by name. Empty when the tables are identical.
    pub moved: Vec<String>,
}

impl Comparison {
    /// Compares `after` with the rows `before` read from `file`.
    #[must_use]
    pub fn new(file: PathBuf, before: Vec<MatrixRow>, after: &[MatrixRow]) -> Self {
        let (old, new) = (outcome_lines(&before), outcome_lines(after));
        let mut moved = Vec::new();
        let mut seen = BTreeSet::new();
        for row in after.iter().chain(&before) {
            if !seen.insert(row.battle.as_str()) {
                continue;
            }
            if seeds_moved(&old, &new, &row.battle) > 0 {
                moved.push(row.battle.clone());
            }
        }
        // Battles only in the earlier table come after this run's, by name.
        let only_before: BTreeSet<String> = before
            .iter()
            .filter(|row| !after.iter().any(|a| a.battle == row.battle))
            .map(|row| row.battle.clone())
            .collect();
        moved.retain(|name| !only_before.contains(name));
        moved.extend(only_before);
        Self {
            file,
            before,
            moved,
        }
    }
}

/// Each row's outcome columns, by battle and seed.
fn outcome_lines(rows: &[MatrixRow]) -> BTreeMap<(String, u64), String> {
    rows.iter()
        .map(|row| ((row.battle.clone(), row.seed), row.outcome_line()))
        .collect()
}

/// Seeds of `battle` whose row differs between `old` and `new`, or exists in one only.
fn seeds_moved(
    old: &BTreeMap<(String, u64), String>,
    new: &BTreeMap<(String, u64), String>,
    battle: &str,
) -> usize {
    let keys: BTreeSet<&(String, u64)> = old
        .keys()
        .chain(new.keys())
        .filter(|(name, _)| name == battle)
        .collect();
    keys.into_iter()
        .filter(|key| old.get(*key) != new.get(*key))
        .count()
}

/// What a whole-matrix run wrote.
#[derive(Debug, Clone)]
pub struct MatrixOutput {
    /// The directory holding `matrix.csv` and `matrix.md`.
    pub directory: PathBuf,
    /// Every run, in fixture order then seed order.
    pub rows: Vec<MatrixRow>,
    /// The comparison with `--compare`'s file, if one was given.
    pub comparison: Option<Comparison>,
}

/// Plays every battle of `args`'s fixture on every selected seed, and writes `matrix.csv` and
/// `matrix.md` into `args.out`.
///
/// # Errors
/// [`RunError::Usage`] without `--all-battles`; [`RunError::Csv`] for a battle name the CSV
/// cannot hold or a malformed `--compare` file; [`RunError::Battle`] for a battle that fails to
/// set up or raises a simulation diagnostic; and the I/O, fixture and catalog errors.
pub fn run_matrix(args: &TraceArgs) -> Result<MatrixOutput, RunError> {
    if !args.all_battles {
        return Err(RunError::Usage(
            "whole-matrix mode needs --all-battles".into(),
        ));
    }
    let matrix = load_matrix(args)?;
    let csv_path = args.out.join("matrix.csv");
    for (index, battle) in matrix.battles.iter().enumerate() {
        if battle.name.contains([',', '"', '\n', '\r']) {
            return Err(RunError::Csv {
                path: csv_path,
                line: index + 2,
                reason: format!(
                    "battle name `{}` holds a comma, quote or line break",
                    battle.name
                ),
            });
        }
    }
    let catalogs = load_catalogs(args)?;
    let seeds = args.seed_list(&matrix.seeds);
    let rows = play_matrix(&matrix, &catalogs, &seeds, args.jobs)?;
    let comparison = match &args.compare {
        Some(file) => {
            let before = parse_matrix_csv(file, &read(file)?)?;
            Some(Comparison::new(file.clone(), before, &rows))
        }
        None => None,
    };
    create_dir(&args.out)?;
    write(&csv_path, &matrix_csv(&rows))?;
    write(
        &args.out.join("reversal_classes.csv"),
        &reversal_classes_csv(&rows),
    )?;
    let preamble = format!(
        "{} Seeds per battle: {} ({} of record).",
        source_line(args),
        seeds.len(),
        seeds
            .iter()
            .filter(|seed| matrix.seeds.contains(seed))
            .count()
    );
    write(
        &args.out.join("matrix.md"),
        &matrix_markdown(&matrix, &preamble, &rows, comparison.as_ref()),
    )?;
    if let Some(comparison) = &comparison {
        let restatements = super::restate::classify(&matrix, &comparison.before, &rows);
        write(
            &args.out.join("restate.csv"),
            &super::restate::restate_csv(&restatements),
        )?;
        write(
            &args.out.join("restate.md"),
            &super::restate::restate_markdown(
                &restatements,
                &comparison.file.display().to_string(),
                &source_line(args),
            ),
        )?;
    }
    Ok(MatrixOutput {
        directory: args.out.clone(),
        rows,
        comparison,
    })
}

/// Plays every battle of `matrix` with `catalogs` on every one of `seeds`, `jobs` battles at a
/// time, and returns the rows in fixture order then seed order.
///
/// # Errors
/// [`RunError::Battle`] for the first run (in that order) that failed.
pub fn play_matrix(
    matrix: &Matrix,
    catalogs: &RuntimeCatalogs,
    seeds: &[u64],
    jobs: usize,
) -> Result<Vec<MatrixRow>, RunError> {
    let runs: Vec<(&Battle, u64)> = matrix
        .battles
        .iter()
        .flat_map(|battle| seeds.iter().map(move |&seed| (battle, seed)))
        .collect();
    // PERFORMANCE RATIONALE:
    // Why: the whole matrix on 20 seeds is 1000 battles, some with over a hundred units; in
    // series that takes many minutes even in a release build.
    // What: worker threads claim runs from a shared counter; each result is stored with its
    // index and the rows are put back in run order afterwards.
    // Trade-off: one catalog clone per run and a sort, in exchange for a run that scales with
    // `--jobs`. Each run is independent and deterministic, so the output does not depend on it.
    let next = AtomicUsize::new(0);
    let mut results: Vec<(usize, Result<MatrixRow, RunError>)> = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..jobs.max(1))
            .map(|_| {
                scope.spawn(|| {
                    let mut done = Vec::new();
                    loop {
                        let index = next.fetch_add(1, Ordering::Relaxed);
                        let Some(&(battle, seed)) = runs.get(index) else {
                            break done;
                        };
                        done.push((index, play_one(matrix, battle, catalogs, seed)));
                    }
                })
            })
            .collect();
        workers
            .into_iter()
            .flat_map(|worker| match worker.join() {
                Ok(done) => done,
                Err(payload) => std::panic::resume_unwind(payload),
            })
            .collect()
    });
    results.sort_by_key(|(index, _)| *index);
    results.into_iter().map(|(_, row)| row).collect()
}

/// Plays `battle` of `matrix` on `seed` to its end.
fn play_one(
    matrix: &Matrix,
    battle: &Battle,
    catalogs: &RuntimeCatalogs,
    seed: u64,
) -> Result<MatrixRow, RunError> {
    let failed = |source: RunError| RunError::Battle {
        battle: battle.name.clone(),
        seed,
        source: Box::new(source),
    };
    let mut run = BattleRun::new(battle, catalogs.clone(), seed, matrix.jitter_for(seed))
        .map_err(|source| failed(source.into()))?;
    let mut meter = BlockingMeter::new();
    let mut contact = ContactMeter::new();
    contact.observe(&run.world);
    while !run.is_finished() {
        let diagnostics = run.step();
        meter.observe(&run.world);
        contact.observe(&run.world);
        if !diagnostics.is_empty() {
            return Err(failed(RunError::Diagnostics {
                seed,
                tick: run.ticks_played(),
                diagnostics: format!("{diagnostics:?}"),
            }));
        }
    }
    let outcome = Outcome::of(&run);
    Ok(MatrixRow {
        battle: battle.name.clone(),
        seed,
        of_record: matrix.seeds.contains(&seed),
        end_tick: run.ticks_played(),
        outcome,
        expectation_met: battle.expect.holds(&outcome),
        blocking: Some(meter.total()),
        reversal_split: true,
        checks: Some(contact.total()),
        movement: Some(contact.movement()),
        classes: Some(meter.class_total()),
    })
}

/// Header of `reversal_classes.csv`.
pub const CLASSES_CSV_HEADER: &str =
    "battle,seed,of_record,contact,route_adoption,walk_retreat,crossing_body,other_proposal";

/// One line per row that holds class counts ([`MatrixRow::classes`]), after
/// [`CLASSES_CSV_HEADER`]: the reversals of both sides per class of plan
/// `2026-11-19-crowd-edge-steering` §1.2 ([`super::reversal_class`]). R-E as that plan's probe
/// counted it is `crossing_body + other_proposal`.
#[must_use]
pub fn reversal_classes_csv(rows: &[MatrixRow]) -> String {
    let mut out = String::from(CLASSES_CSV_HEADER);
    out.push('\n');
    for row in rows {
        let Some(c) = row.classes else {
            continue;
        };
        push(
            &mut out,
            format_args!(
                "{},{},{},{},{},{},{},{}\n",
                row.battle,
                row.seed,
                row.of_record,
                c.contact,
                c.route_adoption,
                c.walk_retreat,
                c.crossing_body,
                c.other_proposal
            ),
        );
    }
    out
}

/// The per-battle figures of `matrix.md`.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
struct BattleStats {
    seeds: usize,
    blue_wins: usize,
    red_wins: usize,
    unresolved: usize,
    both_gone: usize,
    survivors: [f64; 2],
    end_tick: f64,
    /// Mean lead hull over the seeds on which the lead unit lived, and that seed count.
    lead_hull: [(f64, usize); 2],
    failures_of_record: usize,
    failures: usize,
}

impl BattleStats {
    /// The figures of `battle`'s rows among `rows`.
    fn of(rows: &[MatrixRow], battle: &str) -> Self {
        let rows: Vec<&MatrixRow> = rows.iter().filter(|row| row.battle == battle).collect();
        let count = |test: &dyn Fn(&MatrixRow) -> bool| rows.iter().filter(|row| test(row)).count();
        let mean = |values: Vec<f64>| -> (f64, usize) {
            let n = values.len();
            if n == 0 {
                return (0.0, 0);
            }
            (values.iter().sum::<f64>() / f64::from(count_u32(n)), n)
        };
        let survivors = |pick: fn(&Outcome) -> usize| {
            mean(
                rows.iter()
                    .map(|row| f64::from(count_u32(pick(&row.outcome))))
                    .collect(),
            )
            .0
        };
        let hull = |pick: fn(&Outcome) -> Option<SimScalar>| {
            mean(
                rows.iter()
                    .filter_map(|row| pick(&row.outcome))
                    .map(|value| f64::from(value.to_f32()))
                    .collect(),
            )
        };
        Self {
            seeds: rows.len(),
            blue_wins: count(&|row| row.outcome.blue > 0 && row.outcome.red == 0),
            red_wins: count(&|row| row.outcome.red > 0 && row.outcome.blue == 0),
            unresolved: count(&|row| row.outcome.blue > 0 && row.outcome.red > 0),
            both_gone: count(&|row| row.outcome.blue == 0 && row.outcome.red == 0),
            survivors: [survivors(|o| o.blue), survivors(|o| o.red)],
            end_tick: mean(rows.iter().map(|row| f64::from(row.end_tick)).collect()).0,
            lead_hull: [hull(|o| o.blue_lead_hull), hull(|o| o.red_lead_hull)],
            failures_of_record: count(&|row| row.of_record && !row.expectation_met),
            failures: count(&|row| !row.expectation_met),
        }
    }

    /// Mean survivors, `blue – red`.
    fn survivors_cell(&self) -> String {
        format!("{:.2} – {:.2}", self.survivors[0], self.survivors[1])
    }

    /// Mean lead hull of one side, with the number of seeds it lived on; `—` if it never did.
    fn hull_cell(&self, side: usize) -> String {
        let (mean, seeds) = self.lead_hull[side];
        if seeds == 0 {
            "—".to_owned()
        } else {
            format!("{mean:.2} ({seeds})")
        }
    }
}

/// Appends formatted text to `out`.
fn push(out: &mut String, args: std::fmt::Arguments<'_>) {
    out.push_str(&std::fmt::format(args));
}

/// Converts a count to `u32`, saturating; matrices hold far fewer runs.
fn count_u32(count: usize) -> u32 {
    u32::try_from(count).unwrap_or(u32::MAX)
}

/// The names of the battles in `rows`, in first-appearance order.
fn battle_names(rows: &[MatrixRow]) -> Vec<&str> {
    let mut seen = BTreeSet::new();
    rows.iter()
        .map(|row| row.battle.as_str())
        .filter(|name| seen.insert(*name))
        .collect()
}

/// `matrix.md`: totals, the per-battle table, the expectation failures, and the comparison.
#[must_use]
pub fn matrix_markdown(
    matrix: &Matrix,
    preamble: &str,
    rows: &[MatrixRow],
    comparison: Option<&Comparison>,
) -> String {
    let names = battle_names(rows);
    let failures: Vec<&MatrixRow> = rows.iter().filter(|row| !row.expectation_met).collect();
    let mut out = format!(
        "# Whole matrix\n\n{preamble}\n\n{} battles, {} runs. Expectation failures: {} on the \
         seeds of record, {} over all seeds.\n\n",
        names.len(),
        rows.len(),
        failures.iter().filter(|row| row.of_record).count(),
        failures.len()
    );
    if let Some(comparison) = comparison {
        out.push_str(&comparison_section(comparison, rows));
    }
    out.push_str(
        "## Battles\n\nMeans over the seeds; lead hull is the first unit's life, averaged over \
         the seeds it lived on (that count in brackets).\n\n\
         | Battle | Seeds | Blue wins | Red wins | Unresolved | Both gone | Survivors blue – red \
         | End tick | Blue lead hull | Red lead hull | Failures of record | Failures, all seeds |\n\
         |---|---|---|---|---|---|---|---|---|---|---|---|\n",
    );
    for name in &names {
        let s = BattleStats::of(rows, name);
        push(
            &mut out,
            format_args!(
                "| {name} | {} | {} | {} | {} | {} | {} | {:.1} | {} | {} | {} | {} |\n",
                s.seeds,
                s.blue_wins,
                s.red_wins,
                s.unresolved,
                s.both_gone,
                s.survivors_cell(),
                s.end_tick,
                s.hull_cell(0),
                s.hull_cell(1),
                s.failures_of_record,
                s.failures
            ),
        );
    }
    out.push_str(&failures_section(matrix, &failures));
    out.push_str(&blocking_section(rows, comparison));
    out
}

/// Both sides' blocking counters summed over `rows`, or `None` if a row has none, with whether
/// every row splits its reversals.
fn blocking_sum<'a>(
    rows: impl IntoIterator<Item = &'a MatrixRow>,
) -> Option<(BlockingMetrics, bool)> {
    rows.into_iter()
        .try_fold((BlockingMetrics::default(), true), |(sum, split), row| {
            row.blocking
                .map(|blocking| (sum.plus(blocking), split && row.reversal_split))
        })
}

/// The per-battle blocking counters, summed over the seeds, with the earlier table's totals.
fn blocking_section(rows: &[MatrixRow], comparison: Option<&Comparison>) -> String {
    let mut out = String::from(
        "\n## Blocking\n\nBoth sides' counters of plan `2026-11-09-friendly-blocking` WP1, summed \
         over the seeds: unit-ticks out of range behind a friend that will not yield, step \
         reversals under an unchanged order (D-1.4), and orders given up for lack of progress.\n\n",
    );
    let cell = |sum: Option<(BlockingMetrics, bool)>| {
        sum.map_or_else(
            || "— | — | — | — | —".to_owned(),
            |(b, split)| {
                let split = if split {
                    format!("{} | {}", b.proposal_reversals, b.contact_reversals)
                } else {
                    "— | —".to_owned()
                };
                format!(
                    "{} | {} | {split} | {}",
                    b.blocked_attacker_ticks, b.reversals, b.stall_giveups
                )
            },
        )
    };
    if let Some(comparison) = comparison {
        push(
            &mut out,
            format_args!(
                "All battles: {} before, {} now (blocked ticks | reversals | proposal-caused | \
                 contact-caused | give-ups).\n\n",
                cell(blocking_sum(&comparison.before)),
                cell(blocking_sum(rows))
            ),
        );
    }
    out.push_str(
        "| Battle | Blocked attacker ticks | Reversals | Proposal-caused | Contact-caused | Stall \
         give-ups |\n|---|---|---|---|---|---|\n",
    );
    for name in battle_names(rows) {
        let sum = blocking_sum(rows.iter().filter(|row| row.battle == name));
        push(&mut out, format_args!("| {name} | {} |\n", cell(sum)));
    }
    out
}

/// The table of runs that broke their battle's expectation.
fn failures_section(matrix: &Matrix, failures: &[&MatrixRow]) -> String {
    let mut out = String::from("\n## Expectation failures\n\n");
    if failures.is_empty() {
        out.push_str("None: every run meets its battle's expectation.\n");
        return out;
    }
    out.push_str(
        "| Battle | Seed | Of record | Survivors blue – red | Lead hull blue / red | End tick | \
         Expected |\n|---|---|---|---|---|---|---|\n",
    );
    let hull = |value: Option<SimScalar>| value.map_or_else(|| "—".to_owned(), |v| v.to_string());
    for row in failures {
        let expected = matrix.battle(&row.battle).map_or_else(
            |_| "battle not in the fixture".to_owned(),
            |b| match b.known_bug.as_deref() {
                // An expected failure of the matrix test (plan `2026-11-20-contact-solver`
                // Amendment 19): listed with its bug, so a reader does not take it for news.
                Some(bug) => format!("{} (known bug {bug})", expected_cell(&b.expect)),
                None => expected_cell(&b.expect),
            },
        );
        push(
            &mut out,
            format_args!(
                "| {} | {} | {} | {} – {} | {} / {} | {} | {expected} |\n",
                row.battle,
                row.seed,
                if row.of_record { "yes" } else { "no" },
                row.outcome.blue,
                row.outcome.red,
                hull(row.outcome.blue_lead_hull),
                hull(row.outcome.red_lead_hull),
                row.end_tick
            ),
        );
    }
    out
}

/// An expectation as text: survivor ranges, and hull ranges when recorded.
fn expected_cell(expect: &Expected) -> String {
    let mut text = format!(
        "blue {}–{}, red {}–{}",
        expect.blue.0, expect.blue.1, expect.red.0, expect.red.1
    );
    for (side, range) in [("blue", expect.blue_lead_hp), ("red", expect.red_lead_hp)] {
        if let Some((low, high)) = range {
            push(&mut text, format_args!(", {side} lead hull {low}–{high}"));
        }
    }
    for (side, alive) in [
        ("blue", expect.blue_lead_alive),
        ("red", expect.red_lead_alive),
    ] {
        if let Some(alive) = alive {
            let fate = if alive { "alive" } else { "dead" };
            push(&mut text, format_args!(", {side} lead {fate}"));
        }
    }
    text
}

/// The comparison with an earlier table: "bit-identical", or the moved battles before and after.
fn comparison_section(comparison: &Comparison, rows: &[MatrixRow]) -> String {
    let file = comparison.file.display();
    if comparison.moved.is_empty() {
        return format!(
            "Comparison: bit-identical to `{file}` (all {} rows match).\n\n",
            rows.len()
        );
    }
    let (old, new) = (outcome_lines(&comparison.before), outcome_lines(rows));
    let mut out = format!(
        "## Moved against `{file}`\n\nBattles moved: {}. Before and after are means over each \
         table's seeds.\n\n\
         | Battle | Seeds moved | Survivors before | after | End tick before | after | Lead hull \
         blue / red before | after | Failures of record / all before | after |\n\
         |---|---|---|---|---|---|---|---|---|---|\n",
        comparison.moved.len()
    );
    for name in &comparison.moved {
        let before = BattleStats::of(&comparison.before, name);
        let after = BattleStats::of(rows, name);
        push(
            &mut out,
            format_args!(
            "| {name} | {} | {} | {} | {:.1} | {:.1} | {} / {} | {} / {} | {} / {} | {} / {} |\n",
            seeds_moved(&old, &new, name),
            before.survivors_cell(),
            after.survivors_cell(),
            before.end_tick,
            after.end_tick,
            before.hull_cell(0),
            before.hull_cell(1),
            after.hull_cell(0),
            after.hull_cell(1),
            before.failures_of_record,
            before.failures,
            after.failures_of_record,
            after.failures
        ),
        );
    }
    out.push('\n');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(battle: &str, seed: u64, blue: usize, hull: Option<SimScalar>) -> MatrixRow {
        MatrixRow {
            battle: battle.to_owned(),
            seed,
            of_record: seed == 1,
            end_tick: 120,
            outcome: Outcome {
                blue,
                red: 0,
                blue_lead_hull: hull,
                red_lead_hull: None,
            },
            expectation_met: true,
            blocking: Some(BlockingMetrics {
                blocked_attacker_ticks: 7,
                reversals: 3,
                proposal_reversals: 2,
                contact_reversals: 1,
                stall_giveups: 1,
            }),
            reversal_split: true,
            checks: Some(ContactChecks {
                sides: [
                    SideChecks {
                        shove: 1.25,
                        shove_e: 0.5,
                        r10: [1, 2, 3, 4],
                        churn: [5, 6],
                        blocked: 7,
                        shots: 8,
                        unit_ticks: 9,
                        engaged_ticks: 4,
                    },
                    SideChecks {
                        shove: 0.0,
                        shove_e: 0.0,
                        r10: [0, 0, 0, 11],
                        churn: [0, 12],
                        blocked: 13,
                        shots: 14,
                        unit_ticks: 15,
                        engaged_ticks: 10,
                    },
                ],
                enemy_overlap: 0.031_25,
                enemy_overlap_ticks: 3,
                friend_overlap: 0.062_5,
                friend_overlap_ticks: 2,
                crowd: Some(CrowdChecks {
                    friend_overlap_with_spawn: 0.312_5,
                    corrected_overlap: 0.046_875,
                    corrected_overlap_ticks: 1,
                    standing_able: [3, 5],
                    standing_able_cross: [0, 2],
                    extended_ticks: 6,
                    extended_iterations: 70,
                }),
            }),
            movement: Some(MovementChecks {
                sides: [
                    MovementSide {
                        held_moved_ticks: 3,
                        held_moved_max: 0.031_25,
                        moving_ticks: 400,
                        reversals: 2,
                        reversals_hi: 1,
                        held_moved_first_contact_ticks: 1,
                        held_moved_clean_ticks: 2,
                        held_moved_clean_max: 0.031_25,
                        hold_moved_clean_ticks: 1,
                        attack_moved_ticks: 2,
                        attack_moved_max: 0.015_625,
                        ..MovementSide::default()
                    },
                    MovementSide {
                        held_moved_ticks: 0,
                        held_moved_max: 0.0,
                        moving_ticks: 300,
                        reversals: 0,
                        reversals_hi: 0,
                        ..MovementSide::default()
                    },
                ],
            }),
            classes: None,
        }
    }

    #[test]
    fn a_row_survives_the_csv_exactly() -> Result<(), String> {
        // A hull with every fractional bit set has a long exact decimal form.
        let awkward = SimScalar::from_raw((37 << 32) | 0xFFFF_FFFF);
        let tiny = SimScalar::from_raw(1);
        for hull in [
            None,
            Some(SimScalar::from_i32(45)),
            Some(awkward),
            Some(tiny),
        ] {
            let original = row("a_b", 3_203_386_110, 2, hull);
            let line = original.csv_line();
            assert_eq!(MatrixRow::from_csv_line(&line)?, original, "{line}");
        }
        Ok(())
    }

    #[test]
    fn a_legacy_row_reads_without_blocking_figures_and_compares_on_its_outcome(
    ) -> Result<(), String> {
        let current = row("a_b", 5, 2, Some(SimScalar::from_i32(45)));
        let legacy = MatrixRow::from_csv_line(&current.outcome_line())?;
        assert_eq!(legacy.blocking, None);
        assert_eq!(legacy.outcome_line(), current.outcome_line());
        assert!(legacy.csv_line().ends_with(",,,,,"));
        assert_eq!(MatrixRow::from_csv_line(&legacy.csv_line())?, legacy);
        let comparison = Comparison::new(PathBuf::from("m.csv"), vec![legacy], &[current]);
        assert_eq!(comparison.moved, Vec::<String>::new());
        let path = Path::new("m.csv");
        assert!(parse_matrix_csv(path, &format!("{LEGACY_CSV_HEADER}\n")).is_ok());
        Ok(())
    }

    /// Plan `2026-11-19-crowd-edge-steering` D-5: a table written before the reversal split
    /// still parses, with its reversals unsplit, and compares on its outcome; a split row whose
    /// parts do not sum to its reversals is malformed.
    #[test]
    fn an_unsplit_row_reads_with_its_reversals_and_compares_on_its_outcome() -> Result<(), String> {
        let current = row("a_b", 5, 2, Some(SimScalar::from_i32(45)));
        let unsplit_line = format!("{},7,3,1", current.outcome_line());
        let unsplit = MatrixRow::from_csv_line(&unsplit_line)?;
        assert!(!unsplit.reversal_split);
        assert_eq!(unsplit.blocking.map(|b| b.reversals), Some(3));
        assert!(unsplit.csv_line().ends_with(&format!(
            ",7,3,1,,{}",
            ",".repeat(CHECK_COLUMNS + MOVEMENT_COLUMNS)
        )));
        assert_eq!(MatrixRow::from_csv_line(&unsplit.csv_line())?, unsplit);
        let comparison = Comparison::new(PathBuf::from("m.csv"), vec![unsplit], &[current]);
        assert_eq!(comparison.moved, Vec::<String>::new());
        let path = Path::new("m.csv");
        let table = format!("{UNSPLIT_CSV_HEADER}\n{unsplit_line}\n");
        assert_eq!(
            parse_matrix_csv(path, &table)
                .map_err(|e| e.to_string())?
                .len(),
            1
        );
        assert!(MatrixRow::from_csv_line("a,1,true,5,1,0,,,true,1,3,0,2,0").is_err());
        assert!(MatrixRow::from_csv_line("a,1,true,5,1,0,,,true,1,3,0,2,").is_err());
        Ok(())
    }

    /// W0-T4 (plan `2026-11-24-solver-retarget-and-shoving`): a table written before the
    /// contact checks still parses, without them, and compares on its outcome; the new columns
    /// come last.
    #[test]
    fn a_row_written_before_the_contact_checks_reads_without_them() -> Result<(), String> {
        let current = row("a_b", 5, 2, Some(SimScalar::from_i32(45)));
        assert!(CSV_HEADER.starts_with(SPLIT_CSV_HEADER));
        let line = current.csv_line();
        let old_line = line
            .split(',')
            .take(SPLIT_COLUMNS)
            .collect::<Vec<_>>()
            .join(",");
        let old = MatrixRow::from_csv_line(&old_line)?;
        assert_eq!(old.checks, None);
        assert_eq!(old.blocking, current.blocking);
        assert_eq!(MatrixRow::from_csv_line(&old.csv_line())?, old);
        let path = Path::new("m.csv");
        let table = format!("{SPLIT_CSV_HEADER}\n{old_line}\n");
        let rows = parse_matrix_csv(path, &table).map_err(|e| e.to_string())?;
        let comparison = Comparison::new(PathBuf::from("m.csv"), rows, &[current]);
        assert_eq!(comparison.moved, Vec::<String>::new());
        assert!(MatrixRow::from_csv_line(&format!("{old_line},1.5,x")).is_err());
        Ok(())
    }

    /// Plan `2026-11-26-friend-crowd-overlap` WP0: a table written before its columns still
    /// parses, without them, and compares on its outcome; the new columns come last.
    #[test]
    fn a_row_written_before_the_crowd_columns_reads_without_them() -> Result<(), String> {
        let current = row("a_b", 5, 2, Some(SimScalar::from_i32(45)));
        assert!(CSV_HEADER.starts_with(CONTACT_CSV_HEADER));
        let line = current.csv_line();
        let old_line = line
            .split(',')
            .take(SPLIT_COLUMNS + CONTACT_COLUMNS)
            .collect::<Vec<_>>()
            .join(",");
        let old = MatrixRow::from_csv_line(&old_line)?;
        let checks = old.checks.ok_or("contact checks")?;
        assert_eq!(checks.crowd, None);
        assert_eq!(
            Some(ContactChecks {
                crowd: None,
                ..checks
            }),
            current.checks.map(|c| ContactChecks { crowd: None, ..c })
        );
        assert_eq!(MatrixRow::from_csv_line(&old.csv_line())?, old);
        let path = Path::new("m.csv");
        let table = format!("{CONTACT_CSV_HEADER}\n{old_line}\n");
        let rows = parse_matrix_csv(path, &table).map_err(|e| e.to_string())?;
        let comparison = Comparison::new(PathBuf::from("m.csv"), rows, &[current]);
        assert_eq!(comparison.moved, Vec::<String>::new());
        assert!(MatrixRow::from_csv_line(&format!("{old_line},0.5,0.1,1,0,0,0,0,0,x")).is_err());
        Ok(())
    }

    /// Plan `2026-11-27-gated-movement` `WP0a`: a table written before the H-1, M1 and probe
    /// columns still parses, without them, and compares on its outcome; the new columns come
    /// last, and a row with them survives the CSV.
    #[test]
    fn a_row_written_before_the_movement_columns_reads_without_them() -> Result<(), String> {
        let current = row("a_b", 5, 2, Some(SimScalar::from_i32(45)));
        assert!(CSV_HEADER.starts_with(CROWD_CSV_HEADER));
        assert_eq!(
            CSV_HEADER.split(',').count(),
            CROWD_CSV_HEADER.split(',').count() + MOVEMENT_COLUMNS
        );
        let line = current.csv_line();
        assert_eq!(MatrixRow::from_csv_line(&line)?, current);
        let old_line = line
            .split(',')
            .take(CHECKED_COLUMNS)
            .collect::<Vec<_>>()
            .join(",");
        let old = MatrixRow::from_csv_line(&old_line)?;
        assert_eq!(old.movement, None);
        assert_eq!(old.checks, current.checks);
        assert_eq!(MatrixRow::from_csv_line(&old.csv_line())?, old);
        let path = Path::new("m.csv");
        let table = format!("{CROWD_CSV_HEADER}\n{old_line}\n");
        let rows = parse_matrix_csv(path, &table).map_err(|e| e.to_string())?;
        let comparison = Comparison::new(PathBuf::from("m.csv"), rows, &[current]);
        assert_eq!(comparison.moved, Vec::<String>::new());
        Ok(())
    }

    /// Q0150 (a): the retired cells of the deleted `Gated` pipeline's probes are written empty and
    /// keep their header names; a row written before, with numbers in them, still reads and equals
    /// the row written now.
    #[test]
    fn the_retired_probe_cells_are_written_empty_and_ignored() -> Result<(), String> {
        let current = row("a_b", 5, 2, Some(SimScalar::from_i32(45)));
        let names: Vec<&str> = CSV_HEADER.split(',').skip(CHECKED_COLUMNS).collect();
        let retired: Vec<&str> = RETIRED_MOVEMENT_CELLS.iter().map(|&i| names[i]).collect();
        assert_eq!(
            retired,
            [
                "gate_rays",
                "orbit_refusals",
                "terrain_transfers",
                "blue_shove_e_pair",
                "red_shove_e_pair"
            ]
        );
        let line = current.csv_line();
        let mut cells: Vec<String> = line.split(',').map(str::to_owned).collect();
        for (index, cell) in cells.iter().skip(CHECKED_COLUMNS).enumerate() {
            assert_eq!(
                cell.is_empty(),
                RETIRED_MOVEMENT_CELLS.contains(&index),
                "movement cell {index}: `{cell}`"
            );
        }
        for &index in &RETIRED_MOVEMENT_CELLS {
            cells[CHECKED_COLUMNS + index] = "7".to_owned();
        }
        assert_eq!(MatrixRow::from_csv_line(&cells.join(","))?, current);
        Ok(())
    }

    /// Plan `2026-11-27-gated-movement` Amendment 3: a table written by `WP0a`'s meter (13
    /// movement columns) still parses; its first-contact split and repaired H-2 read as zero.
    #[test]
    fn a_row_written_before_amendment_3_reads_with_its_columns_zero() -> Result<(), String> {
        let current = row("a_b", 5, 2, Some(SimScalar::from_i32(45)));
        let line = current.csv_line();
        let old_line = line
            .split(',')
            .take(CHECKED_COLUMNS + WP0A_MOVEMENT_COLUMNS)
            .collect::<Vec<_>>()
            .join(",");
        let old = MatrixRow::from_csv_line(&old_line)?;
        let (Some(old_movement), Some(movement)) = (old.movement, current.movement) else {
            return Err("both rows carry movement columns".to_owned());
        };
        assert_eq!(
            old_movement.sides[0].held_moved_ticks,
            movement.sides[0].held_moved_ticks
        );
        assert_eq!(old_movement.sides[0].held_moved_clean_ticks, 0);
        assert!(CSV_HEADER.starts_with(WP0A_CSV_HEADER));
        let table = format!("{WP0A_CSV_HEADER}\n{old_line}\n");
        let rows = parse_matrix_csv(Path::new("m.csv"), &table).map_err(|e| e.to_string())?;
        assert_eq!(rows.len(), 1);
        Ok(())
    }

    #[test]
    fn malformed_lines_and_headers_are_errors() {
        assert!(MatrixRow::from_csv_line("a,1,true,5,1,0,,,true,1,,").is_err());
        assert!(MatrixRow::from_csv_line("a,1,true,5,1,0,,,true,1,x,0").is_err());
        assert!(MatrixRow::from_csv_line("a,1,true,5,1,0,,").is_err());
        assert!(MatrixRow::from_csv_line("a,x,true,5,1,0,,,true").is_err());
        assert!(MatrixRow::from_csv_line("a,1,yes,5,1,0,,,true").is_err());
        assert!(MatrixRow::from_csv_line("a,1,true,5,1,0,4.x,,true").is_err());
        let path = Path::new("m.csv");
        assert!(matches!(
            parse_matrix_csv(path, "battle,seed\n"),
            Err(RunError::Csv { line: 1, .. })
        ));
        assert!(matches!(
            parse_matrix_csv(path, &format!("{CSV_HEADER}\na,1\n")),
            Err(RunError::Csv { line: 2, .. })
        ));
    }

    #[test]
    fn a_comparison_names_every_battle_with_a_changed_or_missing_row() {
        let before = vec![
            row("same", 1, 2, None),
            row("hull", 1, 2, Some(SimScalar::from_i32(10))),
            row("seeds", 1, 2, None),
            row("gone", 1, 2, None),
        ];
        let after = vec![
            row("same", 1, 2, None),
            row("hull", 1, 2, Some(SimScalar::from_i32(11))),
            row("seeds", 1, 2, None),
            row("seeds", 2, 2, None),
            row("new", 1, 2, None),
        ];
        let comparison = Comparison::new(PathBuf::from("m.csv"), before.clone(), &after);
        assert_eq!(comparison.moved, ["hull", "seeds", "new", "gone"]);
        let unchanged = Comparison::new(PathBuf::from("m.csv"), before.clone(), &before);
        assert_eq!(unchanged.moved, Vec::<String>::new());
    }

    #[test]
    fn battle_figures_count_wins_and_average_only_living_leads() {
        let mut rows = vec![
            row("b", 1, 2, Some(SimScalar::from_i32(10))),
            row("b", 2, 1, Some(SimScalar::from_i32(20))),
            row("b", 3, 0, None),
        ];
        rows[2].outcome.red = 1;
        rows[2].expectation_met = false;
        let stats = BattleStats::of(&rows, "b");
        assert_eq!(
            (
                stats.seeds,
                stats.blue_wins,
                stats.red_wins,
                stats.unresolved
            ),
            (3, 2, 1, 0)
        );
        assert!((stats.survivors[0] - 1.0).abs() < 1e-9);
        assert!((stats.lead_hull[0].0 - 15.0).abs() < 1e-9);
        assert_eq!(stats.lead_hull[0].1, 2);
        assert_eq!((stats.failures_of_record, stats.failures), (0, 1));
        assert_eq!(stats.hull_cell(1), "—");
    }
}
