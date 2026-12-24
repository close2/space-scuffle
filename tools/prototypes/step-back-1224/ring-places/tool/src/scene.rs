//! Staged movement scenes, shared by the client recorder and the headless sweep.
#![allow(missing_docs)]
use sim_core::SimWorld;
use sim_types::*;
use std::io::Write;

#[derive(Clone)]
pub enum Ord {
    Move(f64, f64),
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
    "small25", "small25s", "large25", "large25s", "cross", "cross45", "cross135", "cross4", "crossmix", "streams", "headon", "twoturn", "stop", "rally",
    "melee_open", "melee_corridor", "melee_narrow", "melee_wall", "mantis_open", "ring_short", "ring_long", "ring_deaths", "ring_move",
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
        "pulse_bot" | "welder_drone" | "razor_mantis" => 0.375,
        "railgun_crawler" => 0.875,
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
            "cross45" | "cross135" | "cross4" | "crossmix" | "streams" => {
                // Both groups reach (44, 32) at about the same time; b heads `th` degrees off a's heading.
                let th: f64 = match name { "cross45" => 45.0, "cross135" => 135.0, _ => 90.0 };
                let (st, ct) = th.to_radians().sin_cos();
                let (sa, sb, slug) = match name { "cross4" => ((3, 4), (2, 2), "pulse_bot"), "crossmix" => ((3, 4), (2, 3), "railgun_crawler"), "streams" => ((10, 3), (3, 10), "pulse_bot"), _ => ((3, 4), (4, 3), "pulse_bot") };
                let (far, end) = if name == "streams" { (16.0, 17.0) } else { (12.0, 13.0) };
                let a = s.block(&mut r, j, "pulse_bot", 0, 'a', sa, (44.0 - far, 32.0 + dy), 0.1, None);
                let b = s.block(&mut r, j, slug, 0, 'b', sb, (44.0 - far * ct, 32.0 - far * st), 0.1, None);
                s.orders.push((10, 0, a, Ord::Move(44.0 + end, 32.0 + dy)));
                s.orders.push((10, 0, b, Ord::Move(44.0 + end * ct, 32.0 + end * st)));
                s.ticks = 420;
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
            "stop" => {
                s.block(&mut r, j, "pulse_bot", 0, 'i', (6, 6), (44.0, 32.0), 0.1, None);
                let a = s.block(&mut r, j, "pulse_bot", 0, 'm', (2, 4), (32.0, 32.0 + dy), 0.1, None);
                s.orders.push((10, 0, a, Ord::Move(44.0, 32.0)));
                s.ticks = 500;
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
            "ring_short" | "ring_long" | "ring_deaths" | "ring_move" => {
                let (slug, shape) = if name != "ring_long" { ("napalm_brawler", (4, 7)) } else { ("rhino_beetle", (6, 8)) };
                let g = s.block(&mut r, j, slug, 0, 'm', shape, (31.0, 32.0 + dy), 0.1, big);
                let t = s.units.len();
                s.units.push(Unit { slug: "void_goliath", owner: 1, x: 47.0, y: 32.0, deg: 180, hp: big, group: 't' });
                s.orders.push((5, 1, vec![t], Ord::Hold));
                s.orders.push((10, 0, g, Ord::Attack(t)));
                if name == "ring_move" { s.orders.push((350, 1, vec![t], Ord::Move(57.0, 34.0))); }
                s.ticks = 700;
            }
            _ => panic!("no scene {name}"),
        }
        if let Ok(g) = std::env::var("FREE") {
            let g = g.chars().next().unwrap();
            let keep: Vec<usize> = (0..s.units.len()).filter(|&i| s.units[i].group == g).collect();
            let at = |i: usize| keep.iter().position(|&k| k == i);
            s.orders = std::mem::take(&mut s.orders).into_iter().map(|(t, p, w, o)| (t, p, w.into_iter().filter_map(at).collect::<Vec<_>>(), o)).filter(|o| !o.2.is_empty()).collect();
            s.units.retain(|u| u.group == g);
        }
        s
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
                Ord::Attack(i) => UnitOrder::AttackTarget { target: ids[*i], origin: AttackOrigin::default() },
                Ord::Hold => UnitOrder::HoldPosition,
                Ord::Harvest(n) => UnitOrder::Harvest { target: ResourceNodeId(*n) },
            },
            queue: false,
        }).collect()
    }
    /// ring_deaths: attackers on the far (east) side die, one every 40 ticks from t400 on.
    pub fn deaths(&self, name: &str, w: &mut SimWorld, ids: &[EntityId], tick: u32) {
        if name != "ring_deaths" || !(400..=560).contains(&tick) || tick % 40 != 0 { return }
        let far = ids[..ids.len() - 1].iter().copied().filter(|i| w.entities.get(i).is_some_and(|e| format!("{:?}", e.cleanroom.mode) == "Attack")).max_by_key(|i| (w.entities[i].position.x, *i));
        if let Some(f) = far { w.entities.get_mut(&f).unwrap().hp = SimScalar::ZERO; }
    }
    pub fn header(&self, out: &mut impl Write) {
        writeln!(out, "tick,i,g,r,x,y,deg,vx,vy,ox,oy,anim,idle,post,phase,mode,hp,place,pidx,side").unwrap();
    }
    pub fn log(&self, w: &SimWorld, ids: &[EntityId], out: &mut impl Write) {
        for (i, id) in ids.iter().enumerate() {
            let Some(e) = w.entities.get(id) else { continue };
            let u = &self.units[i];
            let post = e.cleanroom.give_way.post.is_some();
            writeln!(out, "{},{i},{},{},{:.5},{:.5},{:.2},{:.5},{:.5},{:.5},{:.5},{:?},{},{},{},{:?},{:.1},{},{},{}",
                w.current_tick, u.group, radius(u.slug), e.position.x.to_f32(), e.position.y.to_f32(),
                e.heading.to_radians_f32().to_degrees(), e.velocity.x.to_f32(), e.velocity.y.to_f32(),
                e.own_velocity.x.to_f32(), e.own_velocity.y.to_f32(), e.current_anim, u8::from(e.is_idle()), u8::from(post),
                format!("{:?}", e.weapon_phase).chars().take_while(|c| c.is_alphanumeric()).collect::<String>(), e.cleanroom.mode, e.hp.to_f32(), e.cleanroom.place.map_or(9, |p| p.row), e.cleanroom.place.map_or(-1, |p| i32::from(p.index)), format!("{:?}", e.cleanroom.side).replace(",",";")).unwrap();
        }
    }
}
fn v(x: f64, y: f64) -> SimVec2 {
    SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(y))
}
