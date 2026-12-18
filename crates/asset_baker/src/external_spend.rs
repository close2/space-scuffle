//! Paid generations that a tool outside `asset_baker` started on this project's billing,
//! recorded in the ledger from that tool's own spend log so that the total budget of
//! `assets/media/veo_budget.ron` counts them (`asset_baker record-external-spend`).
//!
//! # Responsibility
//! [`parse_spend_log`] reads a spend log: a Markdown file whose one table has the columns of
//! [`SPEND_LOG_COLUMNS`], one row per started request (outcome [`STARTED_OUTCOME`], its cost in
//! cents) and further rows that update a started request's outcome at no cost, with a running
//! total in every row. [`record_external_spend`] checks every start against the budget's price
//! of its model and appends one `external_paid_start` line per start the ledger does not yet
//! hold. The media repository's `raw/videos_g3/api_spend.md`, written by its
//! `flow/omni_api.py` driver of the Vertex AI Interactions API, is such a log.
//!
//! # How it fits
//! `generate-veo`, `effect-image`, `effect-veo` and `mode-veo` write their own paid starts
//! before they send them; a driver outside this pipeline cannot, so its spend reaches the
//! ledger afterwards through this module. [`crate::budget::BudgetConfig::spent_cents`] then
//! counts each line at its model's price ([`crate::ledger::LedgerHistory::paid_start_models`]),
//! so the next paid run of this pipeline sees the whole spend. The clips such a driver made
//! are handed in separately (`import-handin`), as any outside clip.
//!
//! # Invariants
//! - Free and offline: it reads two local files and appends to the ledger; no credential is
//!   read and no network request is made.
//! - All or nothing: every row is checked before the first line is written, and a refusal
//!   writes nothing.
//! - A start's cost in the log must equal its model's price in the budget: a log that charged
//!   another amount, or names a model the budget does not price, is refused rather than
//!   recorded at a price it did not state.
//! - Idempotent: a start the ledger already records with the same stem, model and cost is
//!   skipped, so the command can be run again when the log grows; one recorded differently is
//!   refused. Existing ledger lines are never edited.
//! - The log is read only from inside the checkout: its path is relative and has only normal
//!   components.

use crate::budget::{BudgetConfig, BudgetError};
use crate::ledger::{sha256_hex, Ledger, LedgerError, LedgerEvent, LedgerRecord};
use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

/// The header cells of a spend log's table, in order.
pub const SPEND_LOG_COLUMNS: [&str; 7] = [
    "time (UTC)",
    "stem",
    "model",
    "interaction id",
    "outcome",
    "cents",
    "running total (cents)",
];

/// The outcome cell of a row that records a started (paid) request.
pub const STARTED_OUTCOME: &str = "started";

/// Failures to read a spend log or to record it.
#[derive(Debug, thiserror::Error)]
pub enum ExternalSpendError {
    /// The spend log path is absolute or leaves the checkout.
    #[error("the spend log path '{path}' must be relative to the checkout and stay inside it")]
    LogPathOutside {
        /// The path given.
        path: PathBuf,
    },
    /// The spend log could not be read.
    #[error("cannot read the spend log '{path}': {source}")]
    Io {
        /// The spend log.
        path: PathBuf,
        /// Underlying I/O error.
        #[source]
        source: std::io::Error,
    },
    /// The spend log has no table with the expected header.
    #[error(
        "the spend log has no table whose header is '| {} |'",
        SPEND_LOG_COLUMNS.join(" | ")
    )]
    NoTable,
    /// A row of the table is malformed or inconsistent.
    #[error("spend log line {line}: {reason}")]
    Row {
        /// One-based line number in the spend log.
        line: usize,
        /// What is wrong.
        reason: String,
    },
    /// A start's cost in the log differs from its model's price in the budget.
    #[error("spend log line {line}: the start '{service_request_id}' of {model} cost {logged} cents in the log, but {model} costs {priced} cents in veo_budget.ron; nothing was recorded")]
    PriceMismatch {
        /// One-based line number in the spend log.
        line: usize,
        /// The service's request id.
        service_request_id: String,
        /// The model.
        model: String,
        /// The cost the log states.
        logged: u64,
        /// The budget's price.
        priced: u64,
    },
    /// The ledger already records the start with another stem, model or cost.
    #[error("the ledger already records the outside start '{service_request_id}' as {recorded}, but spend log line {line} says {logged}; nothing was recorded")]
    ConflictingRecord {
        /// The service's request id.
        service_request_id: String,
        /// One-based line number in the spend log.
        line: usize,
        /// What the log says.
        logged: Box<StartTerms>,
        /// What the ledger records.
        recorded: Box<StartTerms>,
    },
    /// The driver or agent named on the command line is empty.
    #[error("the {field} of an outside paid start must not be empty")]
    EmptyField {
        /// `driver` or `agent`.
        field: &'static str,
    },
    /// A start names a model the budget does not price.
    #[error(transparent)]
    Budget(#[from] BudgetError),
    /// The ledger could not be written.
    #[error(transparent)]
    Ledger(#[from] LedgerError),
}

/// The terms of one paid start that must agree between a spend log and the ledger.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartTerms {
    /// The clip stem the request was for.
    pub stem: String,
    /// Model identifier.
    pub model: String,
    /// The start's cost in US cents.
    pub cents: u64,
}

impl std::fmt::Display for StartTerms {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "stem '{}', model '{}', {} cents",
            self.stem, self.model, self.cents
        )
    }
}

/// One started request of a spend log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpendLogStart {
    /// One-based line of the row that records the start.
    pub line: usize,
    /// When the request was sent (UTC, `YYYY-MM-DDThh:mm:ssZ`).
    pub started_utc: String,
    /// The clip stem the request was for.
    pub stem: String,
    /// Model identifier.
    pub model: String,
    /// The service's request id (the interaction id).
    pub service_request_id: String,
    /// The start's cost in US cents.
    pub cents: u64,
    /// The last outcome the log records for the request ([`STARTED_OUTCOME`] if none).
    pub outcome: String,
}

/// What a spend log records.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpendLog {
    /// Every started request, in log order.
    pub starts: Vec<SpendLogStart>,
    /// The log's final running total in US cents, which equals the sum of the starts' costs.
    pub total_cents: u64,
}

/// Splits a Markdown table row into its trimmed cells, or `None` if `line` is not a row.
fn table_cells(line: &str) -> Option<Vec<&str>> {
    let inner = line.trim().strip_prefix('|')?.strip_suffix('|')?;
    Some(inner.split('|').map(str::trim).collect())
}

/// Whether `cells` is a Markdown header separator row (`|---|---|`).
fn is_separator(cells: &[&str]) -> bool {
    cells.iter().all(|cell| {
        let dashes = cell.trim_matches(':');
        !dashes.is_empty() && dashes.bytes().all(|byte| byte == b'-')
    })
}

/// Whether `text` is a UTC time `YYYY-MM-DDThh:mm:ssZ`.
fn is_utc_time(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.len() == 20
        && bytes.iter().enumerate().all(|(index, byte)| match index {
            4 | 7 => *byte == b'-',
            10 => *byte == b'T',
            13 | 16 => *byte == b':',
            19 => *byte == b'Z',
            _ => byte.is_ascii_digit(),
        })
}

/// Whether `text` is a non-empty id of `[A-Za-z0-9_-]`.
fn is_stem(text: &str) -> bool {
    !text.is_empty()
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
}

/// Whether `text` is non-empty and has no whitespace.
fn is_token(text: &str) -> bool {
    !text.is_empty() && !text.contains(char::is_whitespace)
}

/// One data row of the table, its cells checked for form.
struct Row<'a> {
    time: &'a str,
    stem: &'a str,
    model: &'a str,
    id: &'a str,
    outcome: &'a str,
    cents: u64,
    running: u64,
}

/// Checks the form of one data row's cells.
fn parse_row<'a>(line: usize, cells: &[&'a str]) -> Result<Row<'a>, ExternalSpendError> {
    let row_error = |reason: String| ExternalSpendError::Row { line, reason };
    let [time, stem, model, id, outcome, cents, running] = cells else {
        return Err(row_error(format!(
            "a row has {} cells, the header {}",
            cells.len(),
            SPEND_LOG_COLUMNS.len()
        )));
    };
    let number = |cell: &str, column: &str| {
        cell.parse::<u64>()
            .map_err(|_| row_error(format!("{column} '{cell}' is not a whole number of cents")))
    };
    if !is_utc_time(time) {
        return Err(row_error(format!(
            "time '{time}' is not YYYY-MM-DDThh:mm:ssZ"
        )));
    }
    if !is_stem(stem) {
        return Err(row_error(format!(
            "stem '{stem}' is not an id of [A-Za-z0-9_-]"
        )));
    }
    if !is_token(model) || !is_token(id) {
        return Err(row_error(
            "model and interaction id must be non-empty and have no spaces".to_string(),
        ));
    }
    if outcome.is_empty() {
        return Err(row_error("the outcome is empty".to_string()));
    }
    Ok(Row {
        time,
        stem,
        model,
        id,
        outcome,
        cents: number(cents, "cents")?,
        running: number(running, "running total")?,
    })
}

/// Reads a spend log (see the module docs for its form).
///
/// # Errors
/// [`ExternalSpendError::NoTable`] if no table has the header of [`SPEND_LOG_COLUMNS`], and
/// [`ExternalSpendError::Row`] for the first row that is malformed or inconsistent: a cell of
/// the wrong form, a running total that is not the previous one plus the row's cents, a start
/// that costs nothing, a second start of the same request, an update that charges or names a
/// request that has not started (or names it with another stem or model), or a table row after
/// the table ended.
pub fn parse_spend_log(text: &str) -> Result<SpendLog, ExternalSpendError> {
    let mut lines = text
        .lines()
        .enumerate()
        .map(|(index, line)| (index + 1, line));
    let header = lines
        .by_ref()
        .find(|(_, line)| table_cells(line).is_some_and(|cells| cells == SPEND_LOG_COLUMNS));
    let Some((header_line, _)) = header else {
        return Err(ExternalSpendError::NoTable);
    };
    match lines.next() {
        Some((_, line)) if table_cells(line).is_some_and(|cells| is_separator(&cells)) => {}
        _ => {
            return Err(ExternalSpendError::Row {
                line: header_line + 1,
                reason: "the header is not followed by a separator row".to_string(),
            })
        }
    }
    let mut log = SpendLog {
        starts: Vec::new(),
        total_cents: 0,
    };
    let mut by_id: BTreeMap<String, usize> = BTreeMap::new();
    let mut ended = false;
    for (line, text) in lines {
        let Some(cells) = table_cells(text) else {
            ended = true;
            continue;
        };
        if ended {
            return Err(ExternalSpendError::Row {
                line,
                reason: "a table row after the spend table ended".to_string(),
            });
        }
        let row = parse_row(line, &cells)?;
        apply_row(&mut log, &mut by_id, line, &row)?;
    }
    Ok(log)
}

/// Folds one checked row into the log.
fn apply_row(
    log: &mut SpendLog,
    by_id: &mut BTreeMap<String, usize>,
    line: usize,
    row: &Row<'_>,
) -> Result<(), ExternalSpendError> {
    let row_error = |reason: String| ExternalSpendError::Row { line, reason };
    let expected = log.total_cents.saturating_add(row.cents);
    if row.running != expected {
        return Err(row_error(format!(
            "the running total is {} cents, but the rows so far add up to {expected}",
            row.running
        )));
    }
    log.total_cents = expected;
    if row.outcome == STARTED_OUTCOME {
        if row.cents == 0 {
            return Err(row_error(format!(
                "the start '{}' costs nothing; every start is paid",
                row.id
            )));
        }
        if let Some(first) = by_id.get(row.id) {
            let first_line = log.starts[*first].line;
            return Err(row_error(format!(
                "'{}' started already on line {first_line}",
                row.id
            )));
        }
        by_id.insert(row.id.to_string(), log.starts.len());
        log.starts.push(SpendLogStart {
            line,
            started_utc: row.time.to_string(),
            stem: row.stem.to_string(),
            model: row.model.to_string(),
            service_request_id: row.id.to_string(),
            cents: row.cents,
            outcome: STARTED_OUTCOME.to_string(),
        });
        return Ok(());
    }
    if row.cents != 0 {
        return Err(row_error(format!(
            "an update ('{}') charges {} cents; only a start may cost",
            row.outcome, row.cents
        )));
    }
    let start = by_id
        .get(row.id)
        .and_then(|index| log.starts.get_mut(*index))
        .ok_or_else(|| row_error(format!("an update of '{}', which has not started", row.id)))?;
    if start.stem != row.stem || start.model != row.model {
        return Err(row_error(format!(
            "an update of '{}' names {} on {}, but it started for {} on {}",
            row.id, row.stem, row.model, start.stem, start.model
        )));
    }
    start.outcome = row.outcome.to_string();
    Ok(())
}

/// What [`record_external_spend`] records.
#[derive(Debug, Clone, Copy)]
pub struct ExternalSpendRequest<'a> {
    /// The root of the checkout the spend log is in.
    pub checkout: &'a Path,
    /// The spend log, relative to the checkout (e.g. `raw/videos_g3/api_spend.md`).
    pub spend_log: &'a Path,
    /// The outside tool that sent the requests (e.g. `flow/omni_api.py`).
    pub driver: &'a str,
    /// Who ran it.
    pub agent: &'a str,
}

/// What [`record_external_spend`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExternalSpendReport {
    /// Starts the log records.
    pub starts_in_log: usize,
    /// Starts recorded by this call.
    pub recorded: usize,
    /// Starts the ledger already held, skipped.
    pub already_recorded: usize,
    /// The cost of the starts recorded by this call, in US cents.
    pub recorded_cents: u64,
    /// SHA-256 of the spend log as read.
    pub spend_log_sha256: String,
}

/// The stem, model and cost of every outside paid start `records` hold, by service request id.
fn recorded_starts(records: &[LedgerRecord]) -> BTreeMap<&str, (&str, &str, u64)> {
    records
        .iter()
        .filter_map(|record| match &record.event {
            LedgerEvent::ExternalPaidStart {
                service_request_id,
                stem,
                model,
                cost_usd_cents,
                ..
            } => Some((
                service_request_id.as_str(),
                (stem.as_str(), model.as_str(), *cost_usd_cents),
            )),
            _ => None,
        })
        .collect()
}

/// Reads the spend log of `request` from inside its checkout, with its SHA-256.
fn read_spend_log(
    request: &ExternalSpendRequest<'_>,
) -> Result<(String, String), ExternalSpendError> {
    let inside = request.spend_log.components().count() > 0
        && request
            .spend_log
            .components()
            .all(|component| matches!(component, Component::Normal(_)));
    if !inside {
        return Err(ExternalSpendError::LogPathOutside {
            path: request.spend_log.to_path_buf(),
        });
    }
    let path = request.checkout.join(request.spend_log);
    let bytes = std::fs::read(&path).map_err(|source| ExternalSpendError::Io {
        path: path.clone(),
        source,
    })?;
    let sha256 = sha256_hex(&bytes);
    let text = String::from_utf8(bytes).map_err(|error| ExternalSpendError::Io {
        path,
        source: std::io::Error::new(std::io::ErrorKind::InvalidData, error),
    })?;
    Ok((text, sha256))
}

/// Records every start of a spend log that `records` (the ledger as read) do not yet hold, as
/// one `external_paid_start` line each, appended to `ledger`.
///
/// # Errors
/// [`ExternalSpendError::EmptyField`], [`ExternalSpendError::LogPathOutside`] or
/// [`ExternalSpendError::Io`] before anything is read; the errors of [`parse_spend_log`];
/// [`ExternalSpendError::Budget`] for a model the budget does not price;
/// [`ExternalSpendError::PriceMismatch`]; [`ExternalSpendError::ConflictingRecord`]. All of
/// them write nothing. [`ExternalSpendError::Ledger`] if a line cannot be appended.
pub fn record_external_spend(
    budget: &BudgetConfig,
    records: &[LedgerRecord],
    ledger: &mut Ledger,
    request: &ExternalSpendRequest<'_>,
) -> Result<ExternalSpendReport, ExternalSpendError> {
    for (field, value) in [("driver", request.driver), ("agent", request.agent)] {
        if value.trim().is_empty() {
            return Err(ExternalSpendError::EmptyField { field });
        }
    }
    let (text, spend_log_sha256) = read_spend_log(request)?;
    let log = parse_spend_log(&text)?;
    let recorded = recorded_starts(records);
    let mut new_starts = Vec::new();
    for start in &log.starts {
        let priced = budget.price_cents(&start.model)?;
        if priced != start.cents {
            return Err(ExternalSpendError::PriceMismatch {
                line: start.line,
                service_request_id: start.service_request_id.clone(),
                model: start.model.clone(),
                logged: start.cents,
                priced,
            });
        }
        match recorded.get(start.service_request_id.as_str()) {
            None => new_starts.push(start),
            Some(&(stem, model, cents))
                if stem == start.stem && model == start.model && cents == start.cents => {}
            Some(&(stem, model, cents)) => {
                return Err(ExternalSpendError::ConflictingRecord {
                    service_request_id: start.service_request_id.clone(),
                    line: start.line,
                    logged: Box::new(StartTerms {
                        stem: start.stem.clone(),
                        model: start.model.clone(),
                        cents: start.cents,
                    }),
                    recorded: Box::new(StartTerms {
                        stem: stem.to_string(),
                        model: model.to_string(),
                        cents,
                    }),
                })
            }
        }
    }
    let spend_log = request
        .spend_log
        .components()
        .map(|component| component.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/");
    let mut recorded_cents = 0_u64;
    for start in &new_starts {
        ledger.append(LedgerEvent::ExternalPaidStart {
            service_request_id: start.service_request_id.clone(),
            stem: start.stem.clone(),
            model: start.model.clone(),
            started_utc: start.started_utc.clone(),
            cost_usd_cents: start.cents,
            outcome: start.outcome.clone(),
            driver: request.driver.to_string(),
            agent: request.agent.to_string(),
            spend_log: spend_log.clone(),
            spend_log_sha256: spend_log_sha256.clone(),
            spend_log_line: start.line,
        })?;
        recorded_cents = recorded_cents.saturating_add(start.cents);
    }
    Ok(ExternalSpendReport {
        starts_in_log: log.starts.len(),
        recorded: new_starts.len(),
        already_recorded: log.starts.len() - new_starts.len(),
        recorded_cents,
        spend_log_sha256,
    })
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    const HEADER: &str = "| time (UTC) | stem | model | interaction id | outcome | cents | running total (cents) |\n|---|---|---|---|---|---|---|\n";

    fn log(rows: &str) -> String {
        format!("# Spend\n\nProse before the table.\n\n{HEADER}{rows}")
    }

    #[test]
    fn starts_are_counted_and_updates_set_the_outcome() {
        let text = log("| 2026-12-17T14:37:49Z | a_idle | m-1 | ID1 | started | 45 | 45 |\n\
             | 2026-12-17T14:39:18Z | b-x_leave | m-1 | ID2 | started | 45 | 90 |\n\
             | 2026-12-17T14:40:00Z | a_idle | m-1 | ID1 | completed, downloaded (96 frames) | 0 | 90 |\n\
             | 2026-12-17T14:41:00Z | b-x_leave | m-1 | ID2 | failed: status failed \"\" | 0 | 90 |\n\nTrailing prose.\n");
        let parsed = parse_spend_log(&text).expect("valid log");
        assert_eq!(parsed.total_cents, 90);
        assert_eq!(parsed.starts.len(), 2);
        assert_eq!(parsed.starts[0].line, 7);
        assert_eq!(
            parsed.starts[0].outcome,
            "completed, downloaded (96 frames)"
        );
        assert_eq!(parsed.starts[1].outcome, "failed: status failed \"\"");
        assert_eq!(parsed.starts[1].stem, "b-x_leave");
    }

    #[test]
    fn a_start_without_an_update_keeps_the_started_outcome() {
        let text = log("| 2026-12-17T14:37:49Z | a_idle | m-1 | ID1 | started | 45 | 45 |\n");
        let parsed = parse_spend_log(&text).expect("valid log");
        assert_eq!(parsed.starts[0].outcome, STARTED_OUTCOME);
    }

    fn row_error(text: &str) -> (usize, String) {
        match parse_spend_log(text) {
            Err(ExternalSpendError::Row { line, reason }) => (line, reason),
            other => panic!("expected a row error, got {other:?}"),
        }
    }

    #[test]
    fn inconsistent_rows_are_refused_with_their_line() {
        let wrong_total =
            log("| 2026-12-17T14:37:49Z | a_idle | m-1 | ID1 | started | 45 | 40 |\n");
        assert_eq!(row_error(&wrong_total).0, 7);
        let free_start = log("| 2026-12-17T14:37:49Z | a_idle | m-1 | ID1 | started | 0 | 0 |\n");
        assert!(row_error(&free_start).1.contains("costs nothing"));
        let twice = log(
            "| 2026-12-17T14:37:49Z | a_idle | m-1 | ID1 | started | 45 | 45 |\n\
             | 2026-12-17T14:37:50Z | a_idle | m-1 | ID1 | started | 45 | 90 |\n",
        );
        assert_eq!(
            row_error(&twice),
            (8, "'ID1' started already on line 7".to_string())
        );
        let charged_update = log(
            "| 2026-12-17T14:37:49Z | a_idle | m-1 | ID1 | started | 45 | 45 |\n\
             | 2026-12-17T14:37:50Z | a_idle | m-1 | ID1 | done | 45 | 90 |\n",
        );
        assert!(row_error(&charged_update)
            .1
            .contains("only a start may cost"));
        let orphan = log("| 2026-12-17T14:37:50Z | a_idle | m-1 | ID9 | done | 0 | 0 |\n");
        assert!(row_error(&orphan).1.contains("has not started"));
        let other_stem = log(
            "| 2026-12-17T14:37:49Z | a_idle | m-1 | ID1 | started | 45 | 45 |\n\
             | 2026-12-17T14:37:50Z | b_idle | m-1 | ID1 | done | 0 | 45 |\n",
        );
        assert!(row_error(&other_stem).1.contains("it started for a_idle"));
    }

    #[test]
    fn malformed_cells_are_refused() {
        for row in [
            "| 2026-12-17 14:37:49 | a_idle | m-1 | ID1 | started | 45 | 45 |",
            "| 2026-12-17T14:37:49Z | a idle | m-1 | ID1 | started | 45 | 45 |",
            "| 2026-12-17T14:37:49Z | a_idle | m 1 | ID1 | started | 45 | 45 |",
            "| 2026-12-17T14:37:49Z | a_idle | m-1 | ID1 |  | 45 | 45 |",
            "| 2026-12-17T14:37:49Z | a_idle | m-1 | ID1 | started | 4.5 | 45 |",
            "| 2026-12-17T14:37:49Z | a_idle | m-1 | ID1 | started | 45 |",
        ] {
            assert_eq!(row_error(&log(&format!("{row}\n"))).0, 7, "{row}");
        }
    }

    #[test]
    fn a_log_without_the_table_or_its_separator_is_refused() {
        assert!(matches!(
            parse_spend_log("# Spend\n| a | b |\n|---|---|\n"),
            Err(ExternalSpendError::NoTable)
        ));
        let no_separator = format!("{}\n| x |\n", HEADER.lines().next().expect("header line"));
        assert_eq!(row_error(&no_separator).0, 2);
        let after_end = log(
            "| 2026-12-17T14:37:49Z | a_idle | m-1 | ID1 | started | 45 | 45 |\n\n\
             | 2026-12-17T14:37:50Z | a_idle | m-1 | ID2 | started | 45 | 90 |\n",
        );
        assert!(row_error(&after_end)
            .1
            .contains("after the spend table ended"));
    }

    #[test]
    fn utc_times_and_separators_are_recognised() {
        assert!(is_utc_time("2026-12-17T14:37:49Z"));
        assert!(!is_utc_time("2026-12-17T14:37:49"));
        assert!(!is_utc_time("2026/12/17T14:37:49Z"));
        assert!(is_separator(&["---", ":--:", "--:"]));
        assert!(!is_separator(&["---", ""]));
        assert!(!is_separator(&["-x-"]));
    }
}
