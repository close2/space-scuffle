//! Authored creep rules: `assets/catalog/creep_rules.ron` (plan `2026-12-02-creep` D-2).
//!
//! # Responsibility
//! The file holds every creep source rule, each the game's `CBehaviorCreepSource` record
//! (`makeCreep8x6`, `makeCreep4x4`, `makeCreep2x2Overlord`, …): its footprint masks (`Build`,
//! `Birth`, `Grown`, `Start`), each copied row for row from the 5.0.14 footprint's `Place`
//! layer with that layer's `Area`, its growth period and activation delay in exact ticks, and
//! how many cells it claims per period. Beside the sources stands the decay rule: how often a
//! patch left without a source loses cells, and how many. Growth and decay counts are not in the
//! game data (plan §2.3); they are this project's defaults, authored as data so a later
//! calibration needs no code (owner question Q0166).
//!
//! Loading parses each mask once into sorted cell offsets ([`CreepMask`]) and checks the rules
//! below; the archetypes name a source by its `name` ([`sim_types::ArchetypeCapabilities::creep_source`],
//! [`sim_types::CreepGenerationSpec::source`]), checked by
//! [`UnitCatalog::set_creep_rules`](super::UnitCatalog::set_creep_rules).
//!
//! # How it fits
//! [`RuntimeCatalogs::load_from_directory`](super::RuntimeCatalogs::load_from_directory) reads the
//! file after `placement_rules.ron` and stores the result in the [`UnitCatalog`](super::UnitCatalog)
//! ([`UnitCatalog::creep_rules`](super::UnitCatalog::creep_rules)). A catalog built from unit
//! and structure text alone carries [`CreepRules::NONE`]: no source, no decay. The simulation's
//! creep phase reads the masks by index ([`CreepSourceId`]).
//!
//! # Invariants
//! - Source names are distinct and not blank, and there are at most 256 sources, so a
//!   [`CreepSourceId`] holds every index.
//! - A mask's `area` is `(x0, y0, x1, y1)` in grid cells from the source's anchor cell, `x1` and
//!   `y1` exclusive, as the game's `Area`; it has exactly `y1 − y0` rows of exactly `x1 − x0`
//!   characters, each `o` (a creep cell) or `.` (none), at most [`MAX_CREEP_MASK_SIDE`] a side,
//!   and at least one `o`. `rows[0]` is the row of lowest `y` (as `placement_rules.ron` reads the
//!   game's rows; every shipped creep mask is symmetric top to bottom).
//! - A source's build, birth and start masks lie inside its grown mask, which growth fills.
//! - Periods and steps are at least one tick, delays nonnegative, and every count at least one.

use crate::error::{SimCoreError, SimResult};
use serde::Deserialize;
use sim_types::{CreepSourceId, SimScalar};

/// The largest side of an authored creep mask, in cells: offsets stay within `i8`.
pub const MAX_CREEP_MASK_SIDE: i32 = 63;

/// One creep footprint: the cells a source covers, relative to its anchor cell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreepMask {
    /// `(dx, dy)` offsets in grid cells from the anchor cell, sorted by `dy` then `dx`, without
    /// repeats; `dy` grows with world `y`.
    cells: Vec<(i8, i8)>,
}

impl CreepMask {
    /// The mask's cells as `(dx, dy)` offsets from the anchor cell, sorted by `dy` then `dx`.
    #[must_use]
    pub fn cells(&self) -> &[(i8, i8)] {
        &self.cells
    }

    /// The number of cells in the mask.
    #[must_use]
    pub fn len(&self) -> usize {
        self.cells.len()
    }

    /// Whether the mask has no cell; never true for a loaded mask.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.cells.is_empty()
    }

    /// Whether the cell `(dx, dy)` grid cells from the anchor lies in the mask.
    #[must_use]
    pub fn covers(&self, dx: i64, dy: i64) -> bool {
        let (Ok(dx), Ok(dy)) = (i8::try_from(dx), i8::try_from(dy)) else {
            return false;
        };
        self.cells
            .binary_search_by(|&(x, y)| (y, x).cmp(&(dy, dx)))
            .is_ok()
    }

    /// Whether every cell of `self` lies in `outer`.
    #[must_use]
    pub fn is_within(&self, outer: &Self) -> bool {
        self.cells
            .iter()
            .all(|&(dx, dy)| outer.covers(i64::from(dx), i64::from(dy)))
    }
}

/// One creep source rule: a 5.0.14 `CBehaviorCreepSource`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreepSourceRule {
    /// The name archetypes use for the rule.
    pub name: String,
    /// The cells creeped when the source's structure starts construction (`Build`); `None` for
    /// a source with no construction stage.
    pub build: Option<CreepMask>,
    /// The cells creeped at once when the source becomes active (`Birth`).
    pub birth: CreepMask,
    /// The cells growth fills, at most (`Grown`).
    pub grown: CreepMask,
    /// The cells creeped at once for a source present when the match starts (`Start`).
    pub start: CreepMask,
    /// Exact ticks between growth steps (`Period`, Normal seconds ÷ 1.4 × 25); at least 1.
    pub period_ticks: SimScalar,
    /// Exact ticks a switched source waits after its conditions hold before it activates
    /// (`Delay`); 0 for none.
    pub delay_ticks: SimScalar,
    /// Cells claimed per growth step (not in the game data; plan D-4); at least 1.
    pub cells_per_period: u16,
}

/// How a patch left without a source recedes (plan `2026-12-02-creep` D-5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CreepDecay {
    /// Exact ticks between recession steps (`CreepDecayTime`, Normal seconds ÷ 1.4 × 25); at
    /// least 1.
    pub step_ticks: SimScalar,
    /// Cells a patch loses per step (not in the game data; plan D-5); at least 1.
    pub cells_per_step: u16,
}

/// The creep rules loaded from `creep_rules.ron`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CreepRules {
    sources: Vec<CreepSourceRule>,
    decay: Option<CreepDecay>,
}

/// The file's top level.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CreepRulesFile {
    sources: Vec<CreepSourceDef>,
    decay: CreepDecayDef,
}

/// One authored source rule.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CreepSourceDef {
    name: String,
    build_mask: Option<CreepMaskDef>,
    birth_mask: CreepMaskDef,
    grown_mask: CreepMaskDef,
    start_mask: CreepMaskDef,
    period_ticks: SimScalar,
    delay_ticks: SimScalar,
    cells_per_period: u16,
}

/// One authored mask: the game's `Area` and `Rows`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CreepMaskDef {
    area: (i32, i32, i32, i32),
    rows: Vec<String>,
}

/// The authored decay rule.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CreepDecayDef {
    step_ticks: SimScalar,
    cells_per_step: u16,
}

/// A [`SimCoreError::CatalogInvalidValue`] for `field` of `definition`.
fn invalid(definition: &str, field: &str, reason: &'static str) -> SimCoreError {
    SimCoreError::CatalogInvalidValue {
        definition: definition.to_owned(),
        field: field.to_owned(),
        reason,
    }
}

impl CreepMaskDef {
    /// The validated mask of `field` of source `definition`.
    fn resolve(&self, definition: &str, field: &str) -> SimResult<CreepMask> {
        let (x0, y0, x1, y1) = self.area;
        let width = x1 - x0;
        let height = y1 - y0;
        if width < 1 || height < 1 || width > MAX_CREEP_MASK_SIDE || height > MAX_CREEP_MASK_SIDE {
            return Err(invalid(
                definition,
                field,
                "area must span 1 to 63 cells a side",
            ));
        }
        if usize::try_from(height).ok() != Some(self.rows.len()) {
            return Err(invalid(
                definition,
                field,
                "must have one row per cell of the area's height",
            ));
        }
        let mut cells = Vec::new();
        for (dy, row) in (y0..).zip(&self.rows) {
            if usize::try_from(width).ok() != Some(row.chars().count()) {
                return Err(invalid(
                    definition,
                    field,
                    "every row must be as long as the area is wide",
                ));
            }
            for (dx, mark) in (x0..).zip(row.chars()) {
                match mark {
                    'o' => cells.push(offset(definition, field, dx, dy)?),
                    '.' => {}
                    _ => return Err(invalid(definition, field, "rows may hold only `o` and `.`")),
                }
            }
        }
        if cells.is_empty() {
            return Err(invalid(definition, field, "must cover at least one cell"));
        }
        // Rows are read by increasing `dy` and each row by increasing `dx`, so the list is
        // already sorted by `dy` then `dx`, without repeats.
        Ok(CreepMask { cells })
    }
}

/// The offset `(dx, dy)` as `i8`s; the side bound keeps a sane area within range.
fn offset(definition: &str, field: &str, dx: i32, dy: i32) -> SimResult<(i8, i8)> {
    match (i8::try_from(dx), i8::try_from(dy)) {
        (Ok(dx), Ok(dy)) => Ok((dx, dy)),
        _ => Err(invalid(
            definition,
            field,
            "area must lie within 127 cells of the anchor",
        )),
    }
}

impl CreepSourceDef {
    /// The validated rule.
    fn resolve(&self) -> SimResult<CreepSourceRule> {
        let name = &self.name;
        if name.trim().is_empty() {
            return Err(invalid(name, "name", "must not be blank"));
        }
        let grown = self.grown_mask.resolve(name, "grown_mask")?;
        let build = self
            .build_mask
            .as_ref()
            .map(|mask| mask.resolve(name, "build_mask"))
            .transpose()?;
        let birth = self.birth_mask.resolve(name, "birth_mask")?;
        let start = self.start_mask.resolve(name, "start_mask")?;
        for (field, mask) in [
            ("build_mask", build.as_ref()),
            ("birth_mask", Some(&birth)),
            ("start_mask", Some(&start)),
        ] {
            if mask.is_some_and(|mask| !mask.is_within(&grown)) {
                return Err(invalid(name, field, "must lie inside the grown mask"));
            }
        }
        if self.period_ticks < SimScalar::ONE {
            return Err(invalid(name, "period_ticks", "must be at least 1 tick"));
        }
        if self.delay_ticks < SimScalar::ZERO {
            return Err(invalid(name, "delay_ticks", "must not be negative"));
        }
        if self.cells_per_period == 0 {
            return Err(invalid(name, "cells_per_period", "must be at least 1"));
        }
        Ok(CreepSourceRule {
            name: name.clone(),
            build,
            birth,
            grown,
            start,
            period_ticks: self.period_ticks,
            delay_ticks: self.delay_ticks,
            cells_per_period: self.cells_per_period,
        })
    }
}

impl CreepDecayDef {
    /// The validated decay rule.
    fn resolve(&self) -> SimResult<CreepDecay> {
        if self.step_ticks < SimScalar::ONE {
            return Err(invalid("decay", "step_ticks", "must be at least 1 tick"));
        }
        if self.cells_per_step == 0 {
            return Err(invalid("decay", "cells_per_step", "must be at least 1"));
        }
        Ok(CreepDecay {
            step_ticks: self.step_ticks,
            cells_per_step: self.cells_per_step,
        })
    }
}

impl CreepRules {
    /// No source and no decay: the rules of a catalog that has not loaded the file.
    pub const NONE: Self = Self {
        sources: Vec::new(),
        decay: None,
    };

    /// Parses and validates the text of `creep_rules.ron`.
    ///
    /// # Errors
    /// [`SimCoreError::RonDeserializationError`] for malformed RON and unknown or missing
    /// fields; [`SimCoreError::CatalogInvalidValue`] for a source, mask or decay rule that breaks
    /// the module's invariants.
    pub fn from_ron_str(ron_data: &str) -> SimResult<Self> {
        let file: CreepRulesFile = ron::from_str(ron_data)
            .map_err(|e| SimCoreError::RonDeserializationError(e.to_string()))?;
        if file.sources.len() > usize::from(u8::MAX) + 1 {
            return Err(invalid(
                "creep_rules",
                "sources",
                "must hold at most 256 rules",
            ));
        }
        let mut sources: Vec<CreepSourceRule> = Vec::with_capacity(file.sources.len());
        for def in &file.sources {
            let rule = def.resolve()?;
            if sources.iter().any(|earlier| earlier.name == rule.name) {
                return Err(invalid(&rule.name, "name", "must name one rule only"));
            }
            sources.push(rule);
        }
        Ok(Self {
            sources,
            decay: Some(file.decay.resolve()?),
        })
    }

    /// Every source rule, in the file's order: rule `i` has [`CreepSourceId`] `i`.
    #[must_use]
    pub fn sources(&self) -> &[CreepSourceRule] {
        &self.sources
    }

    /// The rule of `id`, or `None` when the file has no such index.
    #[must_use]
    pub fn source(&self, id: CreepSourceId) -> Option<&CreepSourceRule> {
        self.sources.get(usize::from(id.0))
    }

    /// The index of the rule named `name`, or `None` when no rule has that name.
    #[must_use]
    pub fn source_id(&self, name: &str) -> Option<CreepSourceId> {
        self.sources
            .iter()
            .position(|rule| rule.name == name)
            .and_then(|index| u8::try_from(index).ok())
            .map(CreepSourceId)
    }

    /// The decay rule, or `None` for [`Self::NONE`]. A loaded file always has one.
    #[must_use]
    pub const fn decay(&self) -> Option<CreepDecay> {
        self.decay
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A file of one source `name` with the given masks and timing, and the given decay.
    fn file(build: &str, birth: &str, grown: &str, timing: &str, decay: &str) -> String {
        format!(
            "(sources: [(name: \"s\", build_mask: {build}, birth_mask: {birth}, \
             grown_mask: {grown}, start_mask: {grown}, {timing})], decay: {decay})"
        )
    }

    const GROWN: &str = r#"(area: (-1, -1, 2, 2), rows: [".o.", "ooo", ".o."])"#;
    const BIRTH: &str = r#"(area: (0, 0, 1, 1), rows: ["o"])"#;
    const TIMING: &str = "period_ticks: 6.285714, delay_ticks: 0.0, cells_per_period: 1";
    const DECAY: &str = "(step_ticks: 18.75, cells_per_step: 1)";

    fn reason(text: &str) -> Option<(String, String)> {
        match CreepRules::from_ron_str(text) {
            Err(SimCoreError::CatalogInvalidValue {
                definition, field, ..
            }) => Some((definition, field)),
            _ => None,
        }
    }

    #[test]
    fn a_valid_file_loads_its_masks_in_order() -> SimResult<()> {
        let rules = CreepRules::from_ron_str(&file("None", BIRTH, GROWN, TIMING, DECAY))?;
        let rule = rules
            .source(CreepSourceId(0))
            .ok_or(SimCoreError::RonDeserializationError("rule 0".to_owned()))?;
        assert_eq!(
            rule.grown.cells(),
            [(0, -1), (-1, 0), (0, 0), (1, 0), (0, 1)]
        );
        assert_eq!(rule.birth.cells(), [(0, 0)]);
        assert!(rule.build.is_none());
        assert!(rule.grown.covers(1, 0) && !rule.grown.covers(1, 1));
        assert!(!rule.grown.covers(300, 0));
        assert_eq!(rules.source_id("s"), Some(CreepSourceId(0)));
        assert_eq!(rules.source_id("t"), None);
        assert_eq!(rules.source(CreepSourceId(1)), None);
        assert_eq!(
            rules.decay().map(|decay| decay.cells_per_step),
            Some(1),
            "the decay is loaded"
        );
        assert_eq!(CreepRules::NONE.decay(), None);
        assert_eq!(CreepRules::NONE.sources().len(), 0);
        Ok(())
    }

    #[test]
    fn rows_are_read_with_the_first_at_the_lowest_y() -> SimResult<()> {
        let grown = r#"(area: (0, 0, 2, 2), rows: ["o.", "oo"])"#;
        let rules = CreepRules::from_ron_str(&file("None", BIRTH, grown, TIMING, DECAY))?;
        let cells = rules.sources()[0].grown.cells().to_vec();
        assert_eq!(cells, [(0, 0), (0, 1), (1, 1)]);
        Ok(())
    }

    #[test]
    fn every_mask_rule_is_refused_naming_its_field() {
        let bad = [
            (r#"(area: (0, 0, 0, 1), rows: [""])"#, "empty area"),
            (r#"(area: (0, 0, 1, 2), rows: ["o"])"#, "too few rows"),
            (r#"(area: (0, 0, 2, 1), rows: ["o"])"#, "a short row"),
            (r#"(area: (0, 0, 1, 1), rows: ["x"])"#, "a foreign mark"),
            (r#"(area: (0, 0, 1, 1), rows: ["."])"#, "no cell"),
            (r#"(area: (0, 0, 64, 1), rows: ["o"])"#, "too wide"),
        ];
        for (mask, case) in bad {
            assert_eq!(
                reason(&file("None", mask, GROWN, TIMING, DECAY)),
                Some(("s".to_owned(), "birth_mask".to_owned())),
                "{case}"
            );
        }
        let outside = r#"(area: (5, 5, 6, 6), rows: ["o"])"#;
        assert_eq!(
            reason(&file(
                &format!("Some({outside})"),
                BIRTH,
                GROWN,
                TIMING,
                DECAY
            )),
            Some(("s".to_owned(), "build_mask".to_owned()))
        );
        assert_eq!(
            reason(&file("None", outside, GROWN, TIMING, DECAY)),
            Some(("s".to_owned(), "birth_mask".to_owned()))
        );
    }

    #[test]
    fn every_timing_and_decay_rule_is_refused_naming_its_field() {
        let timings = [
            (
                "period_ticks: 0.5, delay_ticks: 0.0, cells_per_period: 1",
                "period_ticks",
            ),
            (
                "period_ticks: 1.0, delay_ticks: -1.0, cells_per_period: 1",
                "delay_ticks",
            ),
            (
                "period_ticks: 1.0, delay_ticks: 0.0, cells_per_period: 0",
                "cells_per_period",
            ),
        ];
        for (timing, field) in timings {
            assert_eq!(
                reason(&file("None", BIRTH, GROWN, timing, DECAY)),
                Some(("s".to_owned(), field.to_owned()))
            );
        }
        for (decay, field) in [
            ("(step_ticks: 0.0, cells_per_step: 1)", "step_ticks"),
            ("(step_ticks: 1.0, cells_per_step: 0)", "cells_per_step"),
        ] {
            assert_eq!(
                reason(&file("None", BIRTH, GROWN, TIMING, decay)),
                Some(("decay".to_owned(), field.to_owned()))
            );
        }
    }

    #[test]
    fn names_are_distinct_and_not_blank() {
        let one = |name: &str| {
            format!(
                "(name: \"{name}\", build_mask: None, birth_mask: {BIRTH}, grown_mask: {GROWN}, \
                 start_mask: {GROWN}, {TIMING})"
            )
        };
        let twice = format!("(sources: [{}, {}], decay: {DECAY})", one("s"), one("s"));
        assert_eq!(reason(&twice), Some(("s".to_owned(), "name".to_owned())));
        let blank = format!("(sources: [{}], decay: {DECAY})", one(""));
        assert_eq!(reason(&blank), Some((String::new(), "name".to_owned())));
    }

    #[test]
    fn unknown_and_missing_fields_fail_to_parse() {
        let extra = file("None", BIRTH, GROWN, &format!("{TIMING}, colour: 1"), DECAY);
        assert!(matches!(
            CreepRules::from_ron_str(&extra),
            Err(SimCoreError::RonDeserializationError(_))
        ));
        assert!(matches!(
            CreepRules::from_ron_str("(sources: [])"),
            Err(SimCoreError::RonDeserializationError(_))
        ));
    }
}
