//! The scene sets of plan `2026-12-20-cleanroom-movement` §9.3: development, validation draws and
//! the adversarial list.
//!
//! # Responsibility
//! [`dev`] is `run.js`'s `DEV` (17 fixed cases), [`held`] its `held(seed, k)` (parameters drawn
//! from ranges never used while tuning, by the ported generator, so a seed gives the prototype's
//! cases to the bit) and [`tricky`] the adversarial list of CR-§7.1 (every `t_*` builder with its
//! defaults, plus the three parameter variants of `run.js`'s `TRICKY`).
//!
//! # How it fits
//! The runner ([`super::run`]) plays a set case by case. The seed tiers are the caller's
//! discipline: development and validation seed 20261219 are what WP-C0 runs; the test seeds
//! 9,700,001 and up are run once per frozen build at WP-C8 and never here, and no forbidden
//! held-out set is ever drawn.
//!
//! # Invariants
//! - [`held`] calls the generator in exactly the order `run.js` does (the object literal's
//!   fields left to right), so the drawn parameters equal the prototype's.

use super::rng::Mulberry32;
use super::scenes::Params;

/// One case of a set: a builder name and its parameters.
pub type Case = (&'static str, Params);

/// The prototype's default validation seed (`run.js sum held`), plan §9.3.
pub const VALIDATION_SEED: u64 = 20_261_219;

/// Cases per family that `run.js sum held` draws (`held(seed, 8)`).
pub const HELD_PER_FAMILY: usize = 8;

/// `run.js`'s `DEV`: the 17 fixed development cases.
#[must_use]
pub fn dev() -> Vec<Case> {
    vec![
        ("blocked", Params::none()),
        ("blocked", Params::none().text("state", "hold")),
        (
            "blocked",
            Params::none()
                .text("state", "attack")
                .text("kind", "attack"),
        ),
        ("blocked", Params::none().num("n", 5.0).num("off", 0.3)),
        ("blocked", Params::none().text("kind", "attack")),
        ("choke", Params::none()),
        ("choke", Params::none().num("n", 20.0).num("gapW", 1.75)),
        (
            "choke",
            Params::none()
                .num("n", 50.0)
                .num("gapW", 3.25)
                .num("len", 6.0),
        ),
        ("surround", Params::none()),
        ("surround", Params::none().flag("mortal", true)),
        ("firing", Params::none()),
        ("headon", Params::none()),
        ("headon", Params::none().flag("cross", true)),
        ("unreach", Params::none()),
        ("unreach", Params::none().text("type", "rifle")),
        ("fog", Params::none()),
        ("fog", Params::none().num("sight", 2.5).num("n", 8.0)),
    ]
}

/// The large-map scenes of P-1 (`bigmap.js`; [`super::bigmap`]): `big_choke` and `big_fog` with
/// their defaults (400 and 120 runners on the 256 × 256 canyon).
#[must_use]
pub fn big() -> Vec<Case> {
    vec![("big_choke", Params::none()), ("big_fog", Params::none())]
}

/// The flyer and cliff scenes of plan Amendment 18 (f) ([`super::movers`]) with their defaults,
/// and `m_air_over_crowd` once more without its flyers (M-4). With `seed`, every scene draws its
/// spawn jitter from it (the pre-registered test seed's once-only run, M-8).
#[must_use]
pub fn movers(seed: Option<u64>) -> Vec<Case> {
    let base = |p: Params| match seed {
        #[expect(
            clippy::cast_precision_loss,
            reason = "seeds are below 10^7, exact in f64"
        )]
        Some(s) => p.num("seed", s as f64),
        None => p,
    };
    let mut out: Vec<Case> = super::movers::NAMES
        .iter()
        .map(|&name| (name, base(Params::none())))
        .collect();
    out.insert(
        3,
        (
            "m_air_over_crowd",
            base(Params::none().flag("flyers", false)),
        ),
    );
    out
}

/// `run.js`'s `held(seed, k)`: `k` rounds of one drawn case per family, in family order.
#[must_use]
pub fn held(seed: u64, k: usize) -> Vec<Case> {
    let mut r = Mulberry32::new(seed);
    let mut out = Vec::with_capacity(k * 7);
    for _ in 0..k {
        out.push(("blocked", held_blocked(&mut r)));
        out.push(("choke", held_choke(&mut r)));
        out.push(("surround", held_surround(&mut r)));
        out.push(("firing", held_firing(&mut r)));
        out.push(("headon", held_headon(&mut r)));
        out.push(("unreach", held_unreach(&mut r)));
        out.push(("fog", held_fog(&mut r)));
    }
    out
}

/// `I(a, b)` as a parameter number.
#[expect(
    clippy::cast_precision_loss,
    reason = "draws are below 10^6 + 1, exact in f64"
)]
fn int(r: &mut Mulberry32, a: i64, b: i64) -> f64 {
    r.int(a, b) as f64
}

/// `pick(list)`; the lists are literals, never empty.
fn pick(r: &mut Mulberry32, list: &[&'static str]) -> &'static str {
    r.pick(list).copied().unwrap_or("runner")
}

fn held_blocked(r: &mut Mulberry32) -> Params {
    let n = int(r, 2, 7);
    let off = r.uniform(-0.6, 0.6);
    let gap = r.uniform(0.76, 1.3);
    let state = pick(r, &["idle", "hold"]);
    let kind = pick(r, &["runner", "blade", "lancer", "brute"]);
    let angle = r.uniform(-0.7, 0.7);
    Params::none()
        .num("n", n)
        .num("off", off)
        .num("gap", gap)
        .text("state", state)
        .text("type", kind)
        .num("angle", angle)
}

fn held_choke(r: &mut Mulberry32) -> Params {
    let n = int(r, 20, 50);
    let gap_w = r.uniform(1.6, 4.0);
    let cols = int(r, 8, 20);
    let len = r.uniform(0.5, 8.0);
    let kind = pick(r, &["runner", "rifle", "blade"]);
    let seed = int(r, 1, 1_000_000);
    Params::none()
        .num("n", n)
        .num("gapW", gap_w)
        .num("cols", cols)
        .num("len", len)
        .text("type", kind)
        .num("seed", seed)
}

fn held_surround(r: &mut Mulberry32) -> Params {
    let n = int(r, 40, 120);
    let m = int(r, 2, 8);
    let sp = r.uniform(2.6, 7.0);
    let kind = pick(r, &["runner", "blade"]);
    let seed = int(r, 1, 1_000_000);
    Params::none()
        .num("n", n)
        .num("m", m)
        .num("sp", sp)
        .text("type", kind)
        .num("seed", seed)
}

fn held_firing(r: &mut Mulberry32) -> Params {
    let n = int(r, 12, 45);
    let foes = int(r, 3, 10);
    let kind = pick(r, &["rifle", "lancer"]);
    let seed = int(r, 1, 1_000_000);
    Params::none()
        .num("n", n)
        .num("foesN", foes)
        .text("type", kind)
        .num("seed", seed)
}

fn held_headon(r: &mut Mulberry32) -> Params {
    let n = int(r, 8, 35);
    let cross = r.next_f64() < 0.5;
    let cols = int(r, 3, 8);
    let kind = pick(r, &["runner", "rifle", "blade"]);
    let kind_b = pick(r, &["runner", "slow", "blade"]);
    let seed = int(r, 1, 1_000_000);
    Params::none()
        .num("n", n)
        .flag("cross", cross)
        .num("cols", cols)
        .text("type", kind)
        .text("typeB", kind_b)
        .num("seed", seed)
}

fn held_unreach(r: &mut Mulberry32) -> Params {
    let kind = pick(r, &["runner", "rifle", "lancer"]);
    let ty = r.uniform(14.0, 26.0);
    Params::none().text("type", kind).num("ty", ty)
}

fn held_fog(r: &mut Mulberry32) -> Params {
    let sight = r.uniform(2.0, 10.0);
    let n = int(r, 1, 16);
    let kind = pick(r, &["runner", "rifle", "blade"]);
    let seed = int(r, 1, 1_000_000);
    Params::none()
        .num("sight", sight)
        .num("n", n)
        .text("type", kind)
        .num("seed", seed)
}

/// The cases of plan Amendments 11 (b) and 12 that `dev`, `tricky` and `held` lack
/// (`scenarios.js` with P-2's and P-3's parameters, `p3.js`'s worker scenes): `t_mixed` at both
/// gaps with the `hulk` types, `p2_follow` and `p2_patrol` (the prototype's six information
/// cases), and the three worker scenes.
#[must_use]
pub fn p23() -> Vec<Case> {
    vec![
        (
            "t_mixed",
            Params::none().num("gap", 1.4).text("big", "hulk50"),
        ),
        (
            "t_mixed",
            Params::none().num("gap", 1.8).text("big", "hulk75"),
        ),
        (
            "t_mixed",
            Params::none().num("gap", 1.4).text("big", "hulk75"),
        ),
        (
            "t_mixed",
            Params::none().num("gap", 1.8).text("big", "brute"),
        ),
        ("p2_follow", Params::none()),
        ("p2_follow", Params::none().text("type", "blade")),
        (
            "p2_follow",
            Params::none().num("n", 12.0).text("type", "rifle"),
        ),
        ("p2_patrol", Params::none()),
        ("p2_patrol", Params::none().text("type", "blade")),
        (
            "p2_patrol",
            Params::none().num("n", 24.0).text("type", "rifle"),
        ),
        ("choke", Params::none().text("type", "worker")),
        (
            "headon",
            Params::none()
                .text("type", "worker")
                .text("typeB", "worker"),
        ),
        ("p2_patrol", Params::none().text("type", "worker")),
    ]
}

/// The adversarial list: `run.js`'s `TRICKY` (every `t_*` builder with its defaults, in
/// `scenarios.js` order), then its three parameter variants (plan Amendment 6 (a), (f)):
/// `t_xcross {"n":40,"cols":5}`, `t_xcross {"n":12,"typeB":"brute"}` and
/// `t_overtake_push {"w":4,"n":20}`.
#[must_use]
pub fn tricky() -> Vec<Case> {
    let mut out: Vec<Case> = super::scenes::NAMES
        .iter()
        .filter(|name| name.starts_with("t_"))
        .map(|&name| (name, Params::none()))
        .collect();
    out.push(("t_xcross", Params::none().num("n", 40.0).num("cols", 5.0)));
    out.push((
        "t_xcross",
        Params::none().num("n", 12.0).text("typeB", "brute"),
    ));
    out.push((
        "t_overtake_push",
        Params::none().num("w", 4.0).num("n", 20.0),
    ));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::cleanroom::scenes::Value;

    #[test]
    fn dev_is_the_prototypes_seventeen_cases() {
        let cases = dev();
        assert_eq!(cases.len(), 17);
        let families: Vec<&str> = cases.iter().map(|(n, _)| *n).collect();
        assert_eq!(families.iter().filter(|n| **n == "blocked").count(), 5);
        assert_eq!(families.iter().filter(|n| **n == "choke").count(), 3);
        assert_eq!(cases[6].1.to_json(), r#"{"n":20,"gapW":1.75}"#);
    }

    /// `node -e "console.log(JSON.stringify(require('./run.js').held(20261219, 1)))"` in
    /// `tools/prototypes/movement/` on Node.js v20.19.2 (2026-12-20), committed verbatim.
    const HELD_20261219_ROUND_1: [&str; 7] = [
        r#"{"n":6,"off":-0.4121299372985959,"gap":0.9838361311284826,"state":"hold","type":"brute","angle":0.08785551046021278}"#,
        r#"{"n":27,"gapW":2.932231143116951,"cols":14,"len":3.57020804611966,"type":"rifle","seed":151452}"#,
        r#"{"n":46,"m":7,"sp":5.599037515744567,"type":"blade","seed":195611}"#,
        r#"{"n":31,"foesN":8,"type":"rifle","seed":298355}"#,
        r#"{"n":16,"cross":true,"cols":8,"type":"blade","typeB":"blade","seed":431920}"#,
        r#"{"type":"rifle","ty":20.133905415423214}"#,
        r#"{"sight":6.319944666698575,"n":15,"type":"blade","seed":56123}"#,
    ];

    #[test]
    fn held_draws_the_prototypes_parameters_to_the_bit() {
        let cases = held(VALIDATION_SEED, 1);
        let families: Vec<&str> = cases.iter().map(|(n, _)| *n).collect();
        assert_eq!(
            families,
            ["blocked", "choke", "surround", "firing", "headon", "unreach", "fog"]
        );
        for ((_, params), expected) in cases.iter().zip(HELD_20261219_ROUND_1) {
            assert_eq!(params.to_json(), expected);
        }
        let off = match cases[0].1 .0.get(1).map(|(_, v)| v.clone()) {
            Some(Value::Num(off)) => off,
            _ => f64::NAN,
        };
        assert_eq!(off.to_bits(), (-0.412_129_937_298_595_9_f64).to_bits());
    }

    #[test]
    fn held_with_k_rounds_has_seven_cases_per_round() {
        assert_eq!(held(VALIDATION_SEED, HELD_PER_FAMILY).len(), 56);
        assert_eq!(held(1, 0).len(), 0);
    }

    #[test]
    fn tricky_lists_every_adversarial_builder_and_the_three_variants() {
        let cases = tricky();
        assert_eq!(cases.len(), 15 + 3);
        assert_eq!(cases[0].0, "t_pocket");
        assert_eq!(cases[14].0, "t_xcross");
        // `run.js`'s `TRICKY` variants, in its order and with its JSON.
        let variants: Vec<(&str, String)> =
            cases[15..].iter().map(|(n, p)| (*n, p.to_json())).collect();
        assert_eq!(
            variants,
            [
                ("t_xcross", r#"{"n":40,"cols":5}"#.to_owned()),
                ("t_xcross", r#"{"n":12,"typeB":"brute"}"#.to_owned()),
                ("t_overtake_push", r#"{"w":4,"n":20}"#.to_owned()),
            ]
        );
    }
}
