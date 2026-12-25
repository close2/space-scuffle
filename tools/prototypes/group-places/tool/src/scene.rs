//! Staged movement scenes, shared by the client recorder and the headless sweep.
#![allow(missing_docs)]
use sim_core::SimWorld;
use sim_types::*;
use std::io::Write;

#[derive(Clone)]
pub enum Ord {
    Move(f64, f64),
    AMove(f64, f64),
    Attack(usize),
    Hold,
    Harvest(u32),
}
pub struct Unit {
    pub slug: &'static str,
    pub owner: u8,
    pub x: f64,
    pub y: f64,
    pub deg: i32,
    pub hp: Option<i32>,
    pub group: char,
}
#[derive(Default)]
pub struct Scene {
    pub units: Vec<Unit>,
    pub orders: Vec<(u32, u8, Vec<usize>, Ord)>,
    pub ticks: u32,
}
pub const NAMES: &[&str] = &[
    "small25", "small25s", "large25", "large25s", "cross", "headon", "twoturn", "stop", "rally", "rowback", "rowback1", "kite",
    "hall_full", "crowd100", "mixed", "amove_stop", "amove_row",
    "line_open", "line_hall", "line_move", "ramp_pass", "ramp_pass0", "ramp_second",
    "ramp_top", "ramp_top16", "ramp_mouth", "ramp_narrow", "ramp_side", "ramp_amove", "ramp_empty", "air_stop", "air_rally", "air_row", "air_crowd",
    "gp_plain", "gp_matriarch", "gp_many_plain", "gp_many", "gp_two", "gp_three", "gp_wall", "gp_wall_plain", "gp_hall", "gp_join", "gp_join_plain", "gp_lead",
    "gp_fight", "gp_fight_plain",
    "melee_open", "melee_corridor", "melee_narrow", "melee_wall", "mantis_open", "ring_short", "ring_long",
];
struct Rng(u64);
impl Rng {
    fn f(&mut self) -> f64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((self.0 >> 33) as f64 / (1u64 << 31) as f64) * 2.0 - 1.0
    }
}
fn radius(slug: &str) -> f64 {
    match slug {
        "pulse_bot" | "welder_drone" | "razor_mantis" | "crypt_stalker" => 0.375,
        "vampire_matriarch" => 0.875,
        "thorn_viper" | "warp_strider" => 0.625,
        "astral_vagrant" => 0.5,
        "railgun_crawler" => 0.875,
        "flying_saucer" => 0.625,
        "psi_grey" | "rhino_beetle" => 0.5,
        "napalm_brawler" => 0.625,
        "void_goliath" => 0.75,
        _ => 1.0,
    }
}
impl Scene {
    /// cols x rows units centred on (cx, cy), `gap` world units apart.
    #[allow(clippy::too_many_arguments)]
    fn block(&mut self, r: &mut Rng, j: f64, slug: &'static str, owner: u8, group: char, (c, n): (usize, usize), (cx, cy): (f64, f64), gap: f64, hp: Option<i32>) -> Vec<usize> {
        let p = 2.0 * radius(slug) + gap;
        let mut ids = vec![];
        for a in 0..c {
            for b in 0..n {
                ids.push(self.units.len());
                self.units.push(Unit {
                    slug, owner, group, hp,
                    x: cx + (a as f64 - (c - 1) as f64 / 2.0) * p + r.f() * j,
                    y: cy + (b as f64 - (n - 1) as f64 / 2.0) * p + r.f() * j,
                    deg: 0,
                });
            }
        }
        ids
    }
    pub fn new(name: &str, variant: u64) -> Self {
        let mut s = Self::default();
        let mut r = Rng(variant.wrapping_mul(0x9E3779B97F4A7C15) ^ 77);
        for _ in 0..4 { r.f(); }
        let on = f64::from(u8::from(variant > 0));
        let j = 0.04 * on;
        let dy = 1.2 * on * r.f();
        let big = Some(20000);
        match name {
            "small25" | "large25" => {
                let slug = if name == "small25" { "pulse_bot" } else { "railgun_crawler" };
                s.block(&mut r, j, slug, 0, 'i', (5, 5), (44.0, 32.0), 0.1, None);
                let g = s.block(&mut r, j, "pulse_bot", 0, 'm', (2, 4), (31.0, 32.0 + dy), 0.1, None);
                s.orders.push((10, 0, g, Ord::Move(60.0, 32.0 - dy)));
                s.ticks = 480;
            }
            "small25s" | "large25s" => {
                let slug = if name == "small25s" { "pulse_bot" } else { "railgun_crawler" };
                let b = s.block(&mut r, j, slug, 0, 'i', (5, 5), (44.0, 24.0), 0.4, None);
                s.orders.push((5, 0, b, Ord::Move(44.0, 32.0)));
                let g = s.block(&mut r, j, "pulse_bot", 0, 'm', (2, 4), (31.0, 32.0 + dy), 0.1, None);
                s.orders.push((150, 0, g, Ord::Move(60.0, 32.0 - dy)));
                s.ticks = 620;
            }
            "cross" => {
                let a = s.block(&mut r, j, "pulse_bot", 0, 'a', (3, 4), (33.0, 32.0 + dy), 0.1, None);
                let b = s.block(&mut r, j, "pulse_bot", 0, 'b', (4, 3), (44.0, 21.0), 0.1, None);
                s.orders.push((10, 0, a, Ord::Move(56.0, 32.0 + dy)));
                s.orders.push((10, 0, b, Ord::Move(44.0, 44.0)));
                s.ticks = 330;
            }
            "headon" => {
                let a = s.block(&mut r, j, "pulse_bot", 0, 'a', (3, 4), (33.0, 32.0 + dy), 0.1, None);
                let b = s.block(&mut r, j, "pulse_bot", 0, 'b', (3, 4), (55.0, 32.0), 0.1, None);
                s.orders.push((10, 0, a, Ord::Move(56.0, 32.0 + dy)));
                s.orders.push((10, 0, b, Ord::Move(32.0, 32.0)));
                s.ticks = 330;
            }
            "twoturn" => {
                s.block(&mut r, j, "pulse_bot", 0, 'i', (6, 6), (44.0, 32.0), 0.1, None);
                let a = s.block(&mut r, j, "pulse_bot", 0, 'm', (2, 4), (32.0, 32.0 + dy), 0.1, None);
                let b = s.block(&mut r, j, "pulse_bot", 0, 'n', (4, 2), (44.0, 20.0), 0.1, None);
                s.orders.push((10, 0, a, Ord::Move(60.0, 32.0)));
                s.orders.push((70, 0, b, Ord::Move(44.0, 46.0)));
                s.ticks = 560;
            }
            "stop" | "amove_stop" => {
                s.block(&mut r, j, "pulse_bot", 0, 'i', (6, 6), (44.0, 32.0), 0.1, None);
                let a = s.block(&mut r, j, "pulse_bot", 0, 'm', (2, 4), (32.0, 32.0 + dy), 0.1, None);
                s.orders.push((10, 0, a, if name == "stop" { Ord::Move(44.0, 32.0) } else { Ord::AMove(44.0, 32.0) }));
                s.ticks = 500;
            }
            "line_open" | "line_hall" | "line_move" => {
                // (b): a line of ranged units fires at a held enemy; a heavier unit with a shorter weapon comes up behind it.
                let ty = if name == "line_open" { 32.0 } else { 32.5 };
                let t = s.units.len();
                s.units.push(Unit { slug: "void_goliath", owner: 1, x: 50.0, y: ty, deg: 180, hp: big, group: 't' });
                s.orders.push((5, 1, vec![t], Ord::Hold));
                let mut line = vec![];
                for k in 0..5usize {
                    line.push(s.units.len());
                    s.units.push(Unit { slug: "pulse_bot", owner: 0, x: 41.0 + r.f() * j, y: ty + (k as f64 - 2.0) * 0.8 + r.f() * j, deg: 0, hp: big, group: 'i' });
                }
                s.orders.push((10, 0, line, Ord::Attack(t)));
                let h = s.units.len();
                s.units.push(Unit { slug: "napalm_brawler", owner: 0, x: 33.0, y: ty + 0.3 * dy, deg: 0, hp: big, group: 'm' });
                s.orders.push((10, 0, vec![h], if name == "line_move" { Ord::Move(47.0, ty) } else { Ord::Attack(t) }));
                s.ticks = 600;
            }
            "ramp_pass" | "ramp_pass0" | "ramp_second" => {
                // (a): a first group is sent up the ramp onto friends at its mouth; a second group follows, through to
                // the far side of the plateau (`ramp_pass`; `ramp_pass0`: without the first group) or to the same point.
                let (cx, cy) = (42.5, 32.0);
                s.block(&mut r, j, "pulse_bot", 0, 'i', (6, 6), (cx, cy), 0.1, None);
                if name != "ramp_pass0" {
                    let a = s.block(&mut r, j, "pulse_bot", 0, 'a', (2, 4), (27.0, 32.0 + dy), 0.1, None);
                    s.orders.push((10, 0, a, Ord::Move(cx, cy)));
                }
                let b = s.block(&mut r, j, "pulse_bot", 0, 'm', (2, 4), (22.0, 32.0 + dy), 0.1, None);
                s.orders.push((150, 0, b, if name == "ramp_second" { Ord::Move(cx, cy) } else { Ord::Move(54.0, cy) }));
                s.ticks = 800;
            }
            "ramp_top" | "ramp_top16" | "ramp_mouth" | "ramp_narrow" | "ramp_side" | "ramp_amove" | "ramp_empty" => {
                // Friends rest on a plateau (x >= 40) at the top of a ramp (x 36..40); a group is sent up onto them.
                let (cx, cy) = match name { "ramp_mouth" => (42.5, 32.0), "ramp_narrow" => (42.7, 32.0), "ramp_side" => (42.7, 34.0), _ => (43.5, 32.0) };
                if name != "ramp_empty" { s.block(&mut r, j, "pulse_bot", 0, 'i', (6, 6), (cx, cy), 0.1, None); }
                let shape = if name == "ramp_top16" { (4, 4) } else { (2, 4) };
                let from = if name == "ramp_side" { (30.0, 28.0 + dy) } else { (27.0, 32.0 + dy) };
                let a = s.block(&mut r, j, "pulse_bot", 0, 'm', shape, from, 0.1, None);
                s.orders.push((10, 0, a, if name == "ramp_amove" { Ord::AMove(cx, cy) } else { Ord::Move(cx, cy) }));
                s.ticks = 700;
            }
            "air_stop" | "air_crowd" => {
                let shape = if name == "air_crowd" { (8, 8) } else { (5, 5) };
                s.block(&mut r, j, "flying_saucer", 0, 'i', shape, (46.0, 32.0), 0.3, None);
                let a = s.block(&mut r, j, "flying_saucer", 0, 'm', (2, 4), (28.0, 32.0 + dy), 0.3, None);
                s.orders.push((10, 0, a, Ord::Move(46.0, 32.0)));
                s.ticks = 600;
            }
            "air_row" => {
                // A front row of air units ordered a short way back onto its own resting second row.
                s.block(&mut r, j, "flying_saucer", 0, 'i', (2, 6), (40.0 - 0.75, 32.0), 0.25, None);
                let a = s.block(&mut r, j, "flying_saucer", 0, 'm', (1, 6), (40.0 + 1.5, 32.0), 0.25, None);
                s.orders.push((10, 0, a, Ord::Move(40.0, 32.0)));
                s.ticks = 300;
            }
            "air_rally" => {
                for k in 0..16usize {
                    let i = s.units.len();
                    s.units.push(Unit { slug: "flying_saucer", owner: 0, group: 'i', hp: None,
                        x: 33.0 + (k % 4) as f64 * 1.5 + r.f() * j, y: 14.0 + (k / 4) as f64 * 1.5 + r.f() * j, deg: 180 });
                    s.orders.push((10 + 25 * k as u32, 0, vec![i], Ord::Move(22.0, 40.0 + dy)));
                }
                s.ticks = 800;
            }
            "hall_full" => {
                // Port step 5: the far end of a corridor 3 wide (x 36 to 62, y 31 to 34) is full of friends.
                s.block(&mut r, j, "pulse_bot", 0, 'i', (8, 3), (58.0, 32.5), 0.1, None);
                let a = s.block(&mut r, j, "pulse_bot", 0, 'm', (2, 3), (28.0, 32.5 + 0.3 * dy), 0.1, None);
                s.orders.push((10, 0, a, Ord::Move(58.0, 32.5)));
                s.ticks = 700;
            }
            "crowd100" => {
                // Port step 5: 8 units sent from afar onto the middle of 100 resting friends.
                s.block(&mut r, j, "pulse_bot", 0, 'i', (10, 10), (46.0, 32.0), 0.1, None);
                let a = s.block(&mut r, j, "pulse_bot", 0, 'm', (2, 4), (30.0, 32.0 + dy), 0.1, None);
                s.orders.push((10, 0, a, Ord::Move(46.0, 32.0)));
                s.ticks = 600;
            }
            n if n.starts_with("gp_") => s.group_places(n, &mut r, j, dy),
            "mixed" => {
                // Port step 5: one order for four units that stand at the crowd (they keep their spots) and four
                // that come from afar (they take edge places).
                s.block(&mut r, j, "pulse_bot", 0, 'i', (6, 6), (44.0, 32.0), 0.1, None);
                let mut a = s.block(&mut r, j, "pulse_bot", 0, 'm', (1, 4), (41.0, 32.0), 0.1, None);
                a.extend(s.block(&mut r, j, "pulse_bot", 0, 'n', (1, 4), (29.0, 32.0 + dy), 0.1, None));
                s.orders.push((10, 0, a, Ord::Move(43.0, 32.0)));
                s.ticks = 500;
            }
            "rowback" | "rowback1" | "amove_row" => {
                // A front row ordered back onto its own idle second row (rowback: two idle rows, rowback1: one).
                let p = 0.85;
                let deep = if name == "rowback1" { 1 } else { 2 };
                s.block(&mut r, j, "pulse_bot", 0, 'i', (deep, 6), (40.0 - p * (deep - 1) as f64 / 2.0, 32.0), 0.1, None);
                let a = s.block(&mut r, j, "pulse_bot", 0, 'm', (1, 6), (40.0 + p, 32.0), 0.1, None);
                s.orders.push((10, 0, a, if name == "amove_row" { Ord::AMove(40.0, 32.0) } else { Ord::Move(40.0, 32.0) }));
                s.ticks = 300;
            }
            "kite" => {
                // Shooters fire at a standing enemy, two idle friends packed behind each; four times each is
                // ordered 6 back for 6 ticks, then to attack again (the stutter family's scene with catalog units).
                let t = s.units.len();
                s.units.push(Unit { slug: "void_goliath", owner: 1, x: 50.0, y: 32.0, deg: 180, hp: big, group: 't' });
                s.orders.push((5, 1, vec![t], Ord::Hold));
                let x = 50.0 - (4.0 + 0.5 + 0.75) + 1.0;
                for k in 0..5usize {
                    let y = 32.0 + (k as f64 - 2.0) * 1.25;
                    let i = s.units.len();
                    s.units.push(Unit { slug: "rhino_beetle", owner: 0, x: x + r.f() * j, y: y + r.f() * j, deg: 0, hp: big, group: 'm' });
                    for b in 1..=2 {
                        s.units.push(Unit { slug: "welder_drone", owner: 0, x: x - 0.15 - 0.85 * b as f64 + r.f() * j, y: y + r.f() * j, deg: 0, hp: big, group: 'i' });
                    }
                    s.orders.push((10, 0, vec![i], Ord::Attack(t)));
                    for c in 0..4u32 {
                        s.orders.push((40 + 50 * c, 0, vec![i], Ord::Move(x - 6.0, y)));
                        s.orders.push((46 + 50 * c, 0, vec![i], Ord::Attack(t)));
                    }
                }
                s.ticks = 260;
            }
            "rally" => {
                // Units leave a production corner one by one for one rally point; workers come too and
                // are sent on to the minerals from inside the crowd.
                let (px, py) = (22.0, 30.0 + dy);
                for k in 0..20usize {
                    let worker = k % 4 == 3;
                    let i = s.units.len();
                    s.units.push(Unit {
                        slug: if worker { "welder_drone" } else { "pulse_bot" },
                        owner: 0, group: if worker { 'w' } else { 'i' }, hp: None,
                        x: 33.0 + (k % 5) as f64 * 1.0 + r.f() * j, y: 20.0 + (k / 5) as f64 * 1.0 + r.f() * j, deg: 180,
                    });
                    s.orders.push((10 + 25 * k as u32, 0, vec![i], Ord::Move(px, py)));
                    if worker {
                        s.orders.push((10 + 25 * k as u32 + 200, 0, vec![i], Ord::Harvest(1 + (k / 4) as u32)));
                    }
                }
                s.ticks = 800;
            }
            "melee_open" | "melee_corridor" | "melee_narrow" | "melee_wall" | "mantis_open" => {
                let slug = if name == "mantis_open" { "razor_mantis" } else { "psi_grey" };
                let ty = match name { "melee_wall" => 26.9, "melee_corridor" => 32.5, _ => 32.0 };
                let hall = name == "melee_corridor" || name == "melee_narrow";
                let shape = if hall { (10, 2) } else { (4, 5) };
                let g = s.block(&mut r, j, slug, 0, 'm', shape, (if hall { 28.0 } else { 32.0 }, if hall { ty } else { 32.0 + dy }), 0.1, big);
                let t = s.units.len();
                s.units.push(Unit { slug: "void_goliath", owner: 1, x: 50.0 + on * r.f(), y: ty, deg: 180, hp: big, group: 't' });
                s.orders.push((5, 1, vec![t], Ord::Hold));
                s.orders.push((10, 0, g, Ord::Attack(t)));
                s.ticks = 520;
            }
            "ring_short" | "ring_long" => {
                let (slug, shape) = if name == "ring_short" { ("napalm_brawler", (4, 7)) } else { ("rhino_beetle", (6, 8)) };
                let g = s.block(&mut r, j, slug, 0, 'm', shape, (31.0, 32.0 + dy), 0.1, big);
                let t = s.units.len();
                s.units.push(Unit { slug: "void_goliath", owner: 1, x: 47.0, y: 32.0, deg: 180, hp: big, group: 't' });
                s.orders.push((5, 1, vec![t], Ord::Hold));
                s.orders.push((10, 0, g, Ord::Attack(t)));
                s.ticks = 700;
            }
            _ => panic!("no scene {name}"),
        }
        s
    }
    /// The group-places scenes: small units ("s") sent somewhere with or without big ones ("b", "c"); they start
    /// loose, as units that left their bays one by one, so the group is laid out anew at the goal.
    fn group_places(&mut self, name: &str, r: &mut Rng, j: f64, dy: f64) {
        let small = "crypt_stalker";
        let (count, bigs, mids): (usize, usize, usize) = match name {
            "gp_plain" => (16, 0, 0),
            "gp_matriarch" | "gp_wall" | "gp_hall" => (16, 1, 0),
            "gp_wall_plain" => (16, 0, 0),
            "gp_many" | "gp_fight" => (44, 1, 0),
            "gp_many_plain" | "gp_fight_plain" => (44, 0, 0),
            "gp_two" | "gp_lead" => (24, 3, 0),
            "gp_three" => (12, 2, 4),
            "gp_join" => (8, 1, 0),
            "gp_join_plain" => (8, 0, 0),
            _ => panic!("no scene {name}"),
        };
        let (tx, ty) = match name { "gp_wall" | "gp_wall_plain" => (46.0, 23.3), "gp_hall" => (52.0, 32.5), _ => (46.0, 32.0) };
        let (sx, sy) = match name { "gp_hall" => (30.0, 32.5), "gp_lead" => (10.0, ty + 3.0 + dy), "gp_wall" | "gp_wall_plain" => (30.0, 19.0 + dy), _ => (30.0, ty + 3.0 + dy) };
        let rows = if count > 20 { 4 } else { 2 };
        let mut g = self.block(r, j, small, 0, 's', (count / rows, rows), (sx, sy), 0.6, None);
        for k in 0..mids {
            g.push(self.units.len());
            self.units.push(Unit { slug: "thorn_viper", owner: 0, x: sx - 8.0 + r.f() * j, y: sy + (k as f64 - 1.5) * 2.0, deg: 0, hp: None, group: 'c' });
        }
        for k in 0..bigs {
            g.push(self.units.len());
            self.units.push(Unit { slug: "vampire_matriarch", owner: 0, x: sx - 11.0 + r.f() * j, y: sy + (k as f64 - (bigs as f64 - 1.0) / 2.0) * 2.5, deg: 0, hp: None, group: 'b' });
            if name == "gp_lead" {
                // The big bodies stand near the goal and the small ones come from afar: the big ones arrive first.
                let u = self.units.last_mut().unwrap();
                u.x = tx - 4.0; u.y = ty + (k as f64 - 1.0) * 2.5;
            }
        }
        if name.starts_with("gp_join") {
            self.block(r, j, small, 0, 'i', (4, 4), (tx, ty), 0.075, None);
        }
        self.orders.push((10, 0, g, Ord::Move(tx, ty)));
        self.ticks = 800;
        if name.starts_with("gp_fight") {
            // The second question: about 13 attackers come at the resting crowd from one side.
            let mut a = self.block(r, j, "psi_grey", 1, 't', (2, 3), (66.0, 32.0), 0.3, None);
            a.extend(self.block(r, j, "astral_vagrant", 1, 't', (2, 4), (70.0, 32.0), 0.3, None));
            self.orders.push((5, 1, a.clone(), Ord::Hold));
            self.orders.push((800, 1, a, Ord::AMove(46.0, 32.0)));
            self.ticks = 1700;
        }
    }
    pub fn spawn(&self, w: &mut SimWorld) -> Vec<EntityId> {
        self.units.iter().map(|u| {
            let ty = w.catalog.archetypes().find(|a| a.slug == u.slug).map(|a| a.unit_type_id).unwrap_or_else(|| panic!("no unit {}", u.slug));
            let id = w.spawn_unit_facing(ty, PlayerId(u.owner), v(u.x, u.y), SimAngle::from_degrees(u.deg)).unwrap_or_else(|e| panic!("spawn {} {} {}: {e}", u.slug, u.x, u.y));
            if let Some(hp) = u.hp {
                let e = w.entities.get_mut(&id).unwrap();
                e.max_hp = SimScalar::from_i32(hp);
                e.hp = e.max_hp;
            }
            id
        }).collect()
    }
    pub fn commands(&self, ids: &[EntityId], tick: u32) -> Vec<PlayerCommand> {
        self.orders.iter().filter(|o| o.0 == tick).map(|(_, p, who, o)| PlayerCommand {
            player_id: PlayerId(*p),
            entities: who.iter().map(|&i| ids[i]).collect(),
            order: match o {
                Ord::Move(x, y) => UnitOrder::Move { target: v(*x, *y) },
                Ord::AMove(x, y) => UnitOrder::AttackMove { target: v(*x, *y) },
                Ord::Attack(i) => UnitOrder::AttackTarget { target: ids[*i], origin: AttackOrigin::default() },
                Ord::Hold => UnitOrder::HoldPosition,
                Ord::Harvest(n) => UnitOrder::Harvest { target: ResourceNodeId(*n) },
            },
            queue: false,
        }).collect()
    }
    pub fn header(&self, out: &mut impl Write) {
        writeln!(out, "tick,i,g,r,x,y,deg,vx,vy,ox,oy,anim,idle,post,phase,tgt,hp").unwrap();
    }
    pub fn log(&self, w: &SimWorld, ids: &[EntityId], out: &mut impl Write) {
        for (i, id) in ids.iter().enumerate() {
            let Some(e) = w.entities.get(id) else { continue };
            let u = &self.units[i];
            let post = e.cleanroom.give_way.post.is_some();
            writeln!(out, "{},{i},{},{},{:.5},{:.5},{:.2},{:.5},{:.5},{:.5},{:.5},{:?},{},{},{},{},{:.0}",
                w.current_tick, u.group, w.catalog.archetypes().find(|a| a.slug == u.slug).map_or(0.0, |a| a.collision_radius.to_f32()), e.position.x.to_f32(), e.position.y.to_f32(),
                e.heading.to_radians_f32().to_degrees(), e.velocity.x.to_f32(), e.velocity.y.to_f32(),
                e.own_velocity.x.to_f32(), e.own_velocity.y.to_f32(), e.current_anim, u8::from(e.is_idle()), u8::from(post),
                format!("{:?}", e.weapon_phase).chars().take_while(|c| c.is_alphanumeric()).collect::<String>(),
                u8::from(e.current_target.is_some()), e.hp.to_f32()).unwrap();
        }
    }
}
fn v(x: f64, y: f64) -> SimVec2 {
    SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(y))
}
