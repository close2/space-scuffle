//! Classifying the matrix battles whose claim breaks when the asset arm changes.
//!
//! # Responsibility
//! [`classify`] reads two whole-matrix runs of the same fixture, a reference arm (the compared
//! `matrix.csv`) and the arm just played, and gives every battle whose expectation breaks in the
//! played arm on a seed of record one [`Restatement`]: its class ([`Class`]), the winners and
//! survivors of both arms on the seeds of record, and the restated range the played arm would
//! record (the minimum to the maximum of its seeds of record, Q0162: never the extra seeds). It
//! also reports each arm's winner share over every seed the tables hold. [`restate_csv`] and
//! [`restate_markdown`] write the result.
//!
//! # How it fits
//! Plan `2026-12-20-cleanroom-movement` Amendment 24 (c): before the default pipeline switches
//! from `Horizon` to `Cleanroom`, the matrix runs in both asset arms (`matchup_trace --all-battles
//! --compare <arm H matrix.csv> --restate`) and each broken claim is classified:
//! - **F1, range**: the same winner as the reference on every seed of record, survivors (or a lead
//!   unit's hull or fate) outside the recorded range. The range is restated; the claim stands.
//! - **F2, winner flip**: the winner differs from the reference on at least one seed of record.
//! - **F3, time-out**: the played arm reaches the tick limit with both sides alive on a seed of
//!   record where the reference finished.
//!
//! F2 and F3 need a trace (`matchup_trace --battle <b> --seeds 16 --reversals --first-difference
//! <arm H>`) and a reader's verdict, movement or broken (S-C11); the classification only names
//! them. The tool decides nothing about behaviour.
//!
//! # Invariants
//! - Only the fixture's seeds of record decide a class and a range; extra seeds feed the winner
//!   share alone.
//! - A battle is listed when its claim breaks on a seed of record of the played arm; a battle that
//!   held in the played arm but broke in the reference is listed as [`Class::Mended`].
//! - The class order is F3 before F2 before F1: a time-out is reported as such even when it also
//!   changes the winner.

use super::matrix::MatrixRow;
use crate::matchup::{Battle, Matrix};
use sim_types::SimScalar;
use std::collections::BTreeMap;
use std::fmt::Write as _;

/// An inclusive hull range in hit points, when one is restated.
pub type HullRange = Option<(f32, f32)>;

/// Runs per winner over a set of seeds.
pub type Share = BTreeMap<Winner, usize>;

/// Who won one run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Winner {
    /// Only blue has units left.
    Blue,
    /// Only red has units left.
    Red,
    /// Both sides have units left at the tick limit.
    TimeOut,
    /// Neither side has units left.
    Mutual,
}

impl Winner {
    /// The winner of `row`. Both sides alive means the run reached its tick limit
    /// ([`crate::matchup::BattleRun::is_finished`]).
    #[must_use]
    pub const fn of(row: &MatrixRow) -> Self {
        match (row.outcome.blue > 0, row.outcome.red > 0) {
            (true, false) => Self::Blue,
            (false, true) => Self::Red,
            (false, false) => Self::Mutual,
            // A battle stops before its limit only once a side is gone, so both sides alive is a
            // run that reached the limit.
            (true, true) => Self::TimeOut,
        }
    }

    /// The short label used in the tables.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Blue => "blue",
            Self::Red => "red",
            Self::TimeOut => "time-out",
            Self::Mutual => "mutual",
        }
    }
}

/// The class of a battle whose claim breaks in the played arm.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Class {
    /// A time-out on a seed of record where the reference finished.
    F3,
    /// A different winner on at least one seed of record.
    F2,
    /// The same winners, survivors or lead-unit figures outside the recorded range.
    F1,
    /// The claim holds in the played arm on every seed of record and broke in the reference.
    Mended,
}

impl Class {
    /// The label used in the tables.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::F3 => "F3",
            Self::F2 => "F2",
            Self::F1 => "F1",
            Self::Mended => "mended",
        }
    }
}

/// One classified battle.
#[derive(Debug, Clone, PartialEq)]
pub struct Restatement {
    /// The battle's name.
    pub battle: String,
    /// Its class.
    pub class: Class,
    /// The battle's known bug marker, if any.
    pub known_bug: Option<String>,
    /// The seeds of record whose claim breaks in the played arm, in fixture order.
    pub broken_seeds: Vec<u64>,
    /// Per seed of record: the reference's winner and survivors (blue, red), then the played
    /// arm's; `None` for a side missing from its table.
    pub seeds: Vec<SeedPair>,
    /// The restated survivor ranges (blue, red) from the played arm's seeds of record.
    pub range: ((usize, usize), (usize, usize)),
    /// The restated lead hull ranges (blue, red), hit points, when the battle records one and a
    /// lead unit lived on some seed of record; `None` otherwise.
    pub lead_hp: (HullRange, HullRange),
    /// Each arm's winner share over every seed its table holds: (reference, played), each a map
    /// from winner to runs.
    pub shares: (Share, Share),
}

/// One seed of record in both arms.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SeedPair {
    /// The world seed.
    pub seed: u64,
    /// The reference's winner and survivors (blue, red), if its table has the seed.
    pub reference: Option<(Winner, usize, usize)>,
    /// The played arm's winner and survivors (blue, red), if its table has the seed.
    pub played: Option<(Winner, usize, usize)>,
}

/// The rows of `battle` in `rows`, by seed.
fn rows_of<'a>(rows: &'a [MatrixRow], battle: &str) -> BTreeMap<u64, &'a MatrixRow> {
    rows.iter()
        .filter(|row| row.battle == battle)
        .map(|row| (row.seed, row))
        .collect()
}

/// The winner share over every row of `rows`.
fn share(rows: &BTreeMap<u64, &MatrixRow>) -> Share {
    let mut share = BTreeMap::new();
    for row in rows.values() {
        *share.entry(Winner::of(row)).or_insert(0) += 1;
    }
    share
}

/// The minimum and maximum of `values`; `None` when empty.
fn span<T: PartialOrd + Copy>(values: impl IntoIterator<Item = T>) -> Option<(T, T)> {
    values.into_iter().fold(None, |acc, v| match acc {
        None => Some((v, v)),
        Some((low, high)) => Some((
            if v < low { v } else { low },
            if v > high { v } else { high },
        )),
    })
}

/// Classifies `battle` from its rows of record in both arms; `None` when it needs no
/// restatement (held in both arms on every seed of record).
fn classify_battle(
    battle: &Battle,
    seeds_of_record: &[u64],
    reference: &BTreeMap<u64, &MatrixRow>,
    played: &BTreeMap<u64, &MatrixRow>,
) -> Option<Restatement> {
    let pick = |row: Option<&&MatrixRow>| {
        row.map(|row| (Winner::of(row), row.outcome.blue, row.outcome.red))
    };
    let seeds: Vec<SeedPair> = seeds_of_record
        .iter()
        .map(|&seed| SeedPair {
            seed,
            reference: pick(reference.get(&seed)),
            played: pick(played.get(&seed)),
        })
        .collect();
    let broken_seeds: Vec<u64> = seeds_of_record
        .iter()
        .copied()
        .filter(|seed| played.get(seed).is_some_and(|row| !row.expectation_met))
        .collect();
    let reference_broke = seeds_of_record
        .iter()
        .any(|seed| reference.get(seed).is_some_and(|row| !row.expectation_met));
    let class = if broken_seeds.is_empty() {
        if !reference_broke {
            return None;
        }
        Class::Mended
    } else if seeds.iter().any(|pair| {
        matches!(pair.played, Some((Winner::TimeOut, ..)))
            && pair
                .reference
                .is_some_and(|(winner, ..)| winner != Winner::TimeOut)
    }) {
        Class::F3
    } else if seeds
        .iter()
        .any(|pair| matches!((pair.reference, pair.played), (Some(r), Some(p)) if r.0 != p.0))
    {
        Class::F2
    } else {
        Class::F1
    };
    let record: Vec<&MatrixRow> = seeds_of_record
        .iter()
        .filter_map(|seed| played.get(seed).copied())
        .collect();
    let survivors = |side: fn(&MatrixRow) -> usize| span(record.iter().map(|row| side(row)));
    let hull = |recorded: Option<(f32, f32)>, side: fn(&MatrixRow) -> Option<f32>| {
        recorded.and_then(|_| span(record.iter().filter_map(|row| side(row))))
    };
    Some(Restatement {
        battle: battle.name.clone(),
        class,
        known_bug: battle.known_bug.clone(),
        broken_seeds,
        seeds,
        range: (
            survivors(|row| row.outcome.blue).unwrap_or((0, 0)),
            survivors(|row| row.outcome.red).unwrap_or((0, 0)),
        ),
        lead_hp: (
            hull(battle.expect.blue_lead_hp, |row| {
                row.outcome.blue_lead_hull.map(SimScalar::to_f32)
            }),
            hull(battle.expect.red_lead_hp, |row| {
                row.outcome.red_lead_hull.map(SimScalar::to_f32)
            }),
        ),
        shares: (share(reference), share(played)),
    })
}

/// Every battle of `matrix` whose claim breaks in `played` on a seed of record (or that held in
/// `played` and broke in `reference`), classified against `reference`, in fixture order.
#[must_use]
pub fn classify(
    matrix: &Matrix,
    reference: &[MatrixRow],
    played: &[MatrixRow],
) -> Vec<Restatement> {
    matrix
        .battles
        .iter()
        .filter_map(|battle| {
            classify_battle(
                battle,
                &matrix.seeds,
                &rows_of(reference, &battle.name),
                &rows_of(played, &battle.name),
            )
        })
        .collect()
}

/// A winner and survivors as one table cell, `-` when absent.
fn result_cell(result: Option<(Winner, usize, usize)>) -> String {
    result.map_or_else(
        || "-".to_owned(),
        |(winner, blue, red)| format!("{} {blue}:{red}", winner.label()),
    )
}

/// A winner share as `blue 18 / red 2`.
fn share_cell(share: &Share) -> String {
    share
        .iter()
        .map(|(winner, runs)| format!("{} {runs}", winner.label()))
        .collect::<Vec<_>>()
        .join(" / ")
}

/// A hull range as `low..high`, empty when absent.
fn hull_cell(range: Option<(f32, f32)>) -> String {
    range.map_or_else(String::new, |(low, high)| format!("{low:.2}..{high:.2}"))
}

/// The header of `restate.csv`.
pub const RESTATE_CSV_HEADER: &str = "battle,class,known_bug,broken_seeds,reference,played,\
blue_range,red_range,blue_lead_hp,red_lead_hp,reference_share,played_share";

/// `restatements` as CSV, header first; list cells are joined with `;`.
#[must_use]
pub fn restate_csv(restatements: &[Restatement]) -> String {
    let mut text = format!("{RESTATE_CSV_HEADER}\n");
    for r in restatements {
        let join = |cells: Vec<String>| cells.join(";");
        let _ = writeln!(
            text,
            "{},{},{},{},{},{},{}..{},{}..{},{},{},{},{}",
            r.battle,
            r.class.label(),
            r.known_bug.as_deref().unwrap_or(""),
            join(r.broken_seeds.iter().map(u64::to_string).collect()),
            join(r.seeds.iter().map(|p| result_cell(p.reference)).collect()),
            join(r.seeds.iter().map(|p| result_cell(p.played)).collect()),
            r.range.0 .0,
            r.range.0 .1,
            r.range.1 .0,
            r.range.1 .1,
            hull_cell(r.lead_hp.0),
            hull_cell(r.lead_hp.1),
            share_cell(&r.shares.0),
            share_cell(&r.shares.1),
        );
    }
    text
}

/// `restatements` as Markdown: one table, then the battles that need a trace (F2, F3).
#[must_use]
pub fn restate_markdown(restatements: &[Restatement], reference: &str, played: &str) -> String {
    let mut text = format!(
        "# Matrix restatement\n\nReference arm: {reference}. Played arm: {played}. Classes of plan \
         `2026-12-20-cleanroom-movement` Amendment 24 (c); ranges from the seeds of record only.\n\n\
         | Battle | Class | Known bug | Broken seeds | Reference (seeds of record) | Played | \
         Restated blue | Restated red | Lead hull blue / red | Share reference → played |\n\
         |---|---|---|---|---|---|---|---|---|---|\n"
    );
    for r in restatements {
        let seeds = |pick: fn(&SeedPair) -> Option<(Winner, usize, usize)>| {
            r.seeds
                .iter()
                .map(|p| result_cell(pick(p)))
                .collect::<Vec<_>>()
                .join(", ")
        };
        let _ = writeln!(
            text,
            "| {} | {} | {} | {} | {} | {} | {}..{} | {}..{} | {} / {} | {} → {} |",
            r.battle,
            r.class.label(),
            r.known_bug.as_deref().unwrap_or("—"),
            r.broken_seeds
                .iter()
                .map(u64::to_string)
                .collect::<Vec<_>>()
                .join(", "),
            seeds(|p| p.reference),
            seeds(|p| p.played),
            r.range.0 .0,
            r.range.0 .1,
            r.range.1 .0,
            r.range.1 .1,
            hull_cell(r.lead_hp.0),
            hull_cell(r.lead_hp.1),
            share_cell(&r.shares.0),
            share_cell(&r.shares.1),
        );
    }
    let traced: Vec<&str> = restatements
        .iter()
        .filter(|r| matches!(r.class, Class::F2 | Class::F3))
        .map(|r| r.battle.as_str())
        .collect();
    let _ = write!(
        text,
        "\nBattles to trace (F2, F3): {}.\n",
        if traced.is_empty() {
            "none".to_owned()
        } else {
            traced.join(", ")
        }
    );
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::matchup::Outcome;

    const MATRIX: &str = r#"(
        seeds: [10, 11],
        spawn_jitter: 0.5,
        battles: [
            (name: "a", claim: "c", map_cells: 32, ticks: 100,
             blue: (squads: [], order: HoldPosition), red: (squads: [], order: HoldPosition),
             expect: (blue: (3, 5), red: (0, 0))),
            (name: "b", claim: "c", map_cells: 32, ticks: 100,
             blue: (squads: [], order: HoldPosition), red: (squads: [], order: HoldPosition),
             expect: (blue: (3, 5), red: (0, 0), blue_lead_hp: Some((10.0, 20.0)))),
            (name: "c", claim: "c", map_cells: 32, ticks: 100,
             blue: (squads: [], order: HoldPosition), red: (squads: [], order: HoldPosition),
             expect: (blue: (3, 5), red: (0, 0)), known_bug: Some("B-1")),
            (name: "d", claim: "c", map_cells: 32, ticks: 100,
             blue: (squads: [], order: HoldPosition), red: (squads: [], order: HoldPosition),
             expect: (blue: (3, 5), red: (0, 0))),
        ],
    )"#;

    fn row(battle: &str, seed: u64, end: u32, blue: usize, red: usize, met: bool) -> MatrixRow {
        MatrixRow {
            battle: battle.into(),
            seed,
            of_record: seed >= 10,
            end_tick: end,
            outcome: Outcome {
                blue,
                red,
                blue_lead_hull: (blue > 0).then(|| SimScalar::from_num(12 + blue)),
                red_lead_hull: None,
            },
            expectation_met: met,
            blocking: None,
            reversal_split: false,
            checks: None,
            movement: None,
            classes: None,
        }
    }

    /// The matrix, the reference rows and the played rows of the tests.
    type Fixture = (Matrix, Vec<MatrixRow>, Vec<MatrixRow>);

    fn fixture() -> Result<Fixture, Box<dyn std::error::Error>> {
        let matrix = Matrix::from_ron_str(MATRIX)?;
        let reference = vec![
            row("a", 10, 50, 4, 0, true),
            row("a", 11, 50, 4, 0, true),
            row("a", 1, 50, 4, 0, true),
            row("b", 10, 50, 4, 0, true),
            row("b", 11, 50, 4, 0, true),
            row("c", 10, 50, 4, 0, true),
            row("c", 11, 50, 4, 0, true),
            row("d", 10, 50, 2, 0, false),
            row("d", 11, 50, 4, 0, true),
        ];
        let played = vec![
            // a: survivors 2 and 6, same winner: F1, range 2..6.
            row("a", 10, 60, 2, 0, false),
            row("a", 11, 60, 6, 0, false),
            row("a", 1, 60, 0, 3, false),
            // b: red wins seed 11 (F2), and a time-out does not occur.
            row("b", 10, 60, 4, 0, true),
            row("b", 11, 70, 0, 2, false),
            // c: a time-out where the reference finished (F3), though also a winner change.
            row("c", 10, 100, 1, 1, false),
            row("c", 11, 60, 4, 0, true),
            // d: holds now, broke before: mended.
            row("d", 10, 50, 4, 0, true),
            row("d", 11, 50, 4, 0, true),
        ];
        Ok((matrix, reference, played))
    }

    #[test]
    fn each_class_is_found_from_the_seeds_of_record() -> Result<(), Box<dyn std::error::Error>> {
        let (matrix, reference, played) = fixture()?;
        let found = classify(&matrix, &reference, &played);
        let classes: Vec<(&str, Class)> =
            found.iter().map(|r| (r.battle.as_str(), r.class)).collect();
        assert_eq!(
            classes,
            vec![
                ("a", Class::F1),
                ("b", Class::F2),
                ("c", Class::F3),
                ("d", Class::Mended)
            ]
        );
        // The range comes from the seeds of record only: seed 1's red win is not in it.
        assert_eq!(found[0].range, ((2, 6), (0, 0)));
        assert_eq!(found[0].broken_seeds, vec![10, 11]);
        // ...but the share counts every seed.
        assert_eq!(found[0].shares.1.get(&Winner::Red), Some(&1));
        assert_eq!(found[0].shares.0.get(&Winner::Blue), Some(&3));
        // A lead hull range is restated only where the battle records one.
        assert_eq!(found[0].lead_hp, (None, None));
        assert_eq!(found[1].lead_hp, (Some((16.0, 16.0)), None));
        assert_eq!(found[2].known_bug.as_deref(), Some("B-1"));
        Ok(())
    }

    #[test]
    fn the_reports_name_every_class_and_the_battles_to_trace(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let (matrix, reference, played) = fixture()?;
        let found = classify(&matrix, &reference, &played);
        let csv = restate_csv(&found);
        let mut lines = csv.lines();
        assert_eq!(lines.next(), Some(RESTATE_CSV_HEADER));
        assert_eq!(
            lines.next(),
            Some(
                "a,F1,,10;11,blue 4:0;blue 4:0,blue 2:0;blue 6:0,2..6,0..0,,,blue 3,blue 2 / red 1"
            )
        );
        assert_eq!(csv.lines().count(), 5);
        let text = restate_markdown(&found, "H", "C");
        assert!(text.contains("Battles to trace (F2, F3): b, c."));
        assert!(text.contains("| c | F3 | B-1 | 10 |"));
        assert!(restate_markdown(&[], "H", "C").contains("(F2, F3): none."));
        Ok(())
    }

    #[test]
    fn identical_arms_need_no_restatement() -> Result<(), Box<dyn std::error::Error>> {
        let (matrix, reference, _) = fixture()?;
        let healthy: Vec<MatrixRow> = reference
            .iter()
            .filter(|row| row.expectation_met)
            .cloned()
            .collect();
        assert_eq!(classify(&matrix, &healthy, &healthy), Vec::new());
        Ok(())
    }
}
