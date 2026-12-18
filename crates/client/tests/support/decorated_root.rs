//! A temporary assets root whose map carries a decoration sidecar (plan
//! `docs/plans/2026-12-16-map-look.md` T-5).
//!
//! # Responsibility
//! The shipped maps have no sidecar until WP7, so a test that needs a decorated battle builds
//! this root: the shipped root, linked entry by entry, but for `maps/`, whose files are linked one
//! by one beside a sidecar for one map written by the real scatter
//! ([`asset_baker::doodads::scatter::scatter`], the shipped `default` rules of the map's theme).
//! The client then loads the doodads through its production path.
//!
//! # Invariants
//! - The sidecar is a temporary test fixture (charter §1.2): it lives only in the returned
//!   temporary directory, never under `assets/`, and is removed with it.
//! - Every other file is a symbolic link to the shipped one.
//! - Unix only: the mirror is made of symbolic links.

#![allow(clippy::expect_used)]

use std::path::Path;

use asset_baker::doodads::decor::sidecar_path;
use asset_baker::doodads::scatter::{scatter, ScatterRequest};
use asset_baker::doodads::site::DecorSite;
use asset_baker::doodads::{DoodadCatalog, LookKind};
use sim_map::map_format::MapFile;

/// The scatter seed of the fixture sidecar.
pub const DECOR_SEED: u64 = 1;

/// A temporary root mirroring `shipped` in which the map file `map` (relative to the root, e.g.
/// `maps/showcase_canyon.scmap.ron`) has a sidecar scattered with [`DECOR_SEED`]. Returns the
/// root and the number of sprite placements written. The directory must outlive every app
/// booted from it.
///
/// # Panics
/// If the shipped root cannot be read, the map or the doodad catalog does not load, the scatter
/// fails, or the temporary root cannot be written.
#[cfg(unix)]
pub fn root_with_decorated_map(shipped: &Path, map: &str) -> (tempfile::TempDir, usize) {
    let directory = tempfile::tempdir().expect("temporary root");
    for entry in std::fs::read_dir(shipped).expect("shipped root") {
        let entry = entry.expect("shipped root entry");
        if entry.file_name() != "maps" {
            std::os::unix::fs::symlink(entry.path(), directory.path().join(entry.file_name()))
                .expect("link to a shipped entry");
        }
    }
    let maps = directory.path().join("maps");
    std::fs::create_dir(&maps).expect("temporary maps directory");
    for entry in std::fs::read_dir(shipped.join("maps")).expect("shipped maps") {
        let entry = entry.expect("shipped map");
        std::os::unix::fs::symlink(entry.path(), maps.join(entry.file_name()))
            .expect("link to a shipped map");
    }
    let doc = MapFile::load(&shipped.join(map))
        .and_then(|file| file.decode())
        .expect("the shipped map decodes");
    let catalog = DoodadCatalog::load_from_assets(shipped).expect("the doodad catalog loads");
    let theme = catalog
        .theme(&doc.metadata.theme)
        .expect("the map's theme has doodads");
    let request = ScatterRequest {
        theme_slug: &doc.metadata.theme,
        rules: "default",
        seed: DECOR_SEED,
    };
    let file = scatter(None, &request, theme, &DecorSite::from_document(&doc))
        .expect("the shipped rules scatter on the shipped map");
    let sprites = file
        .placements
        .iter()
        .filter(|placement| {
            theme
                .look(&placement.look)
                .is_some_and(|look| matches!(look.kind, LookKind::Sprite { .. }))
        })
        .count();
    let out = sidecar_path(&directory.path().join(map)).expect("a map path");
    if out.exists() {
        // The shipped map has its own sidecar link: the fixture replaces it.
        std::fs::remove_file(&out).expect("remove the linked sidecar");
    }
    std::fs::write(&out, file.to_ron().expect("the sidecar serialises"))
        .expect("the fixture sidecar is written");
    (directory, sprites)
}
