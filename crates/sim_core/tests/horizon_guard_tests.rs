//! The guards of plan `docs/plans/2026-11-28-unified-crowd-horizon.md` Amendment 7, `WP18`, with
//! the bars the orchestrator's note on `WP14` (§11.13) restated.
//!
//! # Responsibility
//! Plays matrix battles on the 24 development seeds (the matrix's seeds of record and the first
//! positive integers that are not, as `matchup_trace --seeds 20` plays them) and asserts:
//! 1. **Zergling engagement.** Battle 26's zerglings under `Horizon` keep the restated
//!    no-regression floor of Amendment 30 (§34): after B-18 (the Colossus' second sweep strike)
//!    `Horizon` engages less than `Solver` there, a shortfall filed as B-313, so the relative bar
//!    (`Solver`'s per-seed mean less its 95 % bootstrap half-width) is suspended until B-313 is
//!    fixed. The floor was restated to trial K′'s figures when rule `D-H11′` landed (owner's
//!    answer Q0200 (a), §34 item 5). The test still plays `Solver` and prints both pipelines'
//!    means and `Solver`'s lower bound, so the gap stays visible. Battle 27's zerglings keep the restated no-regression
//!    floor (§11.13 (1)). Both battles' floors were restated under Q0190 (a) when rule `D-H29`
//!    (an automatic choice takes a top-rank candidate in weapon reach first) landed (§62.8).
//! 2. **Target switches.** Zergling switches per run stay within the restated caps of battles 26
//!    to 29 (§11.13 (2)), and every switch of a zergling to an enemy other than the nearest living
//!    one is one the two sanctioned mechanisms make: a full-ring spill (B-192) or a re-pick by
//!    automatic targeting. Both write the target left behind into `MovementMemory::left_target`
//!    (`D-H7e`), so after such a switch the field is set and names another enemy than the new
//!    target. Both can act on one tick (a re-pick, then a spill from the re-picked target, which
//!    writes the field again), so the guard cannot require it to name the target seen before the
//!    tick; it catches a third mechanism on any unit that has not spilled or been re-picked yet.
//! 3. **Time-outs.** No matrix battle times out under `Horizon` on a seed where `Solver` resolves
//!    it, beyond the runs listed in [`KNOWN_HORIZON_TIMEOUTS`].
//!
//! # How it fits
//! Runs through `sim_fixtures::matchup::BattleRun` and `sim_fixtures::trace::BattleTrace`, the
//! code the matrix test and `matchup_trace` use, so its figures are the matrix meter's. Slow (a few
//! hundred battles), so the gate catalog runs it in the `package` and `full` tiers.
//!
//! # Invariants
//! - Development seeds only; no acceptance or held-out seed is played.
//! - Every bar is a fixed, recorded figure or is computed from `Solver`'s runs in the same test.

#![allow(
    clippy::expect_used,
    clippy::panic,
    clippy::cast_precision_loss,
    clippy::too_many_lines
)]

use sim_core::catalog::{ContactRules, MovementPipeline, RuntimeCatalogs};
use sim_core::SimWorld;
use sim_fixtures::harness::corpus::SplitMix64;
use sim_fixtures::harness::report::RESAMPLES;
use sim_fixtures::matchup::{Battle, BattleRun, Matrix, Outcome};
use sim_fixtures::trace::BattleTrace;
use sim_types::{AttackOrigin, EntityId, UnitOrder};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// Battle 26's zergling engaged share floor under `Horizon`: set by Amendment 30 (§34) at the
/// `b18-build` figure, 0.33723, to four places, and restated by the owner's answer Q0200 (a)
/// (plan `2026-11-28-unified-crowd-horizon` §34 item 5, evidence §10.47) to trial K′'s figure,
/// 0.33446, to four places, when rule `D-H11′` landed: a ranged chase keeps its target as
/// 5.0.14 does, and the trace (seed 3,203,386,110, tick 20) shows a colossus keeping a zergling
/// it chases out of reach where it used to re-sort to the nearest, not a zergling stall. B-18's
/// second sweep strike leaves `Horizon` below `Solver`'s bootstrap lower bound on this battle;
/// that shortfall is B-313, and when it is fixed the relative bar returns. Restated again under
/// Q0190 (a) to trial U's figure, 0.326435, to four places, when rule `D-H29` landed (plan §62.8,
/// evidence §10.74): an automatic choice takes a top-rank zergling in weapon reach before one
/// outside it, as 5.0.14's acquisition search does, so the colossi fire on the zerglings beside
/// them instead of turning to chase a farther one (seed 1, tick 6: colossus #103 takes #70 in
/// reach over #49 out of reach); the colossi win more runs and the zerglings engage less.
const BATTLE_26_ENGAGED_FLOOR: f64 = 0.3264;

/// Battle 26's zergling strikes per 1,000 live unit-ticks floor under `Horizon`: set by
/// Amendment 30 (§34) at the `b18-build` figure, 28.7006, to two places, and restated by the
/// owner's answer Q0200 (a) (plan `2026-11-28-unified-crowd-horizon` §34 item 5, evidence
/// §10.47) to trial K′'s figure, 28.3964, to two places, when rule `D-H11′` landed (the colossi
/// keep out-of-reach chases as 5.0.14 does; see [`BATTLE_26_ENGAGED_FLOOR`]); the gap to
/// `Solver` is B-313. Restated under Q0190 (a) to trial U's figure, 27.7737, to two places, when
/// rule `D-H29` landed (plan §62.8, evidence §10.74; see [`BATTLE_26_ENGAGED_FLOOR`]).
const BATTLE_26_STRIKES_FLOOR: f64 = 27.77;

/// Battle 27's zergling engaged share floor: H14e's development figure, 0.176811, to four
/// places (§11.13 (1)), restated under Q0190 (a) to trial U's figure, 0.070494 (ratio of sums
/// over the 24 runs), to four places, when rule `D-H29` landed (plan §62.8, evidence §10.74, with
/// §10.73's decomposition): an ultralisk takes a zergling inside its cleave reach before a farther
/// one of the same rank, as 5.0.14's acquisition search does (seed 1, tick 77: ultralisk #107
/// takes #100 in reach over #95 out of reach). The ultralisks stop walking past the zerglings
/// beside them and strike them instead, so the ring the engaged share counts dies sooner and the
/// fight ends about 136 ticks earlier; no run stalls and the zerglings still lose every seed.
const BATTLE_27_ENGAGED_FLOOR: f64 = 0.0704;

/// Battle 27's zergling strikes per 1,000 live unit-ticks floor: H14e's 17.6285, to two places,
/// restated by Amendment 18 `WP50` to 17.54 (plan `2026-11-28-unified-crowd-horizon` §22.14,
/// evidence §10.23): under `D-H7r′` the call for help recruits attack-moving zerglings onto the
/// ultralisk that struck their ally, and their strikes fall to 17.544 (−0.5 %); no run
/// shows a stall and the zerglings still lose every seed as the claim says. Restated under
/// Q0190 (a) to trial U's figure, 7.5476, to two places, when rule `D-H29` landed (plan §62.8,
/// evidence §10.74; see [`BATTLE_27_ENGAGED_FLOOR`]).
const BATTLE_27_STRIKES_FLOOR: f64 = 7.54;

/// Zergling target switches per run, the mean over the development seeds, may not exceed H14e's
/// figures (§11.13 (2)), restated by Amendment 18 `WP50` (plan `2026-11-28-unified-crowd-horizon`
/// §22.14, evidence §10.23) to the figures under `D-H7s′` and `D-H7r′`: the call for help now
/// recruits attack-moving zerglings onto the enemy that struck their ally, which adds switches
/// (26: 126.71 → 173.13, 27: 190.5 → 198.67, 28: 1,012.55 → 1,099.42, 29: 1,220.25 → 1,288.5;
/// `D-H7s′` alone moves 29 to 1,266.04 and lowers 26 and 28); every non-nearest switch is still a
/// spill or a re-pick (the classification below), and no run shows a stall.
const SWITCH_CAPS: [(&str, f64); 4] = [
    ("26_100_lings_vs_6_colossi", 173.13),
    ("27_100_lings_vs_8_ultralisks", 198.67),
    ("28_100_lings_vs_10_immortals", 1_099.42),
    ("29_100_lings_vs_12_stalkers", 1_288.5),
];

/// Runs on which `Horizon` times out where `Solver` resolves, as measured on the tree that wrote
/// this guard (Amendment 7 `WP18`): battle 21's lurker against six marines and battle 38b's
/// marines against zerglings, which `Solver` itself leaves unresolved on most seeds (13 and 17 of
/// 24), and battle 33's seed 1 (the third review's seed-18 photo finish moved to seed 1 by
/// `WP14`). They are reported to the orchestrator; the guard fails on any run outside the list.
/// Amendment 18 `WP50` (plan `2026-11-28-unified-crowd-horizon` §22.14, evidence §10.23) adds
/// three under `D-H7r′`, the call for help to attack-movers, which moves both pipelines: battle
/// 33's seed 7 ends on the clock with 2 marines and 1 zealot still fighting (last shot at tick
/// 495; no stall flag), and on battle 38b's seeds 2 and 20 `Solver` now resolves the fight that
/// `Horizon`, as on every seed, leaves with the unarmed Infestor analogue out of the holding
/// marines' reach. Restated by Amendment 21 `WP60` (plan `2026-11-28-unified-crowd-horizon`
/// §25.4, evidence §10.28): under `D-B295` an attack that movement ends takes its
/// `current_target` with it, so the marines whose attacks on the burrowed Lurker end walk on as
/// plain walkers on both pipelines; battle 21's `Horizon` time-outs where `Solver` resolves fall
/// from ten seeds to four (1, 8, 12, 16, 21 and 22 leave the list, none joins it). In every
/// battle-21 time-out the surviving marines stand idle and the Lurker stays concealed and
/// undetected, so they have no target they can engage (§25.11).
/// Restated by the owner's answer Q0200 (a) (plan `2026-11-28-unified-crowd-horizon` §34 item 5,
/// §32.9 (i), evidence §10.47) when rule `D-H11′` landed, as §32.9 (i) predicted and §31.14
/// traced: battle 33's seeds 4, 20 and 3,203,386,110 end on the clock with both sides still
/// fighting (survivors 2 against 1, 3 against 1 and 1 against 1; the last marine shot at ticks
/// 493, 493 and 499 and the last zealot swing at ticks 492, 485 and 488 of 500; no stall), a
/// zealot analogue closing on the last marines in the final ticks; and seed 7's clock end
/// becomes decisive (the zealots win on tick 440), so it leaves the list.
const KNOWN_HORIZON_TIMEOUTS: [(&str, u64); 17] = [
    ("21_lurker_vs_6_marines", 3),
    ("21_lurker_vs_6_marines", 6),
    ("21_lurker_vs_6_marines", 14),
    ("21_lurker_vs_6_marines", 33),
    ("33_24_marines_vs_12_zealots", 1),
    ("33_24_marines_vs_12_zealots", 4),
    ("33_24_marines_vs_12_zealots", 20),
    ("33_24_marines_vs_12_zealots", 3_203_386_110),
    ("38b_marines_beat_zerglings_without_fungal", 1),
    ("38b_marines_beat_zerglings_without_fungal", 2),
    ("38b_marines_beat_zerglings_without_fungal", 6),
    ("38b_marines_beat_zerglings_without_fungal", 7),
    ("38b_marines_beat_zerglings_without_fungal", 12),
    ("38b_marines_beat_zerglings_without_fungal", 15),
    ("38b_marines_beat_zerglings_without_fungal", 16),
    ("38b_marines_beat_zerglings_without_fungal", 20),
    ("38b_marines_beat_zerglings_without_fungal", 3_203_386_110),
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

/// The 24 development seeds: the matrix's seeds of record, then the first positive integers that
/// are not seeds of record.
fn development_seeds(matrix: &Matrix) -> Vec<u64> {
    let mut seeds = matrix.seeds.clone();
    let mut candidate = 1_u64;
    while seeds.len() < 24 {
        if !seeds.contains(&candidate) {
            seeds.push(candidate);
        }
        candidate += 1;
    }
    seeds
}

fn battle<'a>(matrix: &'a Matrix, name: &str) -> &'a Battle {
    matrix
        .battles
        .iter()
        .find(|b| b.name == name)
        .unwrap_or_else(|| panic!("invariant: battle {name} exists"))
}

/// One blue (zergling) side's totals over a run: engaged and live unit-ticks, strikes released
/// and target switches as the trace counts them.
#[derive(Default, Clone, Copy)]
struct BlueTotals {
    engaged: u64,
    live: u64,
    strikes: u64,
    switches: u64,
}

impl BlueTotals {
    fn engaged_share(self) -> f64 {
        self.engaged as f64 / self.live.max(1) as f64
    }

    fn strikes_per_1000(self) -> f64 {
        1_000.0 * self.strikes as f64 / self.live.max(1) as f64
    }
}

/// The automatic attack target of `id`'s front order, if any.
fn acquired_target(world: &SimWorld, id: EntityId) -> Option<EntityId> {
    match world.entities.get(&id)?.order_queue.front() {
        Some(UnitOrder::AttackTarget {
            target,
            origin: AttackOrigin::Acquired,
        }) => Some(*target),
        _ => None,
    }
}

/// Whether `target` is the living red unit nearest to `id` (centre to centre, ties to the lower
/// id), in `world`.
fn is_nearest_enemy(world: &SimWorld, id: EntityId, red: &[EntityId], target: EntityId) -> bool {
    let Some(at) = world.entities.get(&id).map(|e| e.position) else {
        return true;
    };
    let nearest = red
        .iter()
        .filter_map(|&r| {
            let e = world.entities.get(&r).filter(|e| e.is_alive())?;
            let d = sim_core::movement::checked_distance(at, e.position)?;
            Some((d, r))
        })
        .min();
    nearest.is_none_or(|(_, r)| r == target)
}

/// Plays `battle` on `seed` under `catalogs`, tracing blue's totals. When `classify` is set, also
/// checks every blue switch from one living enemy to another that is not the nearest: the unit's
/// `left_target` must name the target it left. Returns the totals and whether the run timed out.
fn play_traced(
    matrix: &Matrix,
    battle: &Battle,
    catalogs: &RuntimeCatalogs,
    seed: u64,
    classify: bool,
) -> (BlueTotals, bool) {
    let mut run = BattleRun::new(battle, catalogs.clone(), seed, matrix.jitter_for(seed))
        .expect("invariant: battle constructs");
    let mut trace = BattleTrace::new(&run.world, &run.blue, &run.red).expect("trace starts");
    let mut before: BTreeMap<EntityId, EntityId> = BTreeMap::new();
    while !run.is_finished() {
        let diags = run.step();
        assert!(
            diags.is_empty(),
            "{} seed {seed} tick {}: diagnostics {diags:?}",
            battle.name,
            run.ticks_played()
        );
        trace.record(&run.world).expect("trace records");
        if classify {
            for &id in &run.blue {
                let now = acquired_target(&run.world, id);
                if let (Some(old), Some(new)) = (before.get(&id).copied(), now) {
                    let old_alive = run
                        .world
                        .entities
                        .get(&old)
                        .is_some_and(sim_core::Entity::is_alive);
                    if old != new && old_alive && !is_nearest_enemy(&run.world, id, &run.red, new) {
                        let left = run.world.entities[&id].movement.left_target;
                        assert!(
                            left.is_some() && left != Some(new),
                            "{} seed {seed} tick {}: unit {id:?} switched {old:?} -> {new:?} \
                             (not the nearest enemy) by neither a spill nor a re-pick \
                             (left_target {left:?})",
                            battle.name,
                            run.ticks_played()
                        );
                    }
                }
                match now {
                    Some(target) => {
                        before.insert(id, target);
                    }
                    None => {
                        before.remove(&id);
                    }
                }
            }
        }
    }
    let mut totals = BlueTotals::default();
    for tick in trace.ticks() {
        let blue = &tick.teams[0];
        totals.engaged += u64::from(blue.engaged());
        totals.live += u64::from(blue.alive);
        totals.strikes += u64::from(blue.shots_released);
        totals.switches += u64::from(blue.target_switches);
    }
    let outcome = Outcome::of(&run);
    let timed_out = outcome.blue > 0 && outcome.red > 0;
    (totals, timed_out)
}

fn mean(values: &[f64]) -> f64 {
    values.iter().sum::<f64>() / (values.len().max(1) as f64)
}

/// `Solver`'s per-seed mean of `values` less its 95 % bootstrap half-width (2.5th percentile of
/// `RESAMPLES` resampled means, `SplitMix64::new(7)`).
fn bootstrap_lower(values: &[f64]) -> f64 {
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
    sims[RESAMPLES * 25 / 1000]
}

/// Guard 1, battle 26 (§34): the zerglings' mean engaged share and strikes per 1,000 unit-ticks
/// under `Horizon` over the development seeds are not below the restated floors, and no run
/// times out. `Solver` is played on the same seeds and its means and bootstrap lower bounds are
/// printed beside `Horizon`'s, so the B-313 gap stays visible.
#[test]
fn battle_26_zerglings_keep_the_restated_floor() {
    let matrix = load_matrix();
    let b = battle(&matrix, "26_100_lings_vs_6_colossi");
    let (horizon, solver) = (
        catalogs_on(MovementPipeline::Horizon),
        catalogs_on(MovementPipeline::Solver),
    );
    let mut s_eng = Vec::new();
    let mut s_str = Vec::new();
    let mut h_eng = Vec::new();
    let mut h_str = Vec::new();
    for seed in development_seeds(&matrix) {
        let (s, _) = play_traced(&matrix, b, &solver, seed, false);
        s_eng.push(s.engaged_share());
        s_str.push(s.strikes_per_1000());
        let (h, timed_out) = play_traced(&matrix, b, &horizon, seed, false);
        assert!(!timed_out, "battle 26 seed {seed} timed out under Horizon");
        h_eng.push(h.engaged_share());
        h_str.push(h.strikes_per_1000());
    }
    let (eng_bar, str_bar) = (bootstrap_lower(&s_eng), bootstrap_lower(&s_str));
    eprintln!(
        "battle 26: Horizon engaged {:.5} strikes {:.4}; Solver engaged {:.5} (lower {eng_bar:.5}) \
         strikes {:.4} (lower {str_bar:.4})",
        mean(&h_eng),
        mean(&h_str),
        mean(&s_eng),
        mean(&s_str)
    );
    assert!(
        mean(&h_eng) >= BATTLE_26_ENGAGED_FLOOR,
        "battle 26 engaged share {} below {BATTLE_26_ENGAGED_FLOOR}",
        mean(&h_eng)
    );
    assert!(
        mean(&h_str) >= BATTLE_26_STRIKES_FLOOR,
        "battle 26 strikes {} below {BATTLE_26_STRIKES_FLOOR}",
        mean(&h_str)
    );
}

/// Guards 1 and 2, battle 27 (§11.13): the restated no-regression floor on engaged share and
/// strikes (ratios of sums over the 24 runs, as the evidence states them), the switch cap, and
/// the switch classification.
#[test]
fn battle_27_zerglings_keep_the_restated_floor_and_switch_cap() {
    let matrix = load_matrix();
    let b = battle(&matrix, "27_100_lings_vs_8_ultralisks");
    let horizon = catalogs_on(MovementPipeline::Horizon);
    let mut total = BlueTotals::default();
    let mut switches = Vec::new();
    for seed in development_seeds(&matrix) {
        let (t, _) = play_traced(&matrix, b, &horizon, seed, true);
        total.engaged += t.engaged;
        total.live += t.live;
        total.strikes += t.strikes;
        switches.push(t.switches as f64);
    }
    assert!(
        total.engaged_share() >= BATTLE_27_ENGAGED_FLOOR,
        "battle 27 engaged share {} below {BATTLE_27_ENGAGED_FLOOR}",
        total.engaged_share()
    );
    assert!(
        total.strikes_per_1000() >= BATTLE_27_STRIKES_FLOOR,
        "battle 27 strikes {} below {BATTLE_27_STRIKES_FLOOR}",
        total.strikes_per_1000()
    );
    let cap = SWITCH_CAPS[1].1;
    assert!(
        mean(&switches) <= cap,
        "battle 27 switches per run {} above {cap}",
        mean(&switches)
    );
}

/// Guard 2, battles 26, 28 and 29: zergling switches per run within the restated caps, every
/// non-nearest switch classified, and battles 28 and 29 won on every seed (B-192 stays fixed).
#[test]
fn battles_26_28_29_zerglings_keep_their_switch_caps() {
    let matrix = load_matrix();
    let horizon = catalogs_on(MovementPipeline::Horizon);
    for (name, cap) in [SWITCH_CAPS[0], SWITCH_CAPS[2], SWITCH_CAPS[3]] {
        let b = battle(&matrix, name);
        let mut switches = Vec::new();
        for seed in development_seeds(&matrix) {
            let (t, timed_out) = play_traced(&matrix, b, &horizon, seed, true);
            assert!(!timed_out, "{name} seed {seed} timed out under Horizon");
            switches.push(t.switches as f64);
        }
        assert!(
            mean(&switches) <= cap,
            "{name} switches per run {} above {cap}",
            mean(&switches)
        );
    }
}

/// Guard 3: no matrix battle times out under `Horizon` on a development seed where `Solver`
/// resolves it, beyond [`KNOWN_HORIZON_TIMEOUTS`]. `Solver` is played only where `Horizon` timed
/// out.
#[test]
fn no_battle_times_out_under_horizon_where_solver_resolves_it() {
    let matrix = load_matrix();
    let (horizon, solver) = (
        catalogs_on(MovementPipeline::Horizon),
        catalogs_on(MovementPipeline::Solver),
    );
    let seeds = development_seeds(&matrix);
    let mut new_timeouts = Vec::new();
    for b in &matrix.battles {
        for &seed in &seeds {
            let (_, h_out) = play_traced(&matrix, b, &horizon, seed, false);
            if !h_out {
                continue;
            }
            let (_, s_out) = play_traced(&matrix, b, &solver, seed, false);
            if !s_out && !KNOWN_HORIZON_TIMEOUTS.contains(&(b.name.as_str(), seed)) {
                new_timeouts.push((b.name.clone(), seed));
            }
        }
    }
    assert!(
        new_timeouts.is_empty(),
        "Horizon times out where Solver resolves: {new_timeouts:?}"
    );
}
