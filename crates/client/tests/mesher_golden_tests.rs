//! Bit-exact characterisation goldens for the terrain mesher, the terrain picker and the terrain
//! texture-array loader.
//!
//! # Responsibility
//! Pins the exact output of [`build_chunk_mesh`], [`pick_terrain`] and
//! [`load_theme_texture_arrays`] so that structural refactors of
//! `crates/client/src/terrain/{mesher,picking,theme_gpu}.rs` (Phase 9, WP4, step 9.2) are provably
//! behaviour-preserving. Every `f32` is hashed by its raw bits (`to_bits`), so a reordered float
//! expression, a reordered vertex or a reordered index changes the hash and fails the test.
//!
//! # Fit
//! These tests run on the CPU only: no window, no GPU, no Bevy `App`. They complement the semantic
//! terrain tests in `terrain_tests.rs` (counts, winding, watertightness), which accept many meshes;
//! the goldens accept exactly one.
//!
//! # Inputs
//! - The two shipped maps, `assets/maps/default_arena.scmap.ron` and `showcase_canyon.scmap.ron`,
//!   loaded through the real `MapFile` loader.
//! - One seeded synthetic map (`support/terrain_mesh.rs`) whose cells cover what the shipped maps do not: all eight ramp
//!   directions (including the diagonal ones the mesher skips walls for), ramps beside abyss,
//!   saddle cases and multi-level cliff stacks, at a size that is not a multiple of the chunk size.
//! - For the texture arrays: the shipped first theme of `assets/catalog/terrain_themes.ron`,
//!   pointed at a temporary tree of seeded 8x8 PNGs so the golden exercises the real loader, mip
//!   generator and layer-major packing in milliseconds.
//!
//! # Invariants
//! - The golden constants were recorded on `main` at `808b6dd`, before any WP4 edit. The three
//!   mesh hashes were re-recorded at `3baab60`, plan `2026-11-09-ramp-geometry` WP1: ramp corners no
//!   longer round into plateau levels, so the slabs, hidden floors and duplicated walls over ramp
//!   footprints are gone and ramp cells wall their own edges. The synthetic mesh hash was
//!   re-recorded again at `ef26242`, plan `2026-11-09-ramp-geometry` WP2: flank walls beside
//!   higher ground and walls between ramps of different height. The pick hashes did not change.
//! - The three mesh hashes and the three ramp-free chunk hashes were re-recorded at `aaa5d450`, plan
//!   `2026-11-30-terrain-and-air-indicators` WP1: cliff profiles set back by `FOOT_WIDTH` where the
//!   low side is ground, toe on the edge, and by `WALL_JITTER_AMPLITUDE` where it is void (B-243,
//!   W1); review capture `~/scratch/terrain-indicators/review/wp1/`. The pick hashes and hit
//!   counts did not change.
//! - The `showcase_canyon` and synthetic mesh and ramp-free chunk hashes were re-recorded at
//!   `6c47fc4d`, plan `2026-11-30-terrain-and-air-indicators` WP3: concave cliff corners square
//!   and mitred, saddles low-connected (B-245, Q0136 default (a)); review capture
//!   `~/scratch/terrain-indicators/review/wp3/`. `default_arena` has no concave corner, and no pick
//!   hash changed.
//! - The `showcase_canyon` and synthetic mesh and ramp-free chunk hashes were re-recorded at
//!   `a786f902`, plan `2026-12-01-straight-diagonal-cliffs` WP1: void concave corners drawn through
//!   the midpoints again (D-6); review capture `~/scratch/straight-diagonals/review/`
//!   (`contact_sheet_wp1.png`, column `diagonals_wp1/`). `default_arena` has no concave corner,
//!   and no pick hash changed.
//! - The `showcase_canyon` and synthetic mesh and ramp-free chunk hashes were re-recorded at
//!   `1fe78950` (and are unchanged at `058435c4`), plan `2026-12-01-straight-diagonal-cliffs` WP2:
//!   ground diagonals drawn as straight chamfers through the low cells' corners (Q0136 (c)); 24
//!   full cuts on `showcase_canyon`, 7 on the synthetic map; review capture
//!   `~/scratch/straight-diagonals/review/` (`contact_sheet.png`, column `diagonals_wp2/`).
//!   `default_arena` has no staircase, and no pick hash changed.
//! - The three mesh hashes and the `showcase_canyon` and synthetic ramp-free chunk hashes were
//!   re-recorded by plan `2026-12-01-straight-diagonal-cliffs` Amendment 4 WP1 (B-302): an edge's
//!   wall rows are the whole edge's profile in every threshold run, so a run below the edge's top
//!   ends on its canonical row there and a run above its bottom starts on one (D-A2); a ramp
//!   edge's top gets its row (R6); and a straight contour whose two ends differ in rim splits at
//!   a junction column at the dual cell's centre (D-A3). `default_arena`'s ramp-free chunks have
//!   no run split and did not move; no pick hash or hit count changed. Those WP1 hashes are kept
//!   by `widest_cliff_shape_reproduces_the_fixed_setback_goldens` (T-G1).
//! - The meshes are drawn in the shipped catalog's cliff shape (`CliffShape::for_units`, plan
//!   `2026-12-01-straight-diagonal-cliffs` Amendment 4, D-A1). The `showcase_canyon` and
//!   synthetic mesh and ramp-free chunk hashes were re-recorded by that amendment's WP2 (B-299):
//!   the larva's and egg's terrain radius 0.125 sets the ground setback to
//!   `0.125/√2 − 1/2048 = 0.0879` (the foot's spread, from 0.22), and with it the rim top, the
//!   canonical rows' depth and the foot's normal on every ground edge; owner question Q0183,
//!   default (a). `default_arena` has no edge whose low side is ground and did not move; no
//!   pick hash or hit count changed.
//! - A golden may only change together with a deliberate, documented change in terrain output.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::many_single_char_names
)]

#[allow(
    dead_code,
    reason = "shared by several test binaries that each use a subset"
)]
#[path = "support/terrain_mesh.rs"]
mod terrain_mesh;

use asset_baker::terrain_theme::{TerrainTheme, TerrainThemeCatalog, TerrainThemeError};
use bevy::image::{Image, ImageSampler};
use bevy::prelude::Vec3;
use client::resolve_assets_dir;
use client::terrain::mesher::{
    build_chunk_mesh, CliffShape, MeshStats, MesherScratch, CHUNK_DUAL_CELLS,
};
use client::terrain::picking::pick_terrain;
use client::terrain::theme_gpu::{
    load_theme_texture_arrays, terrain_anisotropy_clamp, TERRAIN_ANISOTROPY_OVERRIDE_ENV,
};
use sim_map::grid::GameMap;
use terrain_mesh::{load_shipped_map, shipped_cliff_shape, synthetic_map, SplitMix64};

/// Rays cast per map axis; the picker golden casts `RAY_GRID * RAY_GRID` rays per map.
const RAY_GRID: u32 = 64;

/// 64-bit FNV-1a, written out so the golden does not depend on a hasher whose algorithm may
/// change between Rust or crate releases.
struct Fnv64(u64);

impl Fnv64 {
    const OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
    const PRIME: u64 = 0x0000_0100_0000_01b3;

    fn new() -> Self {
        Self(Self::OFFSET_BASIS)
    }

    fn bytes(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 ^= u64::from(b);
            self.0 = self.0.wrapping_mul(Self::PRIME);
        }
    }

    fn u32(&mut self, v: u32) {
        self.bytes(&v.to_le_bytes());
    }

    fn u64(&mut self, v: u64) {
        self.bytes(&v.to_le_bytes());
    }

    fn f32(&mut self, v: f32) {
        self.u32(v.to_bits());
    }
}

fn hash_stats(h: &mut Fnv64, s: &MeshStats) {
    for v in [
        s.floor_vertices,
        s.floor_indices,
        s.wall_segments,
        s.wall_vertices,
        s.wall_indices,
        s.ramp_vertices,
        s.rail_vertices,
    ] {
        h.u64(v as u64);
    }
}

/// Builds every chunk that covers the map's dual grid (`(width + 1) x (height + 1)` dual cells)
/// and hashes stats, positions, normals, both UV channels and indices by raw bits.
fn mesh_hash(map: &GameMap) -> u64 {
    mesh_hash_in(map, shipped_cliff_shape())
}

/// [`mesh_hash`] with the cliffs drawn in `shape`.
fn mesh_hash_in(map: &GameMap, shape: CliffShape) -> u64 {
    chunk_hash(map, shape, |_, _| true).0
}

/// Whether no dual cell of chunk `(chunk_x, chunk_y)` has a ramp corner: the chunk's dual cells
/// `16 * chunk .. 16 * (chunk + 1)` touch the cells `16 * chunk - 1 ..= 16 * chunk + 15` on each
/// axis, and its ramp pass reads a subset of them.
fn chunk_is_ramp_free(map: &GameMap, chunk_x: u32, chunk_y: u32) -> bool {
    let span = |chunk: u32, len: u32| {
        let start = (chunk * CHUNK_DUAL_CELLS).saturating_sub(1);
        let end = ((chunk + 1) * CHUNK_DUAL_CELLS).min(len);
        start..end
    };
    span(chunk_y, map.height())
        .all(|y| span(chunk_x, map.width()).all(|x| map.ramp_profile(x, y).is_none()))
}

/// [`mesh_hash`] over the chunks `include` accepts; also returns how many it hashed.
fn chunk_hash(map: &GameMap, shape: CliffShape, include: impl Fn(u32, u32) -> bool) -> (u64, u32) {
    let mut h = Fnv64::new();
    let mut count = 0;
    let mut scratch = MesherScratch::default();
    let cols = (map.width() + 1).div_ceil(CHUNK_DUAL_CELLS);
    let rows = (map.height() + 1).div_ceil(CHUNK_DUAL_CELLS);
    for chunk_y in 0..rows {
        for chunk_x in 0..cols {
            if !include(chunk_x, chunk_y) {
                continue;
            }
            count += 1;
            let stats = build_chunk_mesh(map, shape, chunk_x, chunk_y, &mut scratch);
            h.u32(chunk_x);
            h.u32(chunk_y);
            hash_stats(&mut h, &stats);
            h.u64(scratch.positions.len() as u64);
            for &c in scratch.positions.iter().flatten() {
                h.f32(c);
            }
            for &c in scratch.normals.iter().flatten() {
                h.f32(c);
            }
            for &c in scratch.uv0.iter().flatten() {
                h.f32(c);
            }
            for &c in scratch.uv1.iter().flatten() {
                h.f32(c);
            }
            h.u64(scratch.indices.len() as u64);
            for &i in &scratch.indices {
                h.u32(i);
            }
        }
    }
    (h.0, count)
}

/// One origin/direction pair for grid point `(i, j)` of a `RAY_GRID x RAY_GRID` grid.
///
/// The direction family rotates with the grid index so that every family samples the whole map:
/// vertical rays, axis-aligned oblique rays (one horizontal component exactly zero, so the DDA
/// has a zero step), diagonal rays, shallow grazing rays, rays entering from outside the map's
/// bounding box, rays that miss it entirely, and a degenerate zero direction.
fn ray(map: &GameMap, i: u32, j: u32) -> (Vec3, Vec3) {
    let w = map.width() as f32;
    let hgt = map.height() as f32;
    let x = (i as f32 + 0.5) / RAY_GRID as f32 * w;
    let z = (j as f32 + 0.5) / RAY_GRID as f32 * hgt;
    match (i * 7 + j * 3) % 10 {
        0 => (Vec3::new(x, 25.0, z), Vec3::new(0.0, -1.0, 0.0)),
        1 => (Vec3::new(x, 20.0, z), Vec3::new(0.0, -1.0, 0.6)),
        2 => (Vec3::new(x, 20.0, z), Vec3::new(-0.7, -1.0, 0.0)),
        3 => (Vec3::new(x, 18.0, z), Vec3::new(0.8, -1.3, -0.45)),
        4 => (Vec3::new(x, 9.0, z), Vec3::new(-0.9, -0.3, 0.4)),
        5 => (Vec3::new(-6.0, 10.0, z), Vec3::new(1.0, -0.35, 0.07)),
        6 => (Vec3::new(x, hgt + 8.0, 11.0), Vec3::new(0.05, -0.4, -1.0)),
        7 => (Vec3::new(x, 30.0, z), Vec3::new(0.3, 1.0, 0.2)),
        8 => (Vec3::new(x, 14.0, z), Vec3::new(-0.25, -1.0, -0.8)),
        _ => (Vec3::new(x, 14.0, z), Vec3::ZERO),
    }
}

/// Casts the ray grid through [`pick_terrain`] and hashes every result by raw bits.
fn pick_hash(map: &GameMap) -> (u64, u32) {
    let mut h = Fnv64::new();
    let mut hits = 0;
    for j in 0..RAY_GRID {
        for i in 0..RAY_GRID {
            let (origin, dir) = ray(map, i, j);
            match pick_terrain(map, origin, dir) {
                Some(hit) => {
                    hits += 1;
                    h.u32(1);
                    h.u32(hit.cell.0);
                    h.u32(hit.cell.1);
                    h.f32(hit.point.x);
                    h.f32(hit.point.y);
                    h.f32(hit.point.z);
                }
                None => h.u32(0),
            }
        }
    }
    (h.0, hits)
}

/// Prints the measured values so a deliberate re-record is a copy, not a guess.
fn check(name: &str, mesh: u64, pick: (u64, u32), expected: (u64, u64, u32)) {
    println!(
        "{name}: mesh = 0x{mesh:016x}, pick = 0x{:016x}, hits = {}",
        pick.0, pick.1
    );
    assert_eq!(
        (mesh, pick.0, pick.1),
        expected,
        "{name}: terrain output changed (mesh hash, pick hash, hit count)"
    );
}

#[test]
fn default_arena_mesh_and_picking_are_bit_exact() {
    let map = load_shipped_map("default_arena.scmap.ron");
    check(
        "default_arena",
        mesh_hash(&map),
        pick_hash(&map),
        (0x54bf_78a4_16a3_c1ff, 0x0d13_089f_628a_56b8, 2321),
    );
}

#[test]
fn showcase_canyon_mesh_and_picking_are_bit_exact() {
    let map = load_shipped_map("showcase_canyon.scmap.ron");
    check(
        "showcase_canyon",
        mesh_hash(&map),
        pick_hash(&map),
        (0x9172_6e71_fa45_33d8, 0xd059_17a4_edfe_bf3a, 2262),
    );
}

#[test]
fn synthetic_map_mesh_and_picking_are_bit_exact() {
    let map = synthetic_map();
    check(
        "synthetic",
        mesh_hash(&map),
        pick_hash(&map),
        (0x7903_07d9_b14c_23a2, 0xe991_3ab4_d9ba_9745, 1532),
    );
}

/// T-G1 (plan `2026-12-01-straight-diagonal-cliffs` Amendment 4, a guard): the cliff shape of a
/// catalog whose smallest ground body is large enough for the terrain plan's setback
/// ([`CliffShape::WIDEST`], which `CliffShape::for_bodies` gives for every radius of at least
/// `√2·(FOOT_WIDTH + SETBACK_MARGIN)`) reproduces the mesh hashes Amendment 4's WP1 recorded with
/// the setback fixed at `FOOT_WIDTH`: threading the shape through the mesher changed nothing but
/// the value.
#[test]
fn widest_cliff_shape_reproduces_the_fixed_setback_goldens() {
    let widest = CliffShape::for_bodies(0.32);
    assert_eq!(
        widest,
        CliffShape::WIDEST,
        "premise: radius 0.32 keeps the widest shape"
    );
    let maps = [
        (
            "default_arena",
            load_shipped_map("default_arena.scmap.ron"),
            0x54bf_78a4_16a3_c1ff,
        ),
        (
            "showcase_canyon",
            load_shipped_map("showcase_canyon.scmap.ron"),
            0x368d_1de6_b403_65b4,
        ),
        ("synthetic", synthetic_map(), 0x7c69_9620_01af_8f63),
    ];
    for (name, map, expected) in maps {
        let measured = mesh_hash_in(&map, widest);
        println!("{name}: widest-shape mesh = 0x{measured:016x}");
        assert_eq!(
            measured, expected,
            "{name}: the widest shape moved the mesh"
        );
    }
}

/// Chunks with no ramp corner in any dual cell are untouched by ramp geometry: their hashes were
/// recorded before plan `2026-11-09-ramp-geometry` WP1 changed the mesher's ramp handling, and
/// must not move with any later ramp change (plan section 4, D-3 and D-5). They move with cliff
/// changes, and were re-recorded by plan `2026-11-30-terrain-and-air-indicators` WP1 and WP3 and
/// plan `2026-12-01-straight-diagonal-cliffs` WP1, WP2 and Amendment 4 WP1.
#[test]
fn ramp_free_chunks_are_bit_exact() {
    let maps = [
        (
            "default_arena",
            load_shipped_map("default_arena.scmap.ron"),
            (0xed16_db8a_3005_9794, 21),
        ),
        (
            "showcase_canyon",
            load_shipped_map("showcase_canyon.scmap.ron"),
            (0xbc6b_38cc_c896_b7cb, 21),
        ),
        ("synthetic", synthetic_map(), (0x3cf1_fea5_943f_0045, 1)),
    ];
    let mut changed = Vec::new();
    for (name, map, expected) in maps {
        let measured = chunk_hash(&map, shipped_cliff_shape(), |x, y| {
            chunk_is_ramp_free(&map, x, y)
        });
        println!(
            "{name}: ramp-free chunks = 0x{:016x} over {} chunks",
            measured.0, measured.1
        );
        if measured != expected {
            changed.push(name);
        }
    }
    assert!(
        changed.is_empty(),
        "ramp-free chunk output changed (hash, chunk count) on {changed:?}"
    );
}

/// Edge length of the seeded test textures; small so the mip chain has four levels.
const THEME_TEST_SIZE: u32 = 8;

/// The first shipped theme, re-rooted at `baked_dir = "baked"` with 8x8 textures.
fn small_theme() -> TerrainTheme {
    let path = resolve_assets_dir().join("catalog/terrain_themes.ron");
    let catalog = TerrainThemeCatalog::load(&path)
        .unwrap_or_else(|e| panic!("failed to load {}: {e}", path.display()));
    let mut theme = catalog
        .themes
        .into_iter()
        .next()
        .expect("the shipped theme catalog lists at least one theme");
    theme.texture_size = THEME_TEST_SIZE;
    "baked".clone_into(&mut theme.baked_dir);
    theme
}

/// Writes seeded RGBA PNGs for every baked path of `theme` under `root`.
fn write_seeded_textures(theme: &TerrainTheme, root: &std::path::Path) {
    std::fs::create_dir_all(root.join(&theme.baked_dir)).expect("create baked dir");
    let mut rng = SplitMix64(0x7e47_0123_0009_0004);
    let mut files = Vec::new();
    for (layer, _kind) in theme.array_layers() {
        let paths = theme.baked_paths_named(layer.name());
        files.extend([paths.albedo, paths.normal, paths.orm]);
    }
    files.extend(theme.macro_map.as_ref().map(|m| theme.baked_macro_path(m)));
    files.extend(theme.detail.as_ref().map(|d| theme.baked_detail_path(d)));
    {
        for rel in &files {
            let mut img = image::RgbaImage::new(THEME_TEST_SIZE, THEME_TEST_SIZE);
            for px in img.pixels_mut() {
                let bits = rng.next().to_le_bytes();
                *px = image::Rgba([bits[0], bits[1], bits[2], bits[3]]);
            }
            img.save(root.join(rel)).expect("write seeded png");
        }
    }
}

fn hash_image(h: &mut Fnv64, image: &Image) {
    let desc = &image.texture_descriptor;
    h.u32(desc.size.width);
    h.u32(desc.size.height);
    h.u32(desc.size.depth_or_array_layers);
    h.u32(desc.mip_level_count);
    h.bytes(format!("{:?}", desc.format).as_bytes());
    h.bytes(format!("{:?}", desc.dimension).as_bytes());
    h.u64(image.data.len() as u64);
    h.bytes(&image.data);
}

#[test]
fn theme_texture_arrays_are_bit_exact() {
    let dir = tempfile::tempdir().expect("tempdir");
    let theme = small_theme();
    write_seeded_textures(&theme, dir.path());

    let textures = load_theme_texture_arrays(&theme, dir.path()).expect("seeded theme loads");
    let mut h = Fnv64::new();
    hash_image(&mut h, &textures.albedo);
    hash_image(&mut h, &textures.normal);
    hash_image(&mut h, &textures.orm);
    hash_image(&mut h, &textures.macro_map);
    hash_image(&mut h, &textures.detail);
    println!("theme arrays: 0x{:016x}", h.0);
    assert_eq!(
        h.0, 0x5eb9_4f93_ad65_7786,
        "terrain texture array bytes or layout changed"
    );

    // The sampler clamp follows the override variable exactly as production reads it.
    let override_value = std::env::var(TERRAIN_ANISOTROPY_OVERRIDE_ENV).ok();
    let clamp = terrain_anisotropy_clamp(override_value.as_deref()).expect("valid override");
    for image in [
        &textures.albedo,
        &textures.normal,
        &textures.orm,
        &textures.macro_map,
        &textures.detail,
    ] {
        let ImageSampler::Descriptor(sampler) = &image.sampler else {
            panic!("terrain arrays carry an explicit sampler descriptor");
        };
        assert_eq!(sampler.anisotropy_clamp, clamp);
    }
}

#[test]
fn theme_texture_arrays_report_the_first_failure_in_load_order() {
    let dir = tempfile::tempdir().expect("tempdir");
    let theme = small_theme();
    write_seeded_textures(&theme, dir.path());
    let layers = theme.ordered_layers();
    // Load order is layer by layer, albedo, normal, orm within a layer, and every existence check
    // of a layer runs before any decode of it. Remove a file of a later layer and the last file of
    // an earlier layer, and corrupt that earlier layer's albedo: the earlier missing file must be
    // reported, not the corrupt albedo and not the later missing file.
    let later = dir.path().join(theme.baked_paths(layers[2]).albedo);
    let earlier = dir.path().join(theme.baked_paths(layers[1]).orm);
    let corrupt = dir.path().join(theme.baked_paths(layers[1]).albedo);
    std::fs::remove_file(&later).expect("remove later");
    std::fs::remove_file(&earlier).expect("remove earlier");
    std::fs::write(&corrupt, b"not a png").expect("corrupt albedo");

    match load_theme_texture_arrays(&theme, dir.path()) {
        Err(TerrainThemeError::MissingSource(path)) => assert_eq!(path, earlier),
        Err(other) => panic!("expected MissingSource({}), got {other}", earlier.display()),
        Ok(_) => panic!("a theme with missing files must not load"),
    }

    // With every file present again, the corrupt albedo is the first failure.
    write_seeded_textures(&theme, dir.path());
    std::fs::write(&corrupt, b"not a png").expect("corrupt albedo");
    match load_theme_texture_arrays(&theme, dir.path()) {
        Err(TerrainThemeError::Image(message)) => {
            assert!(
                message.contains(&corrupt.display().to_string()),
                "{message}"
            );
        }
        Err(other) => panic!("expected an Image error, got {other}"),
        Ok(_) => panic!("a theme with a corrupt file must not load"),
    }
}
