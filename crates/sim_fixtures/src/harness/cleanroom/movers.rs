//! The `movers` scenes of plan `2026-12-20-cleanroom-movement` Amendment 18 (f): flyers, cliff
//! walkers and cliff jumpers.
//!
//! # Responsibility
//! [`build`] makes the seven scenes WP-C6b is judged on, each with its parameters' defaults:
//! - `m_air_wall`: 12 flyers cross a map split by a full-height wall and a two-level cliff band;
//! - `m_air_headon`: two groups of 12 flyers meet head on;
//! - `m_air_over_crowd`: 12 flyers cross over `choke`'s 40-unit ground choke while it runs
//!   (`{"flyers": false}` plays the same scene without them, for M-4);
//! - `m_air_anchor`: 8 ranged flyers attack a standing enemy group;
//! - `m_strafe`: 8 strafing flyers attack one target;
//! - `m_walk_cliff`: 4 cliff walkers (step 1) and 4 ground units go one level up, where the ramp
//!   is a 30-unit detour and a two-level cliff sits beside it;
//! - `m_jump_canyon`: 6 jumpers cross one- and two-level cliffs, up and down, on the shipped
//!   showcase canyon map.
//!
//! # How it fits
//! The scenes are [`Scene`] data like the prototype's ([`super::scenes`]); the world builder adds
//! their cliff levels, ramps and shipped map ([`super::world`]), and the runner measures them
//! with [`Watch::Movers`] ([`super::run`]). Every body is chosen from the type fixture by its
//! capability ([`TypeTable::first_with`]): a ranged flyer, a strafing flyer, a walker of step 1,
//! a jumper, and a ground unit with neither weapon nor cliff traversal.
//!
//! # Invariants
//! - A scene is a function of its parameters and the type fixture (and, for `m_jump_canyon`, the
//!   shipped canyon map file); spawn jitter comes from the prototype's generator.
//! - Every map is at most 90 × 40 cells but the canyon's (plan Amendment 18 (f)).

#![expect(
    clippy::many_single_char_names,
    reason = "the builders keep the prototype scenes' short names (p, n, m, b, x, y), as \
              `scenes.rs` does"
)]

use super::rng::Mulberry32;
use super::run::SceneResult;
use super::scenes::{
    as_f64, choke, point, seed_of, Builder, Command, MoverWatch, Params, Scene, SceneRamp, Watch,
};
use super::types::{TypeSpec, TypeTable};
use crate::harness::HarnessError;
use sim_map::RampDir;
use std::fmt::Write as _;

/// The names of the `movers` scenes.
pub const NAMES: [&str; 7] = [
    "m_air_wall",
    "m_air_headon",
    "m_air_over_crowd",
    "m_air_anchor",
    "m_strafe",
    "m_walk_cliff",
    "m_jump_canyon",
];

/// The shipped map `m_jump_canyon` plays on, under `assets/maps/`.
pub const CANYON_FILE: &str = "showcase_canyon.scmap.ron";

/// The scene `name` of the `movers` set with `params`.
///
/// # Errors
/// [`HarnessError::Scene`] for an unknown name or a capability the type fixture lacks.
pub fn build(name: &str, params: &Params, types: &TypeTable) -> Result<Scene, HarnessError> {
    match name {
        "m_air_wall" => air_wall(params, types),
        "m_air_headon" => air_headon(params, types),
        "m_air_over_crowd" => air_over_crowd(params, types),
        "m_air_anchor" => air_anchor(params, types),
        "m_strafe" => strafe(params, types),
        "m_walk_cliff" => walk_cliff(params, types),
        "m_jump_canyon" => jump_canyon(params, types),
        _ => Err(HarnessError::Scene("unknown movers scene")),
    }
}

/// The fixture's ranged flyer.
fn flyer(types: &TypeTable) -> Result<String, HarnessError> {
    types
        .first_with(TypeSpec::is_ranged_flyer)
        .map(str::to_owned)
}

/// The fixture's stationary target: no weapon, no speed.
fn target(types: &TypeTable) -> Result<String, HarnessError> {
    types
        .first_with(|t| t.speed == 0.0 && t.range == 0.0 && !t.air)
        .map(str::to_owned)
}

/// A scene whose units are done when they all stand, with nothing else watched.
fn standing(units: &[usize]) -> Watch {
    Watch::Movers(MoverWatch::standing(units))
}

/// M-1: flyers over a full-height wall (x 30..32) and a two-level cliff band (x 44..52).
fn air_wall(p: &Params, types: &TypeTable) -> Result<Scene, HarnessError> {
    let n = p.count("n", 12);
    let kind = flyer(types)?;
    let mut rng = Mulberry32::new(seed_of(p, 1));
    let mut b = Builder::new("m_air_wall", p, (80, 30), types);
    b.rect(30.0, 0.0, 32.0, 30.0);
    b.scene.levels.push(((44, 0, 52, 30), 2));
    let us = b.block(&kind, 0, n, (8.0, 15.0), 4, 1.2, Some(&mut rng))?;
    b.order(
        0,
        &us,
        Command::Move {
            to: point(70.0, 15.0),
        },
    );
    let watch = Watch::Movers(MoverWatch {
        path: us.clone(),
        ..MoverWatch::standing(&us)
    });
    Ok(b.finish(900, us, watch))
}

/// M-2: two groups of flyers of one owner, head on.
fn air_headon(p: &Params, types: &TypeTable) -> Result<Scene, HarnessError> {
    let n = p.count("n", 12);
    let kind = flyer(types)?;
    let mut rng = Mulberry32::new(seed_of(p, 1));
    let mut b = Builder::new("m_air_headon", p, (60, 40), types);
    let a = b.block(&kind, 0, n, (12.0, 20.0), 4, 1.2, Some(&mut rng))?;
    let c = b.block(&kind, 0, n, (45.0, 20.0), 4, 1.2, Some(&mut rng))?;
    b.order(
        0,
        &a,
        Command::Move {
            to: point(48.0, 20.0),
        },
    );
    b.order(
        0,
        &c,
        Command::Move {
            to: point(14.0, 20.0),
        },
    );
    let us: Vec<usize> = a.into_iter().chain(c).collect();
    let watch = standing(&us);
    Ok(b.finish(900, us, watch))
}

/// M-4: `choke`'s 40 ground units, and 12 flyers (added after them, so the ground units keep
/// their entity ids without the flyers) ordered at tick 60 across the gap while the crowd passes.
fn air_over_crowd(p: &Params, types: &TypeTable) -> Result<Scene, HarnessError> {
    let flyers = p.boolean("flyers", true);
    let mut scene = choke(&Params::none(), types)?;
    "m_air_over_crowd".clone_into(&mut scene.name);
    scene.params = p.clone();
    let ground: Vec<usize> = (0..scene.units.len()).collect();
    let mut b = Builder::resume(scene, types);
    let mut air = Vec::new();
    if flyers {
        let kind = flyer(types)?;
        let mut rng = Mulberry32::new(seed_of(p, 2));
        air = b.block(&kind, 0, 12, (27.0, 3.0), 4, 1.2, Some(&mut rng))?;
        b.order(
            60,
            &air,
            Command::Move {
                to: point(38.0, 29.0),
            },
        );
    }
    let us: Vec<usize> = ground.iter().copied().chain(air).collect();
    let watch = Watch::Movers(MoverWatch {
        digest: ground.clone(),
        ..MoverWatch::standing(&us)
    });
    Ok(b.finish(1500, us, watch))
}

/// M-2: ranged flyers attack-move onto a standing enemy group.
fn air_anchor(p: &Params, types: &TypeTable) -> Result<Scene, HarnessError> {
    let n = p.count("n", 8);
    let m = p.count("m", 6);
    let kind = flyer(types)?;
    let foe = target(types)?;
    let mut rng = Mulberry32::new(seed_of(p, 1));
    let mut b = Builder::new("m_air_anchor", p, (64, 40), types);
    for i in 0..m {
        let x = 40.0 + as_f64(i % 2) * 3.0;
        let y = 20.0 + (as_f64(i / 2) - 1.0) * 3.0;
        b.add(&foe, 1, x, y)?;
    }
    let us = b.block(&kind, 0, n, (10.0, 20.0), 4, 1.2, Some(&mut rng))?;
    b.order(
        0,
        &us,
        Command::AttackMove {
            to: point(41.0, 20.0),
        },
    );
    let watch = standing(&us);
    Ok(b.finish(900, us, watch))
}

/// M-3: strafing flyers attack one target; a strafe never stands, so the scene ends on time.
fn strafe(p: &Params, types: &TypeTable) -> Result<Scene, HarnessError> {
    let n = p.count("n", 8);
    let ticks = p.count("ticks", 500);
    let kind = types.first_with(TypeSpec::is_strafer)?.to_owned();
    let foe = target(types)?;
    let mut rng = Mulberry32::new(seed_of(p, 1));
    let mut b = Builder::new("m_strafe", p, (64, 40), types);
    let goal = b.add(&foe, 1, 40.0, 20.0)?;
    let us = b.block(&kind, 0, n, (10.0, 20.0), 4, 0.8, Some(&mut rng))?;
    b.order(0, &us, Command::Attack { target: goal });
    let until = u32::try_from(ticks).unwrap_or(u32::MAX);
    let watch = Watch::Movers(MoverWatch {
        until: Some(until),
        ..MoverWatch::standing(&us)
    });
    Ok(b.finish(until, us, watch))
}

/// M-5: walkers climb a one-level cliff (level 0 below y = 16, level 1 above) straight; ground
/// units take the ramp at x 29..33 (a 30-unit detour); the level-2 block at x 16..24,
/// y 16..20 makes a two-level cliff beside the one-level one.
fn walk_cliff(p: &Params, types: &TypeTable) -> Result<Scene, HarnessError> {
    let n = p.count("n", 4);
    let walker = types.first_with(|t| t.is_walker_of(1))?.to_owned();
    let walk = types
        .first_with(|t| t.speed > 0.0 && !t.air && t.cliff.is_none() && t.range == 0.0)?
        .to_owned();
    let mut rng = Mulberry32::new(seed_of(p, 1));
    let mut b = Builder::new("m_walk_cliff", p, (60, 30), types);
    b.scene.levels.push(((0, 16, 60, 30), 1));
    b.scene.levels.push(((16, 16, 24, 20), 2));
    for y in 14..16 {
        for x in 29..33 {
            b.scene.ramps.push(SceneRamp {
                cell: (x, y),
                low: 0,
                dir: RampDir::North,
            });
        }
    }
    let walkers = b.block(&walker, 0, n, (8.0, 8.0), 2, 1.6, Some(&mut rng))?;
    let ground = b.block(&walk, 0, n, (8.0, 4.0), 2, 1.2, Some(&mut rng))?;
    b.order(
        0,
        &walkers,
        Command::Move {
            to: point(8.5, 22.0),
        },
    );
    b.order(
        0,
        &ground,
        Command::Move {
            to: point(12.0, 24.0),
        },
    );
    let us: Vec<usize> = walkers.iter().chain(&ground).copied().collect();
    let watch = Watch::Movers(MoverWatch {
        path: walkers,
        ramp: Some((ground, 29.0)),
        small_steps: us.clone(),
        ..MoverWatch::standing(&us)
    });
    Ok(b.finish(1500, us, watch))
}

/// The jumpers' starts and goals on the canyon (world units, the decoded map's y): up one level
/// (1 → 2), down one (2 → 1), up two (1 → 3), down two (3 → 1), up one (2 → 3), and down one
/// twice (3 → 2 → 1). The first leg runs along row 26, where it meets the level-2 block's
/// south-west convex corner, whose bevel refuses every landing straight ahead: the regression of
/// B-426 (plan `2026-12-20-cleanroom-movement` Amendment 22 (c)), where the jumper's route must
/// lead it along the face to a seam it can land beyond.
const CANYON_LEGS: [((f64, f64), (f64, f64)); 6] = [
    ((23.5, 26.5), (31.5, 26.5)),
    ((33.5, 27.5), (42.5, 27.5)),
    ((26.5, 35.5), (31.5, 35.5)),
    ((31.5, 37.5), (40.5, 37.5)),
    ((26.5, 30.5), (31.5, 30.5)),
    ((32.5, 32.5), (40.5, 32.5)),
];

/// M-6: jumpers cross the canyon's central mesa, each on its own order.
fn jump_canyon(p: &Params, types: &TypeTable) -> Result<Scene, HarnessError> {
    let jumper = types.first_with(TypeSpec::is_jumper)?.to_owned();
    let mut b = Builder::new("m_jump_canyon", p, (64, 64), types);
    b.scene.map_file = Some(CANYON_FILE);
    let mut us = Vec::with_capacity(CANYON_LEGS.len());
    for &((x, y), (gx, gy)) in &CANYON_LEGS {
        let u = b.add(&jumper, 0, x, y)?;
        b.order(0, &[u], Command::Move { to: point(gx, gy) });
        us.push(u);
    }
    let watch = standing(&us);
    Ok(b.finish(900, us, watch))
}

/// The contact bars of the head-on and surround families (plan Amendment 6 (a)) that M-2 holds
/// air contact to: the surround family's overlap caps.
pub const MAX_OVERLAP: f64 = 0.50;
/// See [`MAX_OVERLAP`].
pub const MAX_ENEMY_OVERLAP: f64 = 0.10;
/// M-1: a flyer's path is at most this many times its straight distance.
pub const AIR_PATH_RATIO: f64 = 1.02;
/// M-5: a walker's path is at most this many times its straight distance.
pub const WALK_PATH_RATIO: f64 = 1.05;
/// M-5: wall penetration against each body's own step-class walls (A14-4's lattice figure).
pub const WALK_WALL_PEN: f64 = 0.025;
/// The reference of M-3 and M-6: the ticks each scene took under the polar-horizon movement code
/// this one replaced, recorded on the scenes' own draws on 2026-12-22, before that code was
/// deleted.
pub const REFERENCE_TICKS: [(&str, u32); 7] = [
    ("m_air_wall", 272),
    ("m_air_headon", 161),
    ("m_air_over_crowd", 267),
    ("m_air_anchor", 132),
    ("m_strafe", 500),
    ("m_walk_cliff", 368),
    ("m_jump_canyon", 77),
];
/// M-6: the cliff jumps of `m_jump_canyon` in the same reference run.
pub const REFERENCE_JUMPS: &str = "7";
/// M-3: a finished case takes at most this many times [`REFERENCE_TICKS`].
pub const TICK_RATIO: f64 = 1.15;

/// The verdict of criteria M-1 to M-7 (plan Amendment 18 (f)) on `chosen`, the set's results, one
/// line per criterion: `M-n pass|MISS <figures>`.
#[must_use]
pub fn verdict(chosen: &[SceneResult]) -> Vec<String> {
    let num = |r: Option<&SceneResult>, key: &str| r.and_then(|r| r.check(key));
    let mut out = Vec::new();
    let wall = find(chosen, "m_air_wall", "");
    let path = num(wall, "pathMax").unwrap_or(f64::MAX);
    out.push(line(
        "M-1",
        complete_ratio(wall, "arrived") && path <= AIR_PATH_RATIO,
        &format!("arrived={} pathMax={path}", text(wall, "arrived")),
    ));
    out.push(contact_line(chosen));
    out.push(tick_line(chosen));
    let crowd = find(chosen, "m_air_over_crowd", "\"flyers\":true").or_else(|| {
        chosen
            .iter()
            .find(|r| r.name == "m_air_over_crowd" && !r.params.contains("flyers"))
    });
    let alone = find(chosen, "m_air_over_crowd", "\"flyers\":false");
    let (d1, d2) = (text(crowd, "groundDigest"), text(alone, "groundDigest"));
    out.push(line(
        "M-4",
        !d1.is_empty() && d1 == d2,
        &format!("with={d1} without={d2}"),
    ));
    let walk = find(chosen, "m_walk_cliff", "");
    let (wpath, pen) = (
        num(walk, "pathMax").unwrap_or(f64::MAX),
        walk.map_or(f64::MAX, |r| r.row.wall_pen),
    );
    let big = num(walk, "bigSteps").unwrap_or(f64::MAX);
    out.push(line(
        "M-5",
        complete_ratio(walk, "arrived")
            && wpath <= WALK_PATH_RATIO
            && complete_ratio(walk, "rampTaken")
            && big == 0.0
            && pen <= WALK_WALL_PEN,
        &format!(
            "arrived={} pathMax={wpath} rampTaken={} bigSteps={big} wallPen={pen:.3}",
            text(walk, "arrived"),
            text(walk, "rampTaken")
        ),
    ));
    let jump = find(chosen, "m_jump_canyon", "");
    let j = text(jump, "jumps");
    let bad = num(jump, "badLandings").unwrap_or(f64::MAX);
    out.push(line(
        "M-6",
        complete_ratio(jump, "arrived") && j == REFERENCE_JUMPS && bad == 0.0,
        &format!(
            "arrived={} jumps={j} reference={REFERENCE_JUMPS} badLandings={bad}",
            text(jump, "arrived")
        ),
    ));
    let firm = chosen
        .iter()
        .all(|r| r.row.pushed_out == 0 && r.row.still_hold == 0.0);
    let pushed: u32 = chosen.iter().map(|r| r.row.pushed_out).sum();
    out.push(line(
        "M-7",
        firm,
        &format!("pushedOut={pushed} holdMoved=0 (no holder)"),
    ));
    out
}

/// The first result of `set` named `name` whose parameters contain `json`.
fn find<'a>(set: &'a [SceneResult], name: &str, json: &str) -> Option<&'a SceneResult> {
    set.iter()
        .find(|r| r.name == name && r.params.contains(json))
}

/// The text column `key` of `result`, empty when absent.
fn text(result: Option<&SceneResult>, key: &str) -> String {
    result
        .and_then(|r| r.text(key).map(str::to_owned))
        .unwrap_or_default()
}

/// Whether the `a/b` column `key` of `result` has `a == b`.
fn complete_ratio(result: Option<&SceneResult>, key: &str) -> bool {
    text(result, key)
        .split_once('/')
        .is_some_and(|(a, b)| a == b)
}

/// One verdict line: `id pass|MISS figures`.
fn line(id: &str, ok: bool, figures: &str) -> String {
    format!("{id} {} {figures}", if ok { "pass" } else { "MISS" })
}

/// M-2: the head-on and surround contact caps on `m_air_headon` and `m_air_anchor`.
fn contact_line(chosen: &[SceneResult]) -> String {
    let (mut ok, mut figures) = (true, String::new());
    for name in ["m_air_headon", "m_air_anchor"] {
        let Some(r) = find(chosen, name, "") else {
            ok = false;
            continue;
        };
        let row = &r.row;
        ok &= row.max_ov <= MAX_OVERLAP
            && row.enemy_ov <= MAX_ENEMY_OVERLAP
            && row.pushed_out == 0
            && row.still_hold == 0.0;
        let _ = write!(
            figures,
            "{name}: maxOv={:.3} ovBig={} enemyOv={:.3} pushedOut={} holdMoved={:.3}; ",
            row.max_ov, row.ov_big, row.enemy_ov, row.pushed_out, row.still_hold
        );
    }
    line("M-2", ok, &figures)
}

/// M-3: every case complete, none slower than [`TICK_RATIO`] times its [`REFERENCE_TICKS`].
fn tick_line(chosen: &[SceneResult]) -> String {
    let (mut ok, mut figures) = (true, String::new());
    for result in chosen {
        let reference = REFERENCE_TICKS
            .iter()
            .find(|(name, _)| *name == result.name)
            .map_or(0, |(_, ticks)| *ticks);
        let ratio = f64::from(result.ticks) / f64::from(reference.max(1));
        ok &= !result.timed_out && ratio <= TICK_RATIO;
        let _ = write!(
            figures,
            "{}{}={}/{reference} ({ratio:.2}); ",
            result.name, result.params, result.ticks
        );
    }
    line("M-3", ok, &figures)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_movers_scene_builds_and_chooses_its_bodies_by_capability() -> Result<(), HarnessError>
    {
        let types = TypeTable::load()?;
        for name in NAMES {
            let scene = build(name, &Params::none(), &types)?;
            assert!(!scene.units.is_empty(), "{name}");
            assert!(
                scene.map_file.is_some() || (scene.size.0 <= 90 && scene.size.1 <= 40),
                "{name}"
            );
        }
        let crowd = build("m_air_over_crowd", &Params::none(), &types)?;
        let alone = build(
            "m_air_over_crowd",
            &Params::none().flag("flyers", false),
            &types,
        )?;
        assert_eq!(crowd.units.len(), alone.units.len() + 12);
        assert_eq!(crowd.units[..alone.units.len()], alone.units[..]);
        Ok(())
    }
}
