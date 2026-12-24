//! Temporary trace of one stutter scene (not committed).
use sim_fixtures::harness::corpus::generate;
use sim_fixtures::harness::{Family, RunOptions, ScenePlay};

#[test]
fn zz_trace() {
    let seed: u64 = std::env::var("SEED").ok().and_then(|s| s.parse().ok()).unwrap_or(2);
    let scenario = generate(Family::Stutter, seed, false);
    println!("PARAMS {} ticks {}", scenario.params, scenario.ticks);
    for cue in &scenario.script {
        println!("CUE {cue:?}");
    }
    let mut play = ScenePlay::new(&scenario, &RunOptions::default()).expect("invariant: world");
    for t in 0..scenario.ticks {
        play.step();
        for (i, id) in play.ids.iter().enumerate() {
            let Some(e) = play.world.entities.get(id) else { continue };
            let g = e.cleanroom.give_way;
            println!(
                "T {t} u{i} {:?} x {:.3} y {:.3} vx {:.3} vy {:.3} mode {:?} given {} ref {} quiet {} stuck {} post {:?} arr {} grp {} spot {:?}",
                scenario.spawns[i].role,
                e.position.x.to_f32(), e.position.y.to_f32(),
                e.velocity.x.to_f32(), e.velocity.y.to_f32(),
                e.cleanroom.mode, g.given, g.refusing, g.quiet, g.stuck,
                g.post.map(|p| (p.x.to_f32(), p.y.to_f32())),
                e.cleanroom.arrived, e.cleanroom.group, e.cleanroom.travel.map(|t| (t.spot.x.to_f32(), t.spot.y.to_f32(), t.settled)),
            );
        }
    }
}

#[test]
fn zz_rows() {
    use sim_fixtures::harness::report::{number, parse_csv};
    use sim_fixtures::harness::run_range;
    let csv = run_range(Family::Stutter, (1, 20), false, 6, &RunOptions::default()).expect("invariant: plays");
    let mut total = 0.0;
    for row in parse_csv(&csv) {
        let short = number(&row, "stutter_short");
        total += short;
        if short > 0.0 || number(&row, "hard") != 1.0 || number(&row, "stutter_fire_late") > 0.0 {
            println!("ROW seed {} short {} late {} hard {} lag {} {}", row["seed"], short, number(&row, "stutter_fire_late"), number(&row, "hard"), number(&row, "stutter_lag_max"), row["params"]);
        }
    }
    println!("TOTAL short {total}");
}
