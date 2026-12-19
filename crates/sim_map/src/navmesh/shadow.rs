//! The shadow search: a measurement instrument that runs an alternative TA* beside the
//! production one and records how the two differ, without changing any route.
//!
//! # Responsibility
//! Owns the instrument's switch ([`SearchShadow`]), its typed error ([`ShadowError`]) and its
//! tally ([`ShadowReport`]). The search (`search.rs`) calls [`ShadowState::record`] once per TA*
//! pass while a shadow is set.
//!
//! # How it fits
//! Plan `docs/plans/2026-12-17-b154-visit-cap-cost.md` §3.5 measured a candidate search's cost on
//! a throughput row whose battle a changed route would move: each TA* pass first runs the
//! candidate and throws its result away, then runs the production search and returns its
//! result. The world is then exactly production's, and the instructions the candidate adds per
//! tick are its search alone. The owner adopted that instrument (Q0244 (c)); this module is it.
//! [`crate::Pathfinder::set_search_shadow`] turns it on, [`crate::Pathfinder::search_shadow_report`]
//! reads the tally, and `cargo bench -p sim_core --bench throughput -- --search-shadow <cap>`
//! runs every throughput row under it (measure instructions with `perf stat` against the arm
//! whose cap is production's own, which runs the production search twice).
//!
//! # Invariants
//! - The shadow never changes a route. The candidate runs first, on the same scratch, and
//!   everything it leaves behind that outlives a pass is restored before the production pass:
//!   the channel of the last route and the funnel's refinement counters. The production pass
//!   resets the rest itself (nodes, open list, visit counts, clampable stamps).
//! - The shadow is off unless a caller sets it; no simulation path sets it, so the world's
//!   checksum and every golden replay are those of production. When off, a TA* pass pays one
//!   branch on an `Option`.
//! - The tally is integers only (counts and fixed-point lengths), so it is itself deterministic.
//! - The candidate differs from production only in its visit cap
//!   ([`crate::navmesh::search::NAV_TA_STAR_TRIANGLE_VISITS`] in production); the plan's other
//!   probes (a shrunk-portal bound, a certificate retry, an ε-stop) are out of this instrument's
//!   scope (plan §3.5, "As built").

use sim_types::SimScalar;
use thiserror::Error;

/// Why a [`SearchShadow`] could not be built.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum ShadowError {
    /// A visit cap of zero expands no state, not even the start, so the candidate would find
    /// no route anywhere and measure nothing.
    #[error("a shadow search's visit cap must be at least 1")]
    ZeroVisitCap,
}

/// The candidate search a shadow runs beside production's TA*.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SearchShadow {
    /// How many arrivals each (triangle, entry edge) state expands in the candidate search;
    /// production's is [`crate::navmesh::search::NAV_TA_STAR_TRIANGLE_VISITS`]. 255 is the
    /// plan's oracle (the cap lifted); production's own cap is the instrument's baseline arm.
    visit_cap: u8,
}

impl SearchShadow {
    /// A shadow whose candidate is TA* with `visit_cap` arrivals per state.
    ///
    /// # Errors
    /// [`ShadowError::ZeroVisitCap`] when `visit_cap` is 0.
    pub fn new(visit_cap: u8) -> Result<Self, ShadowError> {
        if visit_cap == 0 {
            return Err(ShadowError::ZeroVisitCap);
        }
        Ok(Self { visit_cap })
    }

    /// The candidate's visit cap: arrivals expanded per (triangle, entry edge) state.
    #[must_use]
    pub fn visit_cap(self) -> u8 {
        self.visit_cap
    }
}

/// What the shadow has measured since it was set: one entry per TA* pass, the candidate's
/// result against production's. Lengths are in world units.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ShadowReport {
    /// TA* passes run under the shadow (a route request runs one or more).
    pub passes: u64,
    /// Nodes production's search expanded over those passes.
    pub production_expansions: u64,
    /// Nodes the candidate expanded over those passes.
    pub shadow_expansions: u64,
    /// Passes where both found a route of the same length.
    pub equal: u64,
    /// Passes where the candidate's route is shorter than production's.
    pub shorter: u64,
    /// Passes where the candidate's route is longer than production's.
    pub longer: u64,
    /// Passes where only the candidate found a route.
    pub shadow_only: u64,
    /// Passes where only production found a route.
    pub production_only: u64,
    /// Passes where neither found a route.
    pub neither: u64,
    /// The largest amount by which a candidate route was shorter than production's, in world
    /// units (zero when none was).
    pub largest_saving: SimScalar,
    /// The largest amount by which a candidate route was longer than production's, in world
    /// units (zero when none was).
    pub largest_excess: SimScalar,
}

impl ShadowReport {
    /// Adds one pass: each search's route length (`None` when it found none) and expansions.
    pub fn record(
        &mut self,
        production: (Option<SimScalar>, u32),
        shadow: (Option<SimScalar>, u32),
    ) {
        self.passes += 1;
        self.production_expansions += u64::from(production.1);
        self.shadow_expansions += u64::from(shadow.1);
        match (production.0, shadow.0) {
            (Some(main), Some(candidate)) if candidate < main => {
                self.shorter += 1;
                self.largest_saving = self.largest_saving.max(main.saturating_sub(candidate));
            }
            (Some(main), Some(candidate)) if candidate > main => {
                self.longer += 1;
                self.largest_excess = self.largest_excess.max(candidate.saturating_sub(main));
            }
            (Some(_), Some(_)) => self.equal += 1,
            (None, Some(_)) => self.shadow_only += 1,
            (Some(_), None) => self.production_only += 1,
            (None, None) => self.neither += 1,
        }
    }
}

/// A set shadow and its tally, held by the search (boxed, so an unset shadow costs the search
/// one pointer).
#[derive(Debug)]
pub(crate) struct ShadowState {
    /// The candidate.
    pub(crate) spec: SearchShadow,
    /// What it has measured.
    pub(crate) report: ShadowReport,
    /// The channel of the last route, saved across the candidate's pass.
    pub(crate) saved_portals: Vec<(u32, u32)>,
}

impl ShadowState {
    /// A fresh tally for `spec`.
    pub(crate) fn new(spec: SearchShadow) -> Self {
        Self {
            spec,
            report: ShadowReport::default(),
            saved_portals: Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn length(units: i32) -> SimScalar {
        SimScalar::from_i32(units)
    }

    #[test]
    fn a_zero_cap_is_refused_and_any_other_cap_is_kept() {
        assert_eq!(SearchShadow::new(0), Err(ShadowError::ZeroVisitCap));
        for cap in [1, 4, 8, 255] {
            assert_eq!(SearchShadow::new(cap).map(SearchShadow::visit_cap), Ok(cap));
        }
    }

    #[test]
    fn each_pass_lands_in_exactly_one_outcome() {
        let mut report = ShadowReport::default();
        report.record((Some(length(10)), 4), (Some(length(10)), 9));
        report.record((Some(length(10)), 4), (Some(length(7)), 30));
        report.record((Some(length(10)), 4), (Some(length(12)), 30));
        report.record((None, 4), (Some(length(12)), 30));
        report.record((Some(length(3)), 4), (None, 30));
        report.record((None, 1), (None, 2));
        assert_eq!(report.passes, 6);
        assert_eq!(
            [
                report.equal,
                report.shorter,
                report.longer,
                report.shadow_only,
                report.production_only,
                report.neither
            ],
            [1; 6]
        );
        assert_eq!(report.production_expansions, 21);
        assert_eq!(report.shadow_expansions, 131);
    }

    #[test]
    fn the_largest_saving_and_excess_are_kept() {
        let mut report = ShadowReport::default();
        assert_eq!(report.largest_saving, SimScalar::ZERO);
        assert_eq!(report.largest_excess, SimScalar::ZERO);
        report.record((Some(length(10)), 0), (Some(length(9)), 0));
        report.record((Some(length(10)), 0), (Some(length(6)), 0));
        report.record((Some(length(10)), 0), (Some(length(8)), 0));
        report.record((Some(length(10)), 0), (Some(length(11)), 0));
        report.record((Some(length(10)), 0), (Some(length(13)), 0));
        assert_eq!(report.largest_saving, SimScalar::from_i32(4));
        assert_eq!(report.largest_excess, SimScalar::from_i32(3));
    }
}
