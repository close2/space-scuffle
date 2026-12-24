//! Headless sweep: motion_sim <assets> <dir with scenario files> <out dir> <first>..<last> [scene...]
mod scene;
use scene::{Scene, NAMES};
use sim_core::{catalog::RuntimeCatalogs, scenario::{build_world_with_catalogs, PlayerSetup, StartLoadoutCatalog}, SimWorld};
use sim_types::{Tick, TickBundle};
use std::path::{Path, PathBuf};
#[derive(serde::Deserialize)]
struct Sc { map: PathBuf, seed: u64, players: Vec<PlayerSetup> }
fn world(a: &Path, s: &Path) -> SimWorld {
    let s: Sc = ron::from_str(&std::fs::read_to_string(s).unwrap()).unwrap();
    let c = RuntimeCatalogs::load_from_directory(a.join("catalog")).unwrap();
    let doc = sim_map::MapFile::load(&a.join(&s.map)).unwrap().decode().unwrap();
    let l = StartLoadoutCatalog::load(a.join("catalog/start_loadouts.ron")).unwrap();
    build_world_with_catalogs(&doc, &l, &s.players, s.seed, c.units.clone(), c.upgrades.clone()).unwrap()
}
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let only = &a[5..];
    for name in NAMES.iter().filter(|n| only.is_empty() || only.iter().any(|o| o == *n)) {
        for variant in 0..a[4].parse::<u64>().unwrap() {
            let s = Scene::new(name, variant);
            let mut w = world(Path::new(&a[1]), &Path::new(&a[2]).join(format!("{}.scenario.ron", if name.starts_with("cross") || *name == "streams" { "cross" } else { name })));
            let ids = s.spawn(&mut w);
            let mut out = std::io::BufWriter::new(std::fs::File::create(format!("{}/{name}-{variant}.csv", a[3])).unwrap());
            s.header(&mut out);
            for _ in 0..std::env::var("TICKS").map_or(s.ticks,|t|t.parse().unwrap()) {
                let t = w.current_tick;
                s.deaths(name, &mut w, &ids, t);
                w.step(&TickBundle { tick: Tick(t), commands: s.commands(&ids, t), state_checksum: None });
                if !w.diagnostics().is_empty() { println!("DIAG {name} {variant} tick {t}: {:?}", w.diagnostics()); }
                s.log(&w, &ids, &mut out);
                if std::env::var_os("IDS").is_some() && t==1 { for (i,id) in ids.iter().enumerate() { eprintln!("ID,{i},{}", id.0); } }
            }
            println!("{name} {variant} {:x}", w.compute_checksum());
        }
    }
}
