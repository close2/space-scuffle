//! Prints what this machine compares with another one before a match over a network.
//!
//! # Responsibility
//! The command line of [`client::content_identity`]:
//! `cargo run -p client --example content_identity -- [assets directory]`.
//! One line for the build, one for the rules and one for each map, sorted. Two computers can play
//! each other when they print the same lines, whatever their systems; where a line differs, it
//! names what does.

use std::path::{Path, PathBuf};

use client::content_identity::{identity, map_digest, map_slug};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let assets = match std::env::args_os().nth(1).map(PathBuf::from) {
        Some(path) => path,
        None => client::try_resolve_assets_dir()?,
    };
    let own = identity(&assets)?;
    println!("identity build {}", own.build);
    println!("identity rules {:016x}", own.rules.0);
    let mut maps = Vec::new();
    for entry in std::fs::read_dir(assets.join("maps"))? {
        maps.extend(map_slug(Path::new(&entry?.file_name())));
    }
    maps.sort_unstable();
    for map in maps {
        let digest = map_digest(&assets, &map)?;
        println!("identity map {map} {:016x}", digest.0);
    }
    Ok(())
}
