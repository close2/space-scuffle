//! Puts the digest of the simulation's code into the client as `SIMULATION_DIGEST`, 16
//! hexadecimal digits, for the handshake of a network match (`src/content_identity.rs`).
//!
//! It runs again only when one of the digested files changes. All of them but the lock file are
//! compiled into the client's dependencies, so it causes next to no build that was not due anyway.

use std::error::Error;
use std::path::Path;

#[path = "build/simulation_sources.rs"]
mod simulation_sources;

fn main() -> Result<(), Box<dyn Error>> {
    let manifest = std::env::var("CARGO_MANIFEST_DIR")?;
    let workspace = Path::new(&manifest).join("../..");
    let sources = simulation_sources::simulation_sources(&workspace)?;
    for input in &sources.inputs {
        println!("cargo:rerun-if-changed={}", input.display());
    }
    println!(
        "cargo:rustc-env=SIMULATION_DIGEST={:016x}",
        sources.digest.0
    );
    Ok(())
}
