//! Automated contact-layer, crowd-overlap, and zig-zag (`T1`) regression checks on Battles 26–29
//! (`MovementPipeline::Horizon`, plan `docs/plans/2026-11-28-unified-crowd-horizon.md` WP8).
//!
//! # Responsibility
//! Plays Battles `26_100_lings_vs_6_colossi`, `27_100_lings_vs_8_ultralisks`,
//! `28_100_lings_vs_10_immortals`, and `29_100_lings_vs_12_stalkers` across the matrix's four
//! seeds of record under both `MovementPipeline::Horizon` and `MovementPipeline::Solver`,
//! asserting the registered hard checks (`H-1`, `H-1b`, `H-2`), crowd-overlap bounds (`F-1'`,
//! `F-2'`), and per-side reversal bounds (`T1`, 95 % `SplitMix64(7)` bootstrap upper bound of
//! `Solver` over per-seed rates, or `1.0 / 0.25` where `Solver` meets that floor).

#![allow(
    clippy::expect_used,
    clippy::panic,
    clippy::cast_precision_loss,
    clippy::too_many_lines
)]

use sim_core::catalog::{ContactRules, MovementPipeline, RuntimeCatalogs};
use sim_fixtures::harness::corpus::SplitMix64;
use sim_fixtures::harness::report::RESAMPLES;
use sim_fixtures::matchup::{Battle, BattleRun, Matrix};
use sim_fixtures::trace::contact_checks::{ContactChecks, ContactMeter, MovementChecks};
use std::path::PathBuf;

const BATTLES: [&str; 4] = [
    "26_100_lings_vs_6_colossi",
    "27_100_lings_vs_8_ultralisks",
    "28_100_lings_vs_10_immortals",
    "29_100_lings_vs_12_stalkers",
];

fn load_matrix() -> Matrix {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/matchup_matrix.ron");
    let text = std::fs::read_to_string(&path).expect("invariant: matchup_matrix.ron exists");
    Matrix::from_ron_str(&text).expect("invariant: matchup_matrix.ron parses")
}

fn catalogs_on(pipeline: MovementPipeline) -> RuntimeCatalogs {
    let mut catalogs = sim_fixtures::shipped_catalogs().clone();
    let rules = catalogs.units.movement_rules();
    let updated = rules
        .with_contact(ContactRules {
            pipeline,
            ..rules.contact()
        })
        .expect("invariant: shipped contact rules accept pipeline switch");
    catalogs.units.set_movement_rules(updated);
    catalogs
}

fn play_metered(
    matrix: &Matrix,
    battle: &Battle,
    catalogs: &RuntimeCatalogs,
    seed: u64,
) -> (ContactChecks, MovementChecks) {
    let mut run = BattleRun::new(battle, catalogs.clone(), seed, matrix.jitter_for(seed))
        .expect("invariant: battle constructs");
    let mut meter = ContactMeter::new();
    meter.observe(&run.world);
    while !run.is_finished() {
        let diags = run.step();
        meter.observe(&run.world);
        assert!(
            diags.is_empty(),
            "{} seed {seed} tick {}: diagnostics {diags:?}",
            battle.name,
            run.ticks_played()
        );
    }
    (meter.total(), meter.movement())
}

fn rate_per_1000(num: u32, den: u32) -> f64 {
    if den == 0 {
        0.0
    } else {
        1_000.0 * f64::from(num) / f64::from(den)
    }
}

fn mean(values: &[f64]) -> f64 {
    if values.is_empty() {
        0.0
    } else {
        values.iter().sum::<f64>() / (values.len() as f64)
    }
}

/// 97.5th-percentile upper bound of the mean of `values` across `RESAMPLES` bootstrap draws
/// seeded with `SplitMix64::new(7)` (`sim_fixtures::harness::report::bootstrap`).
fn bootstrap_mean_upper(values: &[f64]) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    let mut rng = SplitMix64::new(7);
    let n = values.len();
    let mut sims: Vec<f64> = (0..RESAMPLES)
        .map(|_| {
            let mut sum = 0.0;
            for _ in 0..n {
                let idx = usize::try_from(rng.below(n as u64)).unwrap_or(0);
                sum += values[idx];
            }
            sum / (n as f64)
        })
        .collect();
    sims.sort_by(f64::total_cmp);
    sims[RESAMPLES * 975 / 1000]
}

fn t1_cap(solver_rates: &[f64], floor: f64) -> f64 {
    let s_mean = mean(solver_rates);
    let s_upper = bootstrap_mean_upper(solver_rates).max(s_mean);
    if s_mean <= floor {
        floor.min(s_upper)
    } else {
        s_upper
    }
}

#[test]
fn battles_26_to_29_hold_h1_h1b_h2_f1_f2_and_t1_under_horizon() {
    let matrix = load_matrix();
    let horizon_cat = catalogs_on(MovementPipeline::Horizon);
    let solver_cat = catalogs_on(MovementPipeline::Solver);

    for name in BATTLES {
        let battle = matrix
            .battles
            .iter()
            .find(|b| b.name == name)
            .unwrap_or_else(|| panic!("missing battle {name}"));

        let mut h_ov_sum = 0.0_f64;
        let mut h_ov_ticks = 0_u64;
        let mut s_ov_ticks = 0_u64;
        let mut h_shove_e = Vec::new();
        let mut s_shove_e = Vec::new();
        let mut h_m1 = [Vec::new(), Vec::new()];
        let mut h_m1_hi = [Vec::new(), Vec::new()];
        let mut s_m1 = [Vec::new(), Vec::new()];
        let mut s_m1_hi = [Vec::new(), Vec::new()];

        for &seed in &matrix.seeds {
            let (hc, hm) = play_metered(&matrix, battle, &horizon_cat, seed);
            let (sc, sm) = play_metered(&matrix, battle, &solver_cat, seed);

            for side in 0..2 {
                assert_eq!(
                    hm.sides[side].hold_moved_clean_ticks, 0,
                    "{name} seed {seed} side {side}: H-1 hold_moved_clean_ticks"
                );
                assert_eq!(
                    hm.sides[side].attack_left_band_ticks, 0,
                    "{name} seed {seed} side {side}: H-1b attack_left_band_ticks"
                );
                if side == 1 && name != "27_100_lings_vs_8_ultralisks" {
                    assert!(
                        hc.sides[side].shove_e <= 1e-12,
                        "{name} seed {seed} ranged defender side: D-SHOVE-E shove_e={}",
                        hc.sides[side].shove_e
                    );
                }
                h_m1[side].push(rate_per_1000(
                    hm.sides[side].reversals,
                    hm.sides[side].moving_ticks,
                ));
                h_m1_hi[side].push(rate_per_1000(
                    hm.sides[side].reversals_hi,
                    hm.sides[side].moving_ticks,
                ));
                s_m1[side].push(rate_per_1000(
                    sm.sides[side].reversals,
                    sm.sides[side].moving_ticks,
                ));
                s_m1_hi[side].push(rate_per_1000(
                    sm.sides[side].reversals_hi,
                    sm.sides[side].moving_ticks,
                ));
            }
            h_shove_e.push(hc.sides[0].shove_e + hc.sides[1].shove_e);
            s_shove_e.push(sc.sides[0].shove_e + sc.sides[1].shove_e);
            assert!(
                hc.enemy_overlap <= 0.005,
                "{name} seed {seed}: H-2 enemy_overlap={:.5}",
                hc.enemy_overlap
            );
            let h_crowd = hc.crowd.expect("invariant: ContactMeter populates crowd");
            let s_crowd = sc.crowd.expect("invariant: ContactMeter populates crowd");
            assert!(
                h_crowd.corrected_overlap <= 0.15,
                "{name} seed {seed}: F-2' max corrected_overlap={:.4} > 0.15",
                h_crowd.corrected_overlap
            );
            h_ov_sum += h_crowd.corrected_overlap;
            h_ov_ticks += u64::from(h_crowd.corrected_overlap_ticks);
            s_ov_ticks += u64::from(s_crowd.corrected_overlap_ticks);
        }

        let mean_ov = h_ov_sum / (matrix.seeds.len() as f64);
        assert!(
            mean_ov <= 0.10,
            "{name}: F-2' mean corrected_overlap={mean_ov:.4} > 0.10"
        );
        assert!(
            h_ov_ticks * 5 <= s_ov_ticks.max(1),
            "{name}: F-1' corrected_overlap_ticks {h_ov_ticks} > 20% of Solver's {s_ov_ticks}"
        );
        let h_shove_mean = mean(&h_shove_e);
        let s_shove_upper = bootstrap_mean_upper(&s_shove_e);
        assert!(
            h_shove_mean <= s_shove_upper + 1e-12,
            "{name}: H-S3 (A5.3) blue_shove_e + red_shove_e mean {h_shove_mean:.4} > Solver 95% upper {s_shove_upper:.4}"
        );
        for side in 0..2 {
            let hm = mean(&h_m1[side]);
            let sm = mean(&s_m1[side]);
            let m1_bound = t1_cap(&s_m1[side], 1.0);
            assert!(
                hm <= m1_bound + 1e-9,
                "{name} side {side}: T1 M1={hm:.2} > cap {m1_bound:.2} (Solver mean {sm:.2})"
            );
            let hm_hi = mean(&h_m1_hi[side]);
            let sm_hi = mean(&s_m1_hi[side]);
            let m1_hi_bound = t1_cap(&s_m1_hi[side], 0.25);
            assert!(
                hm_hi <= m1_hi_bound + 1e-9,
                "{name} side {side}: T1 M1-hi={hm_hi:.2} > cap {m1_hi_bound:.2} (Solver mean {sm_hi:.2})"
            );
        }
    }
}

/// WP9 & WP11 (`2026-11-28-unified-crowd-horizon`): `corridor` holds `T1` (`M1 == 0.00`,
/// `M1hi == 0.00`) and `fo_move_max <= 0.01` across seeds `1..=50`.
#[test]
fn corridor_holds_zero_t1_reversals_and_tight_moving_overlap_under_horizon() {
    use sim_fixtures::harness::report::{aggregate, number, parse_csv};
    use sim_fixtures::harness::{run_range, Family, RunOptions};

    let options = RunOptions::with_pipeline(MovementPipeline::Horizon)
        .expect("invariant: valid Horizon options");
    let rows = parse_csv(
        &run_range(Family::Corridor, (1, 50), false, 4, &options)
            .expect("invariant: corridor plays"),
    );
    assert_eq!(rows.len(), 50);
    let agg = aggregate("corridor", &rows);
    assert_eq!(
        agg.get("M1"),
        0.0,
        "corridor M1 must be 0.00 under Horizon: {agg:?}"
    );
    assert_eq!(
        agg.get("M1hi"),
        0.0,
        "corridor M1hi must be 0.00 under Horizon: {agg:?}"
    );
    let fo_move_max = rows
        .iter()
        .map(|r| number(r, "fo_move_max"))
        .fold(0.0_f64, f64::max);
    assert!(
        fo_move_max <= 0.01,
        "corridor fo_move_max={fo_move_max:.4} > 0.01"
    );
}

/// WP9 & WP11 (`2026-11-28-unified-crowd-horizon`): `deep-queue` holds `mean(fo_move_max) <= 0.02`,
/// `max(fo_move_max) <= 0.05`, `hard_failed == 0`, and known-answer pass rate within `Solver`'s
/// 95% Wilson interval (§6.4 noise rule) across seeds `1..=50`.
#[test]
fn deep_queue_holds_overlap_and_known_answer_parity_with_solver() {
    use sim_fixtures::harness::report::{aggregate, number, parse_csv, wilson};
    use sim_fixtures::harness::{run_range, Family, RunOptions};

    let h_opts = RunOptions::with_pipeline(MovementPipeline::Horizon)
        .expect("invariant: valid Horizon options");
    let s_opts = RunOptions::with_pipeline(MovementPipeline::Solver)
        .expect("invariant: valid Solver options");
    let h_rows = parse_csv(
        &run_range(Family::DeepQueue, (1, 50), false, 4, &h_opts)
            .expect("invariant: deep-queue plays under Horizon"),
    );
    let s_rows = parse_csv(
        &run_range(Family::DeepQueue, (1, 50), false, 4, &s_opts)
            .expect("invariant: deep-queue plays under Solver"),
    );
    assert_eq!(h_rows.len(), 50);
    let h_agg = aggregate("deep-queue", &h_rows);
    assert_eq!(
        h_agg.get("hard_failed"),
        0.0,
        "deep-queue hard checks failed: {h_agg:?}"
    );
    let fo_move_mean = mean(
        &h_rows
            .iter()
            .map(|r| number(r, "fo_move_max"))
            .collect::<Vec<_>>(),
    );
    let fo_move_max = h_rows
        .iter()
        .map(|r| number(r, "fo_move_max"))
        .fold(0.0_f64, f64::max);
    assert!(
        fo_move_mean <= 0.02,
        "deep-queue mean fo_move_max={fo_move_mean:.4} > 0.02"
    );
    assert!(
        fo_move_max <= 0.05,
        "deep-queue max fo_move_max={fo_move_max:.4} > 0.05"
    );
    let s_hits = u32::try_from(s_rows.iter().filter(|r| number(r, "answer") > 0.0).count())
        .expect("invariant: <= 50");
    let (_, s_low, _) = wilson(s_hits, 50);
    assert!(
        h_agg.get("answer_share") >= 100.0 * s_low,
        "deep-queue Horizon answer_share {:.1}% < Solver 95% lower {:.1}%",
        h_agg.get("answer_share"),
        100.0 * s_low
    );
}

/// WP9 & WP11 (`2026-11-28-unified-crowd-horizon`): `31_15_marauders_vs_15_stalkers` resolves
/// decisively (`end_tick < 1000`, one side `0`) across all 24 development seeds.
#[test]
fn battle_31_resolves_decisively_across_all_24_development_seeds() {
    let matrix = load_matrix();
    let battle = matrix
        .battles
        .iter()
        .find(|b| b.name == "31_15_marauders_vs_15_stalkers")
        .expect("invariant: battle 31 exists");
    let horizon_cat = catalogs_on(MovementPipeline::Horizon);
    let mut seeds = matrix.seeds.clone();
    let mut cand = 1_u64;
    while seeds.len() < 24 {
        if !seeds.contains(&cand) {
            seeds.push(cand);
        }
        cand += 1;
    }
    for seed in seeds {
        let mut run = BattleRun::new(battle, horizon_cat.clone(), seed, matrix.jitter_for(seed))
            .expect("invariant: battle 31 constructs");
        while !run.is_finished() {
            let diags = run.step();
            assert!(diags.is_empty(), "seed {seed}: {diags:?}");
        }
        let outcome = sim_fixtures::matchup::Outcome::of(&run);
        assert!(
            run.ticks_played() < battle.ticks,
            "Battle 31 seed {seed} timed out at tick {}: blue={} red={}",
            run.ticks_played(),
            outcome.blue,
            outcome.red
        );
        assert!(
            outcome.blue == 0 || outcome.red == 0,
            "Battle 31 seed {seed} ended without eliminating one side: {outcome:?}"
        );
    }
}
