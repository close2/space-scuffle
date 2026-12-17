//! The owner's comparison sheets of `encode-gpu` (plan
//! `docs/plans/2026-12-16-flipbook-media-memory.md`, D-7 and Amendment 1 §A1.5, step 4).
//!
//! # Responsibility
//! - [`sheet_atlases`] chooses the rows: per faction two identities by a seeded digest of their
//!   slug, then the four lowest D-7 colour PSNRs not already chosen.
//! - [`write_sheet`] writes the mip-0 sheet: per row the PNG frame and the frame decoded from
//!   the shipped KTX2, both over a checkerboard.
//! - [`write_play_sheet`] writes the play-scale sheet: per row the reference chain and the BC7
//!   chain drawn by the CPU trilinear sampler at 262, 58 and 19 px over mid grey, natively and
//!   magnified 4× nearest-neighbour, plus a 2-second animation of both chains side by side at
//!   24 fps with frame blending (D-8), encoded by `ffmpeg`.
//!
//! # How it fits
//! A binary module of `asset_baker`; `gpu_cli` calls it after encoding or checking.
//!
//! # Invariants
//! - The BC7 chain of the play-scale sheet is encoded in memory from the master, so the sheet
//!   shows BC7 even for an identity whose shipped file fell back to RGBA8.
//! - A failure of `ffmpeg` is an error, never a skipped animation.

use asset_baker::gpu_texture::perceptual::{draw, MID_GREY};
use asset_baker::gpu_texture::sampler::{linear_to_srgb_unit, over, srgb_to_linear, LinearChain};
use asset_baker::gpu_texture::{frame_pair, reference_and_bc7_chains, CheckReport};
use asset_baker::manifest::FlipbookAtlasMeta;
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

/// The sheet's identities: per faction the two atlases first by the seeded digest of their
/// slug, then the four lowest D-7 colour PSNRs not already drawn.
pub(crate) fn sheet_atlases(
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
    let mut worst: Vec<(&String, f64)> = reports
        .iter()
        .filter_map(|(atlas, r)| r.d7.map(|d7| (atlas, d7.colour_psnr_db)))
        .collect();
    worst.sort_by(|a, b| a.1.total_cmp(&b.1));
    for (atlas, _) in worst {
        if chosen.len() >= 2 * by_faction.len() + 4 {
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
pub(crate) fn write_sheet(
    root: &Path,
    dir: &Path,
    out: &Path,
    (reports, seed): (&BTreeMap<String, CheckReport>, u64),
) -> SheetResult {
    let atlases = sheet_atlases(root, reports, seed)?;
    std::fs::create_dir_all(out)?;
    let mut rows = Vec::new();
    let mut index = String::from(
        "# Mip-0 comparison sheet\n\nLeft: the PNG master's frame; right: the same frame decoded from the shipped KTX2 (mip 0). Both over a checkerboard.\n\n| Row | Atlas | Format | Frame | Colour PSNR (dB) | Alpha PSNR (dB) |\n|---|---|---|---|---|---|\n",
    );
    for (row, atlas) in atlases.iter().enumerate() {
        let (master, decoded, frame) = frame_pair(dir, atlas, None)?;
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
    meta.actions
        .values()
        .chain(meta.damaged.values())
        .chain(meta.morphs.values())
        .find(|s| s.start_frame <= frame && frame < s.start_frame + s.frame_count)
        .map_or((0, meta.total_frames, true), |s| {
            (s.start_frame, s.frame_count, s.looping)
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
pub(crate) fn write_play_sheet(
    root: &Path,
    dir: &Path,
    out: &Path,
    (reports, seed, threads): (&BTreeMap<String, CheckReport>, u64, NonZeroUsize),
) -> SheetResult {
    let atlases = sheet_atlases(root, reports, seed)?;
    std::fs::create_dir_all(out)?;
    let mut index = String::from(
        "# Play-scale comparison sheet (D-7′, plan Amendment 1 §A1.5)\n\nEach row: the master's chain and the BC7 chain (encoded in memory), drawn by the CPU trilinear sampler at 262, 58 and 19 px over mid grey (sRGB 128); the pairs are reference | BC7 at each size, natively (top) and magnified 4× nearest-neighbour (bottom). Each animation: 2 s at 24 fps with frame blending (D-8), reference | BC7 at 262 px, then at 58 px magnified 4×.\n\n| Row | Atlas | Shipped format | Fallback | Frame | Slice frames | Image | Animation |\n|---|---|---|---|---|---|---|---|\n",
    );
    let mut natives = Vec::new();
    for (row, atlas) in atlases.iter().enumerate() {
        let report = reports.get(atlas);
        let meta = FlipbookAtlasMeta::load_from_ron(&dir.join(format!("{atlas}.flipbook.ron")))?;
        let frame = meta.total_frames / 2;
        let (start, count, looping) = slice_of(&meta, frame);
        let frames: Vec<u32> = (start..start + count).collect();
        let (meta, chains) = reference_and_bc7_chains(dir, atlas, &frames, threads)?;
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
}
