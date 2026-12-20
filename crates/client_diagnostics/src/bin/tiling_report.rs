//! Prints the map-look plan's tiling (T-1) and macro-structure (T-2) figures for one top-down
//! terrain capture (plan `2026-12-16-map-look` §6, WP0).
//!
//! Usage: `tiling_report --capture <topdown.png> --map <map.scmap.ron> [--px-per-unit 8]
//! [--min-side 12] [--margin 1]`.
//!
//! The capture is one made by `terrain_preview --pose topdown --map <map>`: the map centred in
//! the image at `--px-per-unit` pixels per world unit, world `+x` right and `+z` down. For each
//! ground kind (grass, metal plate, dirt) the report finds the largest rectangle of flat cells of
//! that kind on one plateau whose sides are both at least `--min-side` cells, shrinks it by
//! `--margin` cells (the splat's warped transition), and measures it with
//! `client_diagnostics::tiling_metric`. A kind with no such rectangle is reported as such. One
//! Markdown table row per kind goes to stdout, so the figures paste into the evidence file.
//! Exit code 0 on success, 1 on any error (named on stderr).

use clap::Parser;
use client_diagnostics::tiling_metric::{
    flat_kind_mask, largest_rectangle, luminance_region, measure_region, LookBands, TopDownFraming,
};
use sim_map::grid::TerrainKind;
use sim_map::map_format::MapFile;
use std::path::PathBuf;
use std::process::ExitCode;

/// Command line of `tiling_report`.
#[derive(Parser, Debug)]
#[command(about = "Tiling (T-1) and macro-structure (T-2) figures of a top-down terrain capture")]
struct Args {
    /// The top-down capture (PNG).
    #[arg(long)]
    capture: PathBuf,
    /// The map the capture shows (`*.scmap.ron`).
    #[arg(long)]
    map: PathBuf,
    /// Pixels per world unit of the capture.
    #[arg(long, default_value_t = 8.0)]
    px_per_unit: f64,
    /// Smallest side, in cells, of a measured rectangle.
    #[arg(long, default_value_t = 12)]
    min_side: usize,
    /// Cells trimmed from every side of the rectangle before measuring.
    #[arg(long, default_value_t = 1)]
    margin: u32,
}

/// Why the report could not be made.
#[derive(Debug, thiserror::Error)]
enum ReportError {
    /// The capture could not be read.
    #[error("cannot read the capture {path:?}: {source}")]
    Capture {
        path: PathBuf,
        #[source]
        source: image::ImageError,
    },
    /// The map could not be loaded.
    #[error("cannot load the map {path:?}: {source}")]
    Map {
        path: PathBuf,
        #[source]
        source: sim_map::map_format::MapFormatError,
    },
    /// The map does not fit the capture at the given scale.
    #[error(
        "a {map_w}x{map_h} map at {ppu} px per unit does not fit the {image_w}x{image_h} capture"
    )]
    DoesNotFit {
        map_w: u32,
        map_h: u32,
        ppu: f64,
        image_w: u32,
        image_h: u32,
    },
    /// A region could not be measured.
    #[error("{kind:?}: {source}")]
    Metric {
        kind: TerrainKind,
        #[source]
        source: client_diagnostics::tiling_metric::TilingMetricError,
    },
}

fn main() -> ExitCode {
    match run(&Args::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("tiling_report failed: {error}");
            ExitCode::FAILURE
        }
    }
}

/// Measures every ground kind of the map in the capture and prints one row per kind.
fn run(args: &Args) -> Result<(), ReportError> {
    let capture = image::open(&args.capture)
        .map_err(|source| ReportError::Capture {
            path: args.capture.clone(),
            source,
        })?
        .to_rgba8();
    let map = MapFile::load(&args.map)
        .and_then(|file| file.decode())
        .and_then(|doc| doc.to_game_map())
        .map_err(|source| ReportError::Map {
            path: args.map.clone(),
            source,
        })?;
    let (map_w, map_h) = (map.width(), map.height());
    let image = (capture.width(), capture.height());
    if f64::from(map_w) * args.px_per_unit > f64::from(image.0)
        || f64::from(map_h) * args.px_per_unit > f64::from(image.1)
    {
        return Err(ReportError::DoesNotFit {
            map_w,
            map_h,
            ppu: args.px_per_unit,
            image_w: image.0,
            image_h: image.1,
        });
    }
    let framing = TopDownFraming::centred(args.px_per_unit, (map_w, map_h), image);
    println!("| Capture | Kind | Cells (x, y, w, h) | Peak | Lag (units) | Median abs ACF | Block-mean std |");
    println!("|---|---|---|---:|---:|---:|---:|");
    for kind in [
        TerrainKind::Grass,
        TerrainKind::MetalPlate,
        TerrainKind::Dirt,
    ] {
        let mask = flat_kind_mask(&map, kind);
        let rect = largest_rectangle(&mask, map_w as usize, map_h as usize, args.min_side)
            .and_then(|rect| rect.inset(args.margin));
        let name = args.capture.display();
        let Some(rect) = rect else {
            println!(
                "| {name} | {kind:?} | none of {0}x{0} | | | | |",
                args.min_side
            );
            continue;
        };
        let (xs, ys) = framing.pixels(rect);
        let look = luminance_region(&capture, xs, ys)
            .and_then(|plane| measure_region(&plane, args.px_per_unit, LookBands::PLAN))
            .map_err(|source| ReportError::Metric { kind, source })?;
        println!(
            "| {name} | {kind:?} | {}, {}, {}, {} | {:.3} | {:.2} | {:.3} | {:.4} |",
            rect.x,
            rect.y,
            rect.width,
            rect.height,
            look.peak.value,
            look.peak_lag_units,
            look.median_abs_acf,
            look.block_mean_std,
        );
    }
    Ok(())
}
