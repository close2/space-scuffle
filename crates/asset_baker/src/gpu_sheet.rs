//! The owner's comparison sheets of `encode-gpu` (plan
//! `docs/plans/2026-12-16-flipbook-media-memory.md`, D-7, Amendment 1 §A1.5 step 4, and
//! Amendment 2 §A2.3: the owner's acceptance sheet).
//!
//! # Responsibility
//! - [`seeded_atlases`] draws per faction two identities by a seeded digest of their slug;
//!   [`sheet_atlases`] adds the four lowest D-7 colour PSNRs not already drawn.
//! - [`write_sheet`] writes the mip-0 sheet: per row the PNG frame and the frame decoded from
//!   the shipped KTX2, both over a checkerboard.
//! - [`write_play_sheet`] writes the play-scale sheet: per row the reference chain and the BC7
//!   chain drawn by the CPU trilinear sampler at 262, 58 and 19 px over mid grey, natively and
//!   magnified 4× nearest-neighbour, plus a 2-second animation of both chains side by side at
//!   24 fps with frame blending (D-8), encoded by `ffmpeg`.
//! - [`write_owner_sheet`] writes the owner's acceptance sheet (§A2.3): rows of the 8 seeded
//!   identities (their middle frame) and of the [`MOST_CHANGED_ROWS`] most-changed frames (one
//!   per atlas, ranked by `perceptual::most_changed`), each with (1) master and decode at
//!   512 px over a checkerboard, (2) the same over the terrain's mid tone (mid grey, as the
//!   play-scale sheet), (3) the play-scale pair at 262, 58 and 19 px, natively and 4×, and (4) a
//!   ΔE₀₀ heat map on a fixed 0–10 scale; animations of the most-changed rows; and `sheet.md`,
//!   which names each row's rank, atlas, slice and frame and lists its D-7 and D-7′ numbers.
//!
//! # How it fits
//! A binary module of `asset_baker`; `gpu_cli` calls it after encoding or checking.
//!
//! # Invariants
//! - The BC7 chain of the play-scale sheet is encoded in memory from the master, so the sheet
//!   shows BC7 even for an identity whose shipped file is RGBA8; the owner's sheet instead
//!   decodes the written KTX2, so it shows exactly the encode that would be committed.
//! - A failure of `ffmpeg` is an error, never a skipped animation.

use asset_baker::gpu_texture::perceptual::{
    delta_e_over, draw, most_changed, RankedFrame, D7_PRIME_BARS, MID_GREY,
};
use asset_baker::gpu_texture::sampler::{linear_to_srgb_unit, over, srgb_to_linear, LinearChain};
use asset_baker::gpu_texture::{
    frame_pair, reference_and_bc7_chains, reference_and_shipped_chains, CheckReport,
    GpuFormatPolicy,
};
use asset_baker::manifest::FlipbookAtlasMeta;
use asset_baker::masters::AtlasStore;
use image::{imageops, Rgba, RgbaImage};
use std::collections::BTreeMap;
use std::error::Error;
use std::fmt::Write as _;
use std::num::NonZeroUsize;
use std::path::Path;

/// Result of a sheet; any error ends the command.
type SheetResult<T = ()> = Result<T, Box<dyn Error>>;

/// The on-screen sizes of the play-scale sheet, in pixels (§A1.5).
const PLAY_SIZES: [u32; 3] = [262, 58, 19];
/// Nearest-neighbour magnification of the play-scale sheet's second row of tiles.
const MAGNIFY: u32 = 4;
/// Gap between tiles, in pixels.
const GAP: u32 = 8;
/// Frames per second of the animations.
const ANIMATION_FPS: u32 = 24;
/// Length of each animation, in output frames (2 seconds).
const ANIMATION_FRAMES: u32 = 2 * ANIMATION_FPS;
/// The size an animation shows magnified beside the 262-px pair.
const ANIMATION_SMALL: u32 = 58;
/// Rows of the owner's sheet chosen by the most-changed ranking (§A2.3).
pub(crate) const MOST_CHANGED_ROWS: usize = 8;
/// The top of the heat map's fixed scale, in ΔE₀₀ (§A2.3); larger values show as the top.
const HEAT_SCALE_MAX: f32 = 10.0;
/// Height of the heat map's legend strip, in pixels.
const LEGEND_HEIGHT: u32 = 24;
/// The colour of a heat-map texel outside the footprint (both alphas 0).
const OUTSIDE_FOOTPRINT: Rgba<u8> = Rgba([40, 40, 40, 255]);

/// What every sheet reads: the asset root (catalog), the atlas directory, the per-atlas
/// measurements, the seed of the draw, the worker threads and the owner's format list.
pub(crate) struct SheetInputs<'a> {
    /// The asset root.
    pub root: &'a Path,
    /// The directory of the atlases and their KTX2 files, and where their masters are.
    pub store: AtlasStore<'a>,
    /// The measurements by atlas.
    pub reports: &'a BTreeMap<String, CheckReport>,
    /// The seed of the draw of identities.
    pub seed: u64,
    /// Worker threads.
    pub threads: NonZeroUsize,
    /// `media_style.ron`'s `gpu_format`.
    pub policy: &'a GpuFormatPolicy,
}

/// Per faction, the two atlases first by the seeded digest (BLAKE3 of `"<seed>:<slug>"`) of
/// their slug, among the units the reports hold; factions in name order.
pub(crate) fn seeded_atlases(
    root: &Path,
    reports: &BTreeMap<String, CheckReport>,
    seed: u64,
) -> SheetResult<Vec<String>> {
    let catalog = asset_baker::load_catalogs(root)?.units;
    let mut by_faction: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();
    for archetype in catalog.archetypes() {
        if reports.contains_key(&archetype.slug) {
            let key = blake3::hash(format!("{seed}:{}", archetype.slug).as_bytes())
                .to_hex()
                .to_string();
            by_faction
                .entry(archetype.faction.to_string())
                .or_default()
                .push((key, archetype.slug.clone()));
        }
    }
    let mut chosen: Vec<String> = Vec::new();
    for slugs in by_faction.values_mut() {
        slugs.sort();
        chosen.extend(slugs.iter().take(2).map(|(_, slug)| slug.clone()));
    }
    Ok(chosen)
}

/// The mip-0 and play-scale sheets' identities: [`seeded_atlases`], then the four lowest D-7
/// colour PSNRs not already drawn.
pub(crate) fn sheet_atlases(
    root: &Path,
    reports: &BTreeMap<String, CheckReport>,
    seed: u64,
) -> SheetResult<Vec<String>> {
    let mut chosen = seeded_atlases(root, reports, seed)?;
    let seeded = chosen.len();
    let mut worst: Vec<(&String, f64)> = reports
        .iter()
        .filter_map(|(atlas, r)| r.d7.map(|d7| (atlas, d7.colour_psnr_db)))
        .collect();
    worst.sort_by(|a, b| a.1.total_cmp(&b.1));
    for (atlas, _) in worst {
        if chosen.len() >= seeded + 4 {
            break;
        }
        if !chosen.contains(atlas) {
            chosen.push(atlas.clone());
        }
    }
    Ok(chosen)
}

/// A frame drawn over a checkerboard, so its alpha shows.
fn over_checker(frame: &RgbaImage) -> RgbaImage {
    RgbaImage::from_fn(frame.width(), frame.height(), |x, y| {
        let back: u16 = if (x / 16 + y / 16) % 2 == 0 { 96 } else { 160 };
        let texel = frame.get_pixel(x, y);
        let a = u16::from(texel[3]);
        let mix = |c: u8| {
            u8::try_from((u16::from(c) * a + back * (255 - a) + 127) / 255).unwrap_or(u8::MAX)
        };
        Rgba([mix(texel[0]), mix(texel[1]), mix(texel[2]), 255])
    })
}

/// A number with two decimals, or `-`.
fn cell(value: Option<f64>) -> String {
    value.map_or_else(|| "-".into(), |v| format!("{v:.2}"))
}

/// Writes `sheet.png` (per row: PNG frame, decoded frame of the shipped KTX2, each over a
/// checkerboard; the middle frame of the atlas) and `sheet.md` (what each row is) into `out`.
pub(crate) fn write_sheet(inputs: &SheetInputs<'_>, out: &Path) -> SheetResult {
    let (store, reports) = (inputs.store, inputs.reports);
    let atlases = sheet_atlases(inputs.root, reports, inputs.seed)?;
    std::fs::create_dir_all(out)?;
    let mut rows = Vec::new();
    let mut index = String::from(
        "# Mip-0 comparison sheet\n\nLeft: the PNG master's frame; right: the same frame decoded from the shipped KTX2 (mip 0). Both over a checkerboard.\n\n| Row | Atlas | Format | Frame | Colour PSNR (dB) | Alpha PSNR (dB) |\n|---|---|---|---|---|---|\n",
    );
    for (row, atlas) in atlases.iter().enumerate() {
        let (master, decoded, frame) = frame_pair(store, atlas, None, inputs.policy)?;
        let r = reports.get(atlas);
        let d7 = r.and_then(|r| r.d7);
        let _ = writeln!(
            index,
            "| {row} | {atlas} | {} | {frame} | {} | {} |",
            r.map_or("-".into(), |r| r.format.to_string()),
            cell(d7.map(|d| d.colour_psnr_db)),
            cell(d7.map(|d| d.alpha_psnr_db)),
        );
        rows.push((over_checker(&master), over_checker(&decoded)));
    }
    let side = rows.first().map_or(1, |(m, _)| m.width());
    let height = side * u32::try_from(rows.len()).unwrap_or(0).max(1);
    let mut sheet = RgbaImage::new(side * 2, height);
    for (i, (master, decoded)) in rows.iter().enumerate() {
        let y = i64::from(side) * i64::try_from(i).unwrap_or(i64::MAX);
        imageops::replace(&mut sheet, master, 0, y);
        imageops::replace(&mut sheet, decoded, i64::from(side), y);
    }
    sheet.save(out.join("sheet.png"))?;
    std::fs::write(out.join("sheet.md"), index)?;
    println!(
        "==> Wrote the comparison sheet of {} atlases to {}",
        rows.len(),
        out.display()
    );
    Ok(())
}

/// An sRGB 0–255 drawing of `size` × `size` pixels as an opaque image.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "values are rounded and clamped to 0..=255 before the cast"
)]
fn to_image(pixels: &[[f32; 3]], size: u32) -> RgbaImage {
    let byte = |v: f32| v.round().clamp(0.0, 255.0) as u8;
    RgbaImage::from_fn(size, size, |x, y| {
        let p = pixels[(y * size + x) as usize];
        Rgba([byte(p[0]), byte(p[1]), byte(p[2]), 255])
    })
}

/// `image` magnified `MAGNIFY` times, nearest-neighbour.
fn magnified(image: &RgbaImage) -> RgbaImage {
    imageops::resize(
        image,
        image.width() * MAGNIFY,
        image.height() * MAGNIFY,
        imageops::FilterType::Nearest,
    )
}

/// Places `tiles` left to right with [`GAP`] between them on a dark canvas.
fn strip(tiles: &[RgbaImage]) -> RgbaImage {
    let width = tiles.iter().map(RgbaImage::width).sum::<u32>()
        + GAP * u32::try_from(tiles.len().saturating_sub(1)).unwrap_or(0);
    let height = tiles.iter().map(RgbaImage::height).max().unwrap_or(1);
    let mut out = RgbaImage::from_pixel(width, height, Rgba([24, 24, 24, 255]));
    let mut x = 0_i64;
    for tile in tiles {
        imageops::replace(&mut out, tile, x, 0);
        x += i64::from(tile.width() + GAP);
    }
    out
}

/// Stacks `rows` top to bottom with [`GAP`] between them.
fn stack(rows: &[RgbaImage]) -> RgbaImage {
    let width = rows.iter().map(RgbaImage::width).max().unwrap_or(1);
    let height = rows.iter().map(RgbaImage::height).sum::<u32>()
        + GAP * u32::try_from(rows.len().saturating_sub(1)).unwrap_or(0);
    let mut out = RgbaImage::from_pixel(width, height, Rgba([24, 24, 24, 255]));
    let mut y = 0_i64;
    for row in rows {
        imageops::replace(&mut out, row, 0, y);
        y += i64::from(row.height() + GAP);
    }
    out
}

/// The slice of `meta` that holds `frame` (its first frame and length), or the whole atlas,
/// and whether it loops.
fn slice_of(meta: &FlipbookAtlasMeta, frame: u32) -> (u32, u32, bool) {
    let (_, start, count, looping) = named_slice_of(meta, frame);
    (start, count, looping)
}

/// As [`slice_of`], with the slice's file-name stem (`idle`, `damaged_attack`, `enter`;
/// `atlas` when no slice holds the frame).
fn named_slice_of(meta: &FlipbookAtlasMeta, frame: u32) -> (&'static str, u32, u32, bool) {
    meta.slices()
        .find(|(_, s)| s.start_frame <= frame && frame < s.start_frame + s.frame_count)
        .map_or(("atlas", 0, meta.total_frames, true), |(key, s)| {
            (key.stem(), s.start_frame, s.frame_count, s.looping)
        })
}

/// Linear straight RGBA samples of `chain` drawn `size` pixels wide at phase 0.
#[expect(
    clippy::cast_precision_loss,
    reason = "pixel indices and sizes are far below 2^24"
)]
fn samples(chain: &LinearChain, size: u32) -> Vec<[f32; 4]> {
    let side = chain.levels.first().map_or(1, |l| l.width) as f32;
    let scale = side / size as f32;
    let lod = chain.lod_for(size);
    (0..size * size)
        .map(|i| {
            let (x, y) = ((i % size) as f32 + 0.5, (i / size) as f32 + 0.5);
            chain.trilinear(x * scale, y * scale, lod)
        })
        .collect()
}

/// The blend of two frames' drawings at weight `w` of the second (D-8), composited over mid
/// grey, as an image.
fn blended(a: &LinearChain, b: &LinearChain, w: f32, size: u32) -> RgbaImage {
    let backdrop = srgb_to_linear(MID_GREY);
    let pixels: Vec<[f32; 3]> = samples(a, size)
        .into_iter()
        .zip(samples(b, size))
        .map(|(sa, sb)| {
            let mixed: [f32; 4] = std::array::from_fn(|c| sa[c] * (1.0 - w) + sb[c] * w);
            over(mixed, backdrop).map(linear_to_srgb_unit)
        })
        .collect();
    to_image(&pixels, size)
}

/// The two frames shown at output frame `k` of a slice of `count` frames played at `fps`, and
/// the weight of the second (D-8: loops wrap; a once slice holds its last frame unblended).
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "frame positions are small, non-negative and floored before the cast"
)]
fn frame_at(k: u32, fps: u32, count: u32, looping: bool) -> (usize, usize, f32) {
    let position = k as f32 * fps as f32 / ANIMATION_FPS as f32;
    let whole = position.floor();
    let weight = position - whole;
    let count = count.max(1);
    let first = whole as u32;
    if looping {
        (
            (first % count) as usize,
            ((first + 1) % count) as usize,
            weight,
        )
    } else if first + 1 >= count {
        ((count - 1) as usize, (count - 1) as usize, 0.0)
    } else {
        (first as usize, (first + 1) as usize, weight)
    }
}

/// Writes the 2-second animation of one row (reference | BC7 at 262 px, then both at
/// [`ANIMATION_SMALL`] px magnified) to `<out>/<name>.mp4` with `ffmpeg`.
fn write_animation(
    out: &Path,
    name: &str,
    meta: &FlipbookAtlasMeta,
    chains: &[(LinearChain, LinearChain)],
    looping: bool,
) -> SheetResult {
    let frames_dir = out.join(format!(".{name}.frames"));
    std::fs::create_dir_all(&frames_dir)?;
    let count = u32::try_from(chains.len()).unwrap_or(u32::MAX);
    for k in 0..ANIMATION_FRAMES {
        let (a, b, w) = frame_at(k, meta.fps, count, looping);
        let (ra, ta) = &chains[a];
        let (rb, tb) = &chains[b];
        let tiles = [
            blended(ra, rb, w, PLAY_SIZES[0]),
            blended(ta, tb, w, PLAY_SIZES[0]),
            magnified(&blended(ra, rb, w, ANIMATION_SMALL)),
            magnified(&blended(ta, tb, w, ANIMATION_SMALL)),
        ];
        strip(&tiles).save(frames_dir.join(format!("{k:03}.png")))?;
    }
    let video = out.join(format!("{name}.mp4"));
    let status = std::process::Command::new("ffmpeg")
        .args(["-y", "-loglevel", "error", "-framerate"])
        .arg(ANIMATION_FPS.to_string())
        .arg("-i")
        .arg(frames_dir.join("%03d.png"))
        .args(["-c:v", "libx264", "-crf", "10", "-pix_fmt", "yuv420p"])
        .arg(&video)
        .status()?;
    if !status.success() {
        return Err(format!("ffmpeg failed ({status}) writing {}", video.display()).into());
    }
    std::fs::remove_dir_all(&frames_dir)?;
    Ok(())
}

/// The static tiles of one row: reference and BC7 at each of [`PLAY_SIZES`], natively and
/// magnified, as one image.
fn row_image(reference: &LinearChain, test: &LinearChain) -> RgbaImage {
    let backdrop = srgb_to_linear(MID_GREY);
    let mut native = Vec::new();
    let mut large = Vec::new();
    for size in PLAY_SIZES {
        for chain in [reference, test] {
            let tile = to_image(&draw(chain, size, (0.0, 0.0), backdrop), size);
            large.push(magnified(&tile));
            native.push(tile);
        }
    }
    stack(&[strip(&native), strip(&large)])
}

/// Writes the play-scale sheet of §A1.5 into `out`: per row `row_NN_<atlas>.png` and
/// `row_NN_<atlas>.mp4`, all rows' native tiles in `sheet.png`, and `sheet.md`.
pub(crate) fn write_play_sheet(inputs: &SheetInputs<'_>, out: &Path) -> SheetResult {
    let (store, reports, threads) = (inputs.store, inputs.reports, inputs.threads);
    let atlases = sheet_atlases(inputs.root, reports, inputs.seed)?;
    std::fs::create_dir_all(out)?;
    let mut index = String::from(
        "# Play-scale comparison sheet (D-7′, plan Amendment 1 §A1.5)\n\nEach row: the master's chain and the BC7 chain (encoded in memory), drawn by the CPU trilinear sampler at 262, 58 and 19 px over mid grey (sRGB 128); the pairs are reference | BC7 at each size, natively (top) and magnified 4× nearest-neighbour (bottom). Each animation: 2 s at 24 fps with frame blending (D-8), reference | BC7 at 262 px, then at 58 px magnified 4×.\n\n| Row | Atlas | Shipped format | Fallback | Frame | Slice frames | Image | Animation |\n|---|---|---|---|---|---|---|---|\n",
    );
    let mut natives = Vec::new();
    for (row, atlas) in atlases.iter().enumerate() {
        let report = reports.get(atlas);
        let meta = FlipbookAtlasMeta::load_from_ron(&store.manifest(atlas))?;
        let frame = meta.total_frames / 2;
        let (start, count, looping) = slice_of(&meta, frame);
        let frames: Vec<u32> = (start..start + count).collect();
        let (meta, chains) = reference_and_bc7_chains(store, atlas, &frames, threads)?;
        let linear: Vec<(LinearChain, LinearChain)> = chains
            .iter()
            .map(|(r, t)| (LinearChain::from_srgb(r), LinearChain::from_srgb(t)))
            .collect();
        let (reference, test) = &linear[(frame - start) as usize];
        let image = row_image(reference, test);
        let name = format!("row_{row:02}_{atlas}");
        image.save(out.join(format!("{name}.png")))?;
        natives.push(imageops::crop_imm(&image, 0, 0, image.width(), PLAY_SIZES[0]).to_image());
        write_animation(out, &name, &meta, &linear, looping)?;
        let _ = writeln!(
            index,
            "| {row} | {atlas} | {} | {} | {frame} | {start}–{} | [{name}.png]({name}.png) | [{name}.mp4]({name}.mp4) |",
            report.map_or("-".into(), |r| r.format.to_string()),
            report.and_then(|r| r.fallback.clone()).unwrap_or_else(|| "-".into()),
            start + count - 1,
        );
        println!("==> Play-scale row {row}: {atlas}");
    }
    stack(&natives).save(out.join("sheet.png"))?;
    std::fs::write(out.join("sheet.md"), index)?;
    println!(
        "==> Wrote the play-scale sheet of {} atlases to {}",
        atlases.len(),
        out.display()
    );
    Ok(())
}

/// One row of the owner's sheet: why it is there, its atlas and frame.
struct OwnerRow {
    /// "seeded" or "most-changed #k".
    kind: String,
    /// The atlas.
    atlas: String,
    /// The frame (array layer).
    frame: u32,
    /// The frame's change (p99 ΔE₀₀), when measured.
    p99: Option<f64>,
    /// Whether the row gets an animation (the most-changed rows).
    animate: bool,
}

/// The owner sheet's rows: the seeded identities at their middle frame, then the
/// [`MOST_CHANGED_ROWS`] most-changed frames.
fn owner_rows(inputs: &SheetInputs<'_>) -> SheetResult<Vec<OwnerRow>> {
    let change_of = |atlas: &str, frame: u32| {
        inputs
            .reports
            .get(atlas)
            .and_then(|r| r.perceptual.as_ref())
            .and_then(|p| p.changes.iter().find(|c| c.frame == frame as usize))
            .map(|c| c.p99)
    };
    let mut rows = Vec::new();
    for atlas in seeded_atlases(inputs.root, inputs.reports, inputs.seed)? {
        let meta = FlipbookAtlasMeta::load_from_ron(&inputs.store.manifest(&atlas))?;
        let frame = meta.total_frames / 2;
        rows.push(OwnerRow {
            kind: "seeded".into(),
            p99: change_of(&atlas, frame),
            atlas,
            frame,
            animate: false,
        });
    }
    let changes = inputs.reports.iter().filter_map(|(atlas, r)| {
        r.perceptual
            .as_ref()
            .map(|p| (atlas.as_str(), p.changes.as_slice()))
    });
    for (rank, RankedFrame { atlas, change }) in most_changed(changes, MOST_CHANGED_ROWS)
        .into_iter()
        .enumerate()
    {
        rows.push(OwnerRow {
            kind: format!("most-changed #{}", rank + 1),
            atlas,
            frame: u32::try_from(change.frame)?,
            p99: Some(change.p99),
            animate: true,
        });
    }
    Ok(rows)
}

/// A frame composited over the 8-bit grey `backdrop` in linear light, as an opaque image.
fn over_grey(frame: &RgbaImage, backdrop: u8) -> RgbaImage {
    let back = srgb_to_linear(backdrop);
    let pixels: Vec<[f32; 3]> = frame
        .pixels()
        .map(|p| {
            let a = f32::from(p[3]) / 255.0;
            let sample: [f32; 4] = [
                srgb_to_linear(p[0]) * a,
                srgb_to_linear(p[1]) * a,
                srgb_to_linear(p[2]) * a,
                a,
            ];
            over(sample, back).map(linear_to_srgb_unit)
        })
        .collect();
    to_image(&pixels, frame.width())
}

/// The heat map's colour of `value` ΔE₀₀ on the fixed scale 0 to [`HEAT_SCALE_MAX`]: black,
/// blue, magenta, orange, yellow-white, linearly between the stops; above the scale, the top.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "the position is clamped to the stops' range and the channels to 0..=255"
)]
fn heat_colour(value: f32) -> Rgba<u8> {
    const STOPS: [[f32; 3]; 5] = [
        [0.0, 0.0, 0.0],
        [40.0, 40.0, 220.0],
        [200.0, 40.0, 200.0],
        [250.0, 140.0, 30.0],
        [255.0, 255.0, 200.0],
    ];
    let position = (value / HEAT_SCALE_MAX).clamp(0.0, 1.0) * (STOPS.len() - 1) as f32;
    let low = (position.floor() as usize).min(STOPS.len() - 2);
    let t = position - low as f32;
    let channel = |c: usize| {
        (STOPS[low][c] * (1.0 - t) + STOPS[low + 1][c] * t)
            .round()
            .clamp(0.0, 255.0) as u8
    };
    Rgba([channel(0), channel(1), channel(2), 255])
}

/// The ΔE₀₀ heat map of `decoded` against `master` (mip 0, over mid grey) with its legend strip
/// (0 at the left to [`HEAT_SCALE_MAX`] at the right) below.
#[expect(
    clippy::cast_precision_loss,
    reason = "legend columns are far below 2^24"
)]
fn heat_map(master: &RgbaImage, decoded: &RgbaImage) -> RgbaImage {
    let (delta, footprint) = delta_e_over(master, decoded, MID_GREY);
    let (width, height) = (master.width(), master.height());
    let mut out =
        RgbaImage::from_pixel(width, height + GAP + LEGEND_HEIGHT, Rgba([24, 24, 24, 255]));
    for (i, (value, inside)) in delta.iter().zip(&footprint).enumerate() {
        let (x, y) = (
            u32::try_from(i).unwrap_or(u32::MAX) % width,
            u32::try_from(i).unwrap_or(u32::MAX) / width,
        );
        let colour = if *inside {
            heat_colour(*value)
        } else {
            OUTSIDE_FOOTPRINT
        };
        out.put_pixel(x, y, colour);
    }
    let span = width.saturating_sub(1).max(1) as f32;
    for x in 0..width {
        let colour = heat_colour(x as f32 / span * HEAT_SCALE_MAX);
        for y in height + GAP..height + GAP + LEGEND_HEIGHT {
            out.put_pixel(x, y, colour);
        }
    }
    out
}

/// D-7 and the worst D-7′ places of `atlas` (information) as Markdown cells.
fn measure_cells(report: Option<&CheckReport>) -> String {
    let d7 = report.and_then(|r| r.d7).map_or_else(
        || "- / - / -".to_string(),
        |d| {
            format!(
                "{:.2} / {:.2} / {}",
                d.colour_psnr_db, d.alpha_psnr_db, d.max_alpha_error
            )
        },
    );
    let prime = report.and_then(|r| r.perceptual.as_ref()).map_or_else(
        || "-".to_string(),
        |p| {
            let w = D7_PRIME_BARS.worst(p);
            format!(
                "{} {:.2} ({:+.2}); {} {:.2} ({:+.2}); {} {:.2} ({:+.2})",
                w.p1.0, w.p1.1, w.p1.2, w.p2.0, w.p2.1, w.p2.2, w.p3.0, w.p3.1, w.p3.2
            )
        },
    );
    format!("{d7} | {prime}")
}

/// Writes one row of the owner's sheet: `row_NN_<atlas>.png` (columns 1 to 4), and for a
/// most-changed row `row_NN_<atlas>.mp4`; returns the row's overview tile (columns 1, 2 and 4)
/// and its index line.
fn write_owner_row(
    inputs: &SheetInputs<'_>,
    out: &Path,
    (number, row): (usize, &OwnerRow),
) -> SheetResult<(RgbaImage, String)> {
    let meta = FlipbookAtlasMeta::load_from_ron(&inputs.store.manifest(&row.atlas))?;
    let (slice, start, count, looping) = named_slice_of(&meta, row.frame);
    let frames: Vec<u32> = if row.animate {
        (start..start + count).collect()
    } else {
        vec![row.frame]
    };
    let (meta, chains) =
        reference_and_shipped_chains(inputs.store, &row.atlas, &frames, inputs.policy)?;
    let at = frames.iter().position(|f| *f == row.frame).unwrap_or(0);
    let (master_chain, shipped_chain) = &chains[at];
    let (master, decoded) = (&master_chain[0], &shipped_chain[0]);
    let linear: Vec<(LinearChain, LinearChain)> = chains
        .iter()
        .map(|(r, t)| (LinearChain::from_srgb(r), LinearChain::from_srgb(t)))
        .collect();
    let checker = strip(&[over_checker(master), over_checker(decoded)]);
    let grey = strip(&[over_grey(master, MID_GREY), over_grey(decoded, MID_GREY)]);
    let heat = heat_map(master, decoded);
    let play = row_image(&linear[at].0, &linear[at].1);
    let name = format!("row_{number:02}_{}", row.atlas);
    strip(&[checker.clone(), grey.clone(), play, heat.clone()])
        .save(out.join(format!("{name}.png")))?;
    let animation = if row.animate {
        write_animation(out, &name, &meta, &linear, looping)?;
        format!("[{name}.mp4]({name}.mp4)")
    } else {
        "-".into()
    };
    let report = inputs.reports.get(&row.atlas);
    let line = format!(
        "| {number} | {} | {} | {} | {slice} ({start}–{}) | {} | {} | {} | {} | [{name}.png]({name}.png) | {animation} |",
        row.kind,
        row.atlas,
        report.map_or("-".into(), |r| r.format.to_string()),
        start + count - 1,
        row.frame,
        row.p99.map_or_else(|| "-".into(), |v| format!("{v:.3}")),
        measure_cells(report),
        report
            .and_then(|r| r.fallback.clone())
            .unwrap_or_else(|| "-".into()),
    );
    Ok((strip(&[checker, grey, heat]), line))
}

/// Writes the owner's acceptance sheet of §A2.3 into `out`: `row_NN_<atlas>.png` per row
/// (columns 1 to 4), `row_NN_<atlas>.mp4` for each most-changed row, `sheet.png` (every row's
/// columns 1, 2 and 4) and `sheet.md`.
pub(crate) fn write_owner_sheet(inputs: &SheetInputs<'_>, out: &Path) -> SheetResult {
    let rows = owner_rows(inputs)?;
    std::fs::create_dir_all(out)?;
    let mut index = format!(
        "# BC7 acceptance sheet (plan 2026-12-16-flipbook-media-memory.md Amendment 2 §A2.3; Q0241 (a))\n\n\
         Rows 0–{}: identities drawn with seed {} (two per faction, the middle frame). The other rows: the {MOST_CHANGED_ROWS} most-changed frames, at most one per atlas, ranked by the 99th percentile of ΔE₀₀ over the frame's footprint at mip 0 over mid grey (sRGB 128); ties by atlas name, then frame. The full per-frame ranking is in the report.\n\n\
         Each row image, left to right: (1) PNG master | KTX2 decode at 512 px over a checkerboard; (2) the same over the terrain's mid tone (mid grey); (3) master | KTX2 at 262, 58 and 19 px drawn by the CPU trilinear sampler, natively (top) and magnified 4× nearest-neighbour (bottom); (4) the ΔE₀₀ heat map at a fixed scale of 0 (black) to 10 (pale yellow) or more, with the legend strip below it (dark grey: outside the footprint). The animations (most-changed rows): 2 s at 24 fps with frame blending (D-8), master | KTX2 at 262 px, then at 58 px magnified 4×.\n\n\
         D-7 and D-7′ are information, not bars (§A2.3); D-7′ cells give each measure's worst place, value and margin to the retired bar.\n\n\
         | Row | Kind | Atlas | Format | Slice (frames) | Frame | p99 ΔE₀₀ | D-7 colour / alpha PSNR (dB) / max alpha error | D-7′ worst P1; P2; P3 (margin) | Fallback | Image | Animation |\n\
         |---|---|---|---|---|---|---|---|---|---|---|---|\n",
        rows.iter().filter(|r| !r.animate).count().saturating_sub(1),
        inputs.seed,
    );
    let mut overview = Vec::new();
    for (number, row) in rows.iter().enumerate() {
        let (tile, line) = write_owner_row(inputs, out, (number, row))?;
        overview.push(tile);
        index.push_str(&line);
        index.push('\n');
        println!(
            "==> Owner sheet row {number}: {} ({}) frame {}",
            row.atlas, row.kind, row.frame
        );
    }
    stack(&overview).save(out.join("sheet.png"))?;
    std::fs::write(out.join("sheet.md"), index)?;
    println!(
        "==> Wrote the owner's sheet of {} rows to {}",
        rows.len(),
        out.display()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_loop_or_hold_with_blend_weights() {
        // 6 fps played at 24: four output frames per source frame.
        assert_eq!(frame_at(0, 6, 3, true), (0, 1, 0.0));
        assert_eq!(frame_at(2, 6, 3, true), (0, 1, 0.5));
        assert_eq!(frame_at(8, 6, 3, true), (2, 0, 0.0));
        // A once slice never blends past its last frame.
        assert_eq!(frame_at(8, 6, 3, false), (2, 2, 0.0));
        assert_eq!(frame_at(5, 6, 3, false), (1, 2, 0.25));
    }

    #[test]
    fn the_heat_scale_is_fixed_from_black_to_pale_yellow() {
        assert_eq!(heat_colour(0.0), Rgba([0, 0, 0, 255]));
        assert_eq!(heat_colour(HEAT_SCALE_MAX), Rgba([255, 255, 200, 255]));
        // Above the scale clamps to its top; a quarter of the scale is the second stop.
        assert_eq!(heat_colour(50.0), heat_colour(HEAT_SCALE_MAX));
        assert_eq!(heat_colour(HEAT_SCALE_MAX / 4.0), Rgba([40, 40, 220, 255]));
    }

    #[test]
    fn a_heat_map_marks_the_outside_of_the_footprint() {
        let master = RgbaImage::from_fn(8, 8, |x, _| {
            Rgba([120, 60, 30, if x < 4 { 255 } else { 0 }])
        });
        let map = heat_map(&master, &master);
        assert_eq!(map.dimensions(), (8, 8 + GAP + LEGEND_HEIGHT));
        // Equal frames: black inside the (dilated) footprint, grey beyond it.
        assert_eq!(*map.get_pixel(0, 0), Rgba([0, 0, 0, 255]));
        assert_eq!(*map.get_pixel(7, 0), OUTSIDE_FOOTPRINT);
    }
}
