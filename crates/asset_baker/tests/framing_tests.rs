//! Framing of wide Veo clips into square game frames (plan
//! `docs/plans/2026-11-04-veo-letterbox-bake.md`, decisions D-1 to D-5).
//!
//! # What these tests pin
//! - Structures (`BuildingDome`) are letterboxed: the whole 16:9 frame is kept, with bars in a
//!   colour measured from the clip's own border, so nothing at the side edges is lost.
//! - Units (`UnitSphere`) keep the centre crop, byte for byte as before.
//! - The policy, its overrides and the bar colour are data and provenance, never Rust identity.
//!
//! # Fixtures
//! Each test writes a synthetic clip with the real `/usr/bin/ffmpeg` into a temporary
//! directory: a slate backdrop `(44, 48, 74)` with a saturated green column at each side edge
//! that spans only the middle rows, so the top and bottom rows are pure backdrop. A centre crop
//! removes both columns; a letterbox keeps them. Identities are chosen from the shipped catalog
//! by render shape, never by name.

#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

mod common;

use asset_baker::framing::frame_to_square;
use asset_baker::prompts::MEDIA_STYLE_FILE;
use asset_baker::provenance::{provenance_path, MediaProvenance};
use asset_baker::{
    bake_framed_action_videos, BakeFraming, BakerError, FrameSpec, FramedBake, MediaStyle,
};
use common::cli::{baker, baker_with_assets, shipped_assets, shipped_catalog, text};
use common::style_text::{with_opaque_clips, with_section_overrides};
use image::RgbaImage;
use sim_types::enums::{AnimState, ShapeKind};
use std::path::{Path, PathBuf};

/// The commit that added the original Veo clips; any well-formed commit would do here.
const LEGACY_COMMIT: &str = "3d9a9c4428803292e470bb339454c892566dd44f";

/// Backdrop of the synthetic clips, as sRGB bytes.
const BACKDROP: [u8; 3] = [44, 48, 74];

/// Side of the baked square frames in these tests, in pixels.
const SIZE: u32 = 64;

/// The first catalog identity with a `BuildingDome` shape.
fn structure_slug() -> String {
    shipped_catalog()
        .archetypes()
        .find(|archetype| matches!(archetype.shape, ShapeKind::BuildingDome { .. }))
        .map(|archetype| archetype.slug.clone())
        .expect("the shipped catalog has a structure")
}

/// Writes a `width`×`height`, 1 s, 8 fps `yuv420p` clip: the backdrop with a 12 px green
/// column at each side edge over the middle half of the rows.
fn edge_column_clip(dir: &Path, name: &str, width: u32, height: u32) -> PathBuf {
    let output = dir.join(name);
    let [r, g, b] = BACKDROP;
    let top = height / 4 / 2 * 2;
    let rows = height / 2 / 2 * 2;
    let right = width - 12;
    let source = format!("color=c=0x{r:02X}{g:02X}{b:02X}:s={width}x{height}:r=8:d=1");
    let filter = format!(
        "drawbox=x=0:y={top}:w=12:h={rows}:color=0x00FF00:t=fill,\
         drawbox=x={right}:y={top}:w=12:h={rows}:color=0x00FF00:t=fill,format=yuv420p"
    );
    let status = std::process::Command::new("/usr/bin/ffmpeg")
        .args([
            "-v", "error", "-y", "-f", "lavfi", "-i", &source, "-vf", &filter,
        ])
        .args(["-c:v", "libx264", "-pix_fmt", "yuv420p"])
        .arg(&output)
        .status()
        .expect("ffmpeg runs");
    assert!(status.success(), "ffmpeg could not write {name}");
    output
}

/// Runs `bake-unit-videos` for `slug` with `clip` as its Idle clip and returns the atlas. The
/// fixture clip is not shot on the matte key, so the bundle declares `slug` `Opaque` (matte
/// v2's `per_clip`): these tests are about framing, which an opaque bake keeps as it was.
fn bake_idle(slug: &str, clip: &Path, videos: &Path, textures: &Path) -> RgbaImage {
    let bundle = bundle_with_style(|style| with_opaque_clips(&style, &[slug]));
    let output = baker_with_assets(bundle.path())
        .args(["bake-unit-videos", "--unit", slug, "--idle"])
        .arg(clip)
        .arg("--videos-dir")
        .arg(videos)
        .arg("--output-dir")
        .arg(textures)
        .arg("--legacy-veo")
        .arg(format!("idle={LEGACY_COMMIT}"))
        .args(["--size", &SIZE.to_string(), "--fps", "8"])
        .output()
        .expect("run baker");
    assert!(output.status.success(), "{}", text(&output));
    image::open(textures.join(format!("{slug}.png")))
        .expect("atlas decodes")
        .to_rgba8()
}

/// Whether `pixel` is the saturated green of the fixture's edge columns.
fn is_green(pixel: image::Rgba<u8>) -> bool {
    pixel[1] > 150 && pixel[0] < 110 && pixel[2] < 110
}

/// Whether frame `index` of `atlas` has a green pixel within `columns` of the given side.
fn green_near_edge(atlas: &RgbaImage, index: u32, columns: std::ops::Range<u32>) -> bool {
    (index * SIZE..(index + 1) * SIZE)
        .any(|y| columns.clone().any(|x| is_green(*atlas.get_pixel(x, y))))
}

#[test]
fn a_structure_bake_keeps_the_edges_a_centre_crop_loses() {
    let slug = structure_slug();
    let root = tempfile::tempdir().unwrap();
    let videos = root.path().join("videos");
    std::fs::create_dir_all(&videos).unwrap();
    let clip = edge_column_clip(&videos, &format!("{slug}_idle.mp4"), 192, 108);
    let atlas = bake_idle(&slug, &clip, &videos, &root.path().join("textures"));
    let frames = atlas.height() / SIZE;
    assert!(frames > 0);
    for index in 0..frames {
        assert!(
            green_near_edge(&atlas, index, 0..6),
            "frame {index} lost the left edge column"
        );
        assert!(
            green_near_edge(&atlas, index, SIZE - 6..SIZE),
            "frame {index} lost the right edge column"
        );
    }
}

// --- Helpers for the tests below --------------------------------------------------------------

/// The first catalog identity with a `UnitSphere` shape and no framing override in the shipped
/// `media_style.ron`, so that it takes the unit treatment (the centre crop). Identities with an
/// override (a wide flying unit, a worker holding a tool out to one side) are skipped.
fn unit_slug() -> String {
    let catalog = shipped_catalog();
    let style = MediaStyle::load_for_catalog(&shipped_assets(), &catalog).expect("style loads");
    let slug = catalog
        .archetypes()
        .filter(|archetype| archetype.shape == ShapeKind::UnitSphere)
        .find(|archetype| !style.framing.overrides.contains_key(&archetype.slug))
        .map(|archetype| archetype.slug.clone())
        .expect("the shipped catalog has a unit without a framing override");
    slug
}

/// Writes a `width`×`height`, 1 s, 8 fps `yuv420p` clip of the plain backdrop with a 16 px
/// green box in the middle, which touches no edge.
fn centred_box_clip(dir: &Path, name: &str, width: u32, height: u32) -> PathBuf {
    let output = dir.join(name);
    let [r, g, b] = BACKDROP;
    let source = format!("color=c=0x{r:02X}{g:02X}{b:02X}:s={width}x{height}:r=8:d=1");
    let (left, top) = (width / 2 - 8, height / 2 - 8);
    let filter = format!("drawbox=x={left}:y={top}:w=16:h=16:color=0x00FF00:t=fill,format=yuv420p");
    let status = std::process::Command::new("/usr/bin/ffmpeg")
        .args([
            "-v", "error", "-y", "-f", "lavfi", "-i", &source, "-vf", &filter,
        ])
        .args(["-c:v", "libx264", "-pix_fmt", "yuv420p"])
        .arg(&output)
        .status()
        .expect("ffmpeg runs");
    assert!(status.success(), "ffmpeg could not write {name}");
    output
}

/// The provenance record that `bake-unit-videos` wrote for `slug` into `textures`.
fn record(textures: &Path, slug: &str) -> MediaProvenance {
    MediaProvenance::load(&provenance_path(textures, slug).unwrap()).expect("record loads")
}

/// A throw-away bundle: the shipped catalogs and media data, with `media_style.ron` edited.
fn bundle_with_style(edit: impl Fn(String) -> String) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    for sub in ["catalog", "media"] {
        std::fs::create_dir_all(dir.path().join(sub)).unwrap();
        for entry in std::fs::read_dir(shipped_assets().join(sub)).unwrap() {
            let entry = entry.unwrap();
            std::fs::copy(entry.path(), dir.path().join(sub).join(entry.file_name())).unwrap();
        }
    }
    let style = dir.path().join(MEDIA_STYLE_FILE);
    std::fs::write(&style, edit(std::fs::read_to_string(&style).unwrap())).unwrap();
    dir
}

/// The shipped style with `overrides: {}` replaced by `overrides`.
fn with_overrides(overrides: String) -> impl Fn(String) -> String {
    move |style: String| {
        // The actions and loops sections have `overrides` of their own: edit the framing one.
        with_section_overrides(&style, "    framing: (", &overrides)
    }
}

/// Bakes `clip` as the Idle clip of `slug` through the library with `framing`, at [`SIZE`].
fn library_bake(slug: &str, clip: &Path, out: &Path, framing: BakeFraming) -> FramedBake {
    let spec = FrameSpec {
        size: SIZE,
        fps: 8,
        framing,
        budget: asset_baker::frame_budget::AtlasFrameBudget::LAYER_LIMIT_ONLY,
    };
    bake_framed_action_videos(slug, &[(AnimState::Idle, clip)], out, spec).expect("bake")
}

/// The shipped structure framing, written out so a change to the data cannot hide here.
const LETTERBOX_30: BakeFraming = BakeFraming::Letterbox {
    feather_permille: 30,
};

// --- Bars, the measured colour, and the shapes of clips ---------------------------------------

#[test]
fn the_bars_are_the_recorded_colour_and_that_colour_is_the_backdrop() {
    let slug = structure_slug();
    let root = tempfile::tempdir().unwrap();
    let videos = root.path().join("videos");
    std::fs::create_dir_all(&videos).unwrap();
    let clip = edge_column_clip(&videos, &format!("{slug}_idle.mp4"), 192, 108);
    let textures = root.path().join("textures");
    let atlas = bake_idle(&slug, &clip, &videos, &textures);

    let record = record(&textures, &slug);
    assert!(matches!(record.bake.framing, BakeFraming::Letterbox { .. }));
    let bar = record.states[&AnimState::Idle]
        .bar_rgb
        .expect("a letterbox records its bar colour");
    for (channel, (measured, wanted)) in bar.iter().zip(BACKDROP).enumerate() {
        assert!(
            measured.abs_diff(wanted) <= 4,
            "channel {channel}: {measured} is not within 4 of {wanted}"
        );
    }
    // 192×108 at 64 px is 64×36 content, centred: 14 bar rows above and below.
    let content_rows = 36;
    let bar_rows = (SIZE - content_rows) / 2;
    for index in 0..atlas.height() / SIZE {
        let top = index * SIZE;
        let bar_ys = (top..top + bar_rows).chain(top + bar_rows + content_rows..top + SIZE);
        for y in bar_ys {
            for x in 0..SIZE {
                let pixel = atlas.get_pixel(x, y);
                assert_eq!(pixel.0, [bar[0], bar[1], bar[2], 255], "({x}, {y})");
            }
        }
    }
}

#[test]
fn a_square_clip_bakes_byte_identically_under_both_framings() {
    let slug = structure_slug();
    let root = tempfile::tempdir().unwrap();
    let clip = centred_box_clip(root.path(), "square.mp4", 128, 128);
    let crop_dir = root.path().join("crop");
    let letterbox_dir = root.path().join("letterbox");
    let crop = library_bake(&slug, &clip, &crop_dir, BakeFraming::CenterCrop);
    let letterbox = library_bake(&slug, &clip, &letterbox_dir, LETTERBOX_30);
    assert_eq!(crop.bar_rgb[&AnimState::Idle], None);
    assert_eq!(letterbox.bar_rgb[&AnimState::Idle], None);
    let png = |dir: &Path| std::fs::read(dir.join(format!("{slug}.png"))).unwrap();
    assert_eq!(png(&crop_dir), png(&letterbox_dir));
}

#[test]
fn a_tall_clip_is_pillarboxed_with_bars_left_and_right() {
    let slug = structure_slug();
    let root = tempfile::tempdir().unwrap();
    let clip = centred_box_clip(root.path(), "tall.mp4", 108, 192);
    let out = root.path().join("tall");
    let baked = library_bake(&slug, &clip, &out, LETTERBOX_30);
    let bar = baked.bar_rgb[&AnimState::Idle].expect("a tall clip gets bars");
    let atlas = image::open(out.join(format!("{slug}.png")))
        .unwrap()
        .to_rgba8();
    // 108×192 at 64 px is 36×64 content, centred: 14 bar columns left and right.
    let (content, side) = (36, (SIZE - 36) / 2);
    for y in 0..atlas.height() {
        for x in (0..side).chain(side + content..SIZE) {
            let pixel = atlas.get_pixel(x, y);
            assert_eq!([pixel[0], pixel[1], pixel[2]], bar, "({x}, {y})");
        }
    }
    let middle = atlas.get_pixel(SIZE / 2, SIZE / 2);
    assert!(is_green(*middle), "the content stays centred: {middle:?}");
}

/// A 512×288 content frame: colour `edge` in its outermost 4 rows (the measured band at 512),
/// colour `inner` everywhere else.
fn banded_frame(edge: [u8; 3], inner: [u8; 3]) -> RgbaImage {
    RgbaImage::from_fn(512, 288, |_, y| {
        let [r, g, b] = if (4..284).contains(&y) { inner } else { edge };
        image::Rgba([r, g, b, 255])
    })
}

#[test]
fn the_feather_blends_only_its_rows_monotonically_toward_the_bar_colour() {
    let (edge, inner) = ([40, 44, 70], [200, 120, 20]);
    let framed = frame_to_square(vec![banded_frame(edge, inner)], 512, LETTERBOX_30).unwrap();
    assert_eq!(framed.bar_rgb, Some(edge));
    let square = &framed.frames[0];
    let top = (512 - 288) / 2;
    let feather = LETTERBOX_30.feather_pixels(512);
    assert_eq!(feather, 15);
    let distance = |pixel: &image::Rgba<u8>| -> u32 {
        (0..3).map(|c| u32::from(pixel[c].abs_diff(edge[c]))).sum()
    };
    let mut previous = 0;
    for d in 0..144 {
        let pixel = square.get_pixel(256, top + d);
        let mirrored = square.get_pixel(256, top + 287 - d);
        assert_eq!(pixel, mirrored, "the feather is symmetric at row {d}");
        if d >= feather {
            assert_eq!(
                [pixel[0], pixel[1], pixel[2]],
                inner,
                "row {d} is untouched"
            );
        } else if d >= 4 {
            assert_ne!(
                [pixel[0], pixel[1], pixel[2]],
                inner,
                "row {d} is feathered"
            );
        }
        assert!(
            distance(pixel) >= previous,
            "row {d} moves away from the bar"
        );
        previous = distance(pixel);
    }

    let hard = BakeFraming::Letterbox {
        feather_permille: 0,
    };
    let framed = frame_to_square(vec![banded_frame(edge, inner)], 512, hard).unwrap();
    for d in 4..144 {
        let pixel = framed.frames[0].get_pixel(256, top + d);
        assert_eq!(
            [pixel[0], pixel[1], pixel[2]],
            inner,
            "row {d}: a hard edge"
        );
    }
}

// --- The policy is data ------------------------------------------------------------------------

#[test]
fn a_unit_keeps_the_centre_crop_and_records_it() {
    let slug = unit_slug();
    let root = tempfile::tempdir().unwrap();
    let videos = root.path().join("videos");
    std::fs::create_dir_all(&videos).unwrap();
    let clip = edge_column_clip(&videos, &format!("{slug}_idle.mp4"), 192, 108);
    let textures = root.path().join("textures");
    let atlas = bake_idle(&slug, &clip, &videos, &textures);
    let record = record(&textures, &slug);
    assert_eq!(record.bake.framing, BakeFraming::CenterCrop);
    assert_eq!(record.states[&AnimState::Idle].bar_rgb, None);
    assert!(
        !green_near_edge(&atlas, 0, 0..6),
        "the crop cuts the edge column"
    );
}

#[test]
fn an_override_in_data_letterboxes_one_unit() {
    let slug = unit_slug();
    let letterbox = with_overrides(format!("{{\"{slug}\": Letterbox(feather_permille: 0)}}"));
    let bundle = bundle_with_style(|style| with_opaque_clips(&letterbox(style), &[&slug]));
    let root = tempfile::tempdir().unwrap();
    let videos = root.path().join("videos");
    std::fs::create_dir_all(&videos).unwrap();
    let clip = edge_column_clip(&videos, &format!("{slug}_idle.mp4"), 192, 108);
    let textures = root.path().join("textures");
    let output = baker_with_assets(bundle.path())
        .args(["bake-unit-videos", "--unit", &slug, "--idle"])
        .arg(&clip)
        .arg("--videos-dir")
        .arg(&videos)
        .arg("--output-dir")
        .arg(&textures)
        .arg("--legacy-veo")
        .arg(format!("idle={LEGACY_COMMIT}"))
        .args(["--size", &SIZE.to_string(), "--fps", "8"])
        .output()
        .expect("run baker");
    assert!(output.status.success(), "{}", text(&output));
    assert_eq!(
        record(&textures, &slug).bake.framing,
        BakeFraming::Letterbox {
            feather_permille: 0
        }
    );
}

#[test]
fn an_override_naming_no_catalog_identity_is_a_typed_load_error() {
    let unknown = format!("{}_not_in_the_catalog", unit_slug());
    let bundle = bundle_with_style(with_overrides(format!("{{\"{unknown}\": CenterCrop}}")));
    let error = MediaStyle::load_for_catalog(bundle.path(), &shipped_catalog())
        .expect_err("an unknown override is refused");
    assert!(
        matches!(&error, BakerError::UnknownFramingOverride { slug, .. } if *slug == unknown),
        "{error}"
    );
    let output = baker_with_assets(bundle.path())
        .args([
            "bake-unit-videos",
            "--unit",
            &unit_slug(),
            "--idle",
            "none.mp4",
        ])
        .output()
        .expect("run baker");
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr).contains(&unknown),
        "{}",
        text(&output)
    );
}

#[test]
fn the_shipped_policy_letterboxes_structures_and_crops_units() {
    let catalog = shipped_catalog();
    let style = MediaStyle::load_for_catalog(&shipped_assets(), &catalog).expect("style loads");
    assert_eq!(style.framing.unit_sphere, BakeFraming::CenterCrop);
    // Overrides are per identity (a wide flying unit may be letterboxed); every unit without
    // one is cropped.
    for unit in catalog
        .archetypes()
        .filter(|archetype| archetype.shape == ShapeKind::UnitSphere)
        .filter(|archetype| !style.framing.overrides.contains_key(&archetype.slug))
    {
        assert_eq!(
            style.framing.framing_for(&unit.slug, &unit.shape),
            BakeFraming::CenterCrop,
            "{}",
            unit.slug
        );
    }
    assert!(matches!(
        style.framing.building_dome,
        BakeFraming::Letterbox { .. }
    ));
    let structure = catalog.get_by_slug(&structure_slug()).unwrap();
    assert_eq!(
        style.framing.framing_for(&structure.slug, &structure.shape),
        style.framing.building_dome
    );
}

// --- The review shows the shipped square -------------------------------------------------------

#[test]
fn review_writes_a_framed_sheet_of_letterboxed_squares_for_a_structure() {
    let slug = structure_slug();
    let root = tempfile::tempdir().unwrap();
    let videos = root.path().join("videos");
    std::fs::create_dir_all(&videos).unwrap();
    edge_column_clip(&videos, &format!("{slug}_idle.mp4"), 192, 108);
    let ledger = root.path().join("ledger.jsonl");
    std::fs::write(&ledger, "").unwrap();
    let (sheets, evidence) = (root.path().join("sheets"), root.path().join("evidence"));
    let output = baker()
        .args(["review", "--unit", &slug, "--videos-dir"])
        .arg(&videos)
        .arg("--ledger")
        .arg(&ledger)
        .arg("--sheets-dir")
        .arg(&sheets)
        .arg("--evidence-dir")
        .arg(&evidence)
        .output()
        .expect("run baker");
    assert!(output.status.success(), "{}", text(&output));
    let name = format!("{slug}_idle_framed.png");
    let sheet = image::open(sheets.join(&name)).unwrap().to_rgba8();
    let size = asset_baker::framing::DEFAULT_UNIT_FRAME_SIZE;
    assert_eq!(sheet.dimensions(), (8 * size, size));
    let bar = *sheet.get_pixel(size / 2, 0);
    for tile in 0..8 {
        let x0 = tile * size;
        let column = x0 + size / 2;
        assert_eq!(*sheet.get_pixel(column, 0), bar, "tile {tile}: top bar");
        assert_eq!(
            *sheet.get_pixel(column, size - 1),
            bar,
            "tile {tile}: bottom bar"
        );
        assert!(
            (x0..x0 + 8).any(|x| is_green(*sheet.get_pixel(x, size / 2))),
            "tile {tile} keeps the left edge column"
        );
    }
    let copy = image::open(evidence.join(&name)).unwrap();
    assert!(copy.width() <= 1024);
    assert!(
        sheets.join(format!("{slug}_idle.png")).is_file(),
        "the 16:9 sheet stays"
    );
}

// --- Reframed mode clips (independent review of WP13, item 1) ---------------------------------

/// Encodes `picture` as a 1 s, 8 fps `yuv420p` clip named `<name>.mp4` in `dir`.
fn still_clip(dir: &Path, name: &str, picture: &RgbaImage) -> PathBuf {
    let png = dir.join(format!("{name}.png"));
    image::DynamicImage::ImageRgba8(picture.clone())
        .to_rgb8()
        .save(&png)
        .unwrap();
    let output = dir.join(format!("{name}.mp4"));
    let status = std::process::Command::new("/usr/bin/ffmpeg")
        .args(["-v", "error", "-y", "-loop", "1", "-i"])
        .arg(&png)
        .args([
            "-t", "1", "-r", "8", "-c:v", "libx264", "-pix_fmt", "yuv420p",
        ])
        .arg(&output)
        .status()
        .expect("ffmpeg runs");
    assert!(status.success(), "ffmpeg could not write {name}");
    output
}

/// The bounding box `[left, top, right, bottom]` of the pixels of frame 0 of `atlas` that
/// `matches` accepts.
fn bounds(atlas: &RgbaImage, matches: impl Fn(image::Rgba<u8>) -> bool) -> Option<[u32; 4]> {
    let mut found: Option<[u32; 4]> = None;
    for y in 0..SIZE {
        for x in 0..SIZE {
            if matches(*atlas.get_pixel(x, y)) {
                let b = found.get_or_insert([x, y, x, y]);
                *b = [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)];
            }
        }
    }
    found
}

#[test]
fn a_reframed_clip_bakes_back_to_the_default_framing_and_keeps_the_room_above() {
    let slug = structure_slug();
    let root = tempfile::tempdir().unwrap();
    let [r, g, b] = BACKDROP;
    // The default picture: a red subject in the middle of a 16:9 frame.
    let mut picture = RgbaImage::from_pixel(320, 180, image::Rgba([r, g, b, 255]));
    for y in 60..120 {
        for x in 100..220 {
            picture.put_pixel(x, y, image::Rgba([220, 30, 30, 255]));
        }
    }
    // The mode's picture: the same subject reframed, with a green part above the default frame
    // (the default frame's content starts at row 27 of the reframed canvas).
    let mut mode = asset_baker::framing::reframe_picture(&picture, 700, 60)
        .unwrap()
        .image;
    for y in 8..24 {
        for x in 150..170 {
            mode.put_pixel(x, y, image::Rgba([0, 255, 0, 255]));
        }
    }
    let default_clip = still_clip(root.path(), "default", &picture);
    let mode_clip = still_clip(root.path(), "mode", &mode);
    let reframed = BakeFraming::ReframedLetterbox {
        feather_permille: 30,
        scale_permille: 700,
    };
    let (default_dir, mode_dir) = (root.path().join("default"), root.path().join("mode"));
    library_bake(&slug, &default_clip, &default_dir, LETTERBOX_30);
    let bake = library_bake(&slug, &mode_clip, &mode_dir, reframed);
    let atlas = |dir: &Path| {
        image::open(dir.join(format!("{slug}.png")))
            .unwrap()
            .to_rgba8()
    };
    let (default_atlas, mode_atlas) = (atlas(&default_dir), atlas(&mode_dir));

    let red = |p: image::Rgba<u8>| p[0] > 150 && p[1] < 100 && p[2] < 100;
    let at_default = bounds(&default_atlas, red).expect("the default frame shows the subject");
    let at_mode = bounds(&mode_atlas, red).expect("the reframed frame shows the subject");
    for (side, (own, want)) in at_mode.iter().zip(at_default).enumerate() {
        assert!(
            own.abs_diff(want) <= 1,
            "side {side}: {at_mode:?} is not the default {at_default:?}"
        );
    }
    // The part above the default frame is kept where the default bake draws its top bar.
    let default_top_bar = (SIZE - 36) / 2;
    let green = bounds(&mode_atlas, is_green).expect("the raised part is kept");
    assert!(green[3] < default_top_bar, "{green:?}");
    assert!(bounds(&default_atlas, is_green).is_none());
    let bar = bake.bar_rgb[&AnimState::Idle].expect("a reframed letterbox has bars");
    for (measured, wanted) in bar.iter().zip(BACKDROP) {
        assert!(measured.abs_diff(wanted) <= 4, "{bar:?}");
    }
}

// --- T-MH8: the transparent reframe of a g3 keyframe (plan `2026-12-17-mode-handin-v2.md`, D-7)

/// A 320×180 RGBA picture: a red 120×60 subject in the middle (with a half-transparent
/// one-pixel rim, as a matted keyframe's edge) on a border of `border_alpha`; the backdrop's
/// colour is kept in transparent pixels, as a g3 keyframe's often is.
fn keyframe(border_alpha: u8) -> RgbaImage {
    let [r, g, b] = BACKDROP;
    RgbaImage::from_fn(320, 180, |x, y| {
        let core = (100..220).contains(&x) && (60..120).contains(&y);
        let rim = (99..221).contains(&x) && (59..121).contains(&y);
        if core {
            image::Rgba([220, 30, 30, 255])
        } else if rim {
            image::Rgba([220, 30, 30, 128])
        } else {
            image::Rgba([r, g, b, border_alpha])
        }
    })
}

/// The bounding box `(left, top, right, bottom)`, inclusive, of the pixels with α ≥ 128.
fn opaque_box(image: &RgbaImage) -> (u32, u32, u32, u32) {
    let mut found = (u32::MAX, u32::MAX, 0, 0);
    for (x, y, pixel) in image.enumerate_pixels() {
        if pixel[3] >= 128 {
            found = (
                found.0.min(x),
                found.1.min(y),
                found.2.max(x),
                found.3.max(y),
            );
        }
    }
    found
}

#[test]
fn t_mh8_a_transparent_keyframe_is_reframed_onto_a_transparent_margin() {
    use asset_baker::framing::{reframe_border, reframe_picture, reframed_side, ReframeBorder};
    let source = keyframe(0);
    assert_eq!(reframe_border(&source).unwrap(), ReframeBorder::Transparent);
    let reframed = reframe_picture(&source, 700, 60).unwrap();
    assert_eq!(
        reframed.margin_rgb, None,
        "a transparent margin has no colour"
    );
    assert_eq!(reframed.image.dimensions(), (320, 180));
    // The margin, everything outside the shrunk picture, is fully transparent.
    let inner = (reframed_side(320, 700), reframed_side(180, 700));
    let (left, top) = ((320 - inner.0) / 2, (180 - inner.1) / 2);
    for (x, y, pixel) in reframed.image.enumerate_pixels() {
        let inside = (left..left + inner.0).contains(&x) && (top..top + inner.1).contains(&y);
        if !inside {
            assert_eq!(pixel.0, [0, 0, 0, 0], "margin pixel ({x}, {y})");
        }
    }
    // The subject is scaled by 700 per mille about the centre: 120×60 at (100, 60) becomes
    // 84×42 at (left + 70, top + 42), give or take the filter's pixel at each edge.
    let (l, t, r, b) = opaque_box(&reframed.image);
    let expected = (left + 70, top + 42, left + 70 + 83, top + 42 + 41);
    for (got, want) in [
        (l, expected.0),
        (t, expected.1),
        (r, expected.2),
        (b, expected.3),
    ] {
        assert!(
            got.abs_diff(want) <= 1,
            "box {:?}, expected {expected:?}",
            (l, t, r, b)
        );
    }
    // The subject keeps its colour: no backdrop colour of a transparent pixel bleeds in.
    let centre = reframed.image.get_pixel(160, 90).0;
    assert_eq!(centre, [220, 30, 30, 255]);
    let edge = reframed.image.get_pixel(l, u32::midpoint(t, b)).0;
    assert!(edge[0] >= 200 && edge[2] <= 60, "edge colour {edge:?}");
    // Deterministic, and the feather has no effect on a transparent source.
    assert_eq!(reframe_picture(&source, 700, 60).unwrap(), reframed);
    assert_eq!(
        reframe_picture(&source, 700, 0).unwrap().image,
        reframed.image
    );
}

#[test]
fn t_mh8_a_partly_transparent_border_is_refused_and_an_opaque_source_keeps_todays_bytes() {
    use asset_baker::framing::{reframe_border, reframe_picture, ReframeBorder};
    // Half-transparent everywhere on the border, and a transparent border with one opaque
    // pixel: both refused.
    for source in [keyframe(128), {
        let mut mixed = keyframe(0);
        mixed.put_pixel(0, 0, image::Rgba([0, 0, 0, 255]));
        mixed
    }] {
        let refused = reframe_picture(&source, 700, 60);
        assert!(
            matches!(&refused, Err(BakerError::ValidationFailed { reason, .. })
                if reason.contains("partly transparent")),
            "{refused:?}"
        );
    }
    // An opaque source takes the backdrop path, whose bytes are pinned (the shipped reframed
    // picture's own test, `every_shipped_reframed_picture_is_what_reframe_mode_picture_writes`,
    // pins them against the shipped picture).
    let opaque = keyframe(255);
    assert_eq!(reframe_border(&opaque).unwrap(), ReframeBorder::Opaque);
    let reframed = reframe_picture(&opaque, 700, 60).unwrap();
    assert_eq!(reframed.margin_rgb, Some(BACKDROP));
    assert!(reframed.image.pixels().all(|pixel| pixel[3] == 255));
    assert_eq!(
        asset_baker::ledger::sha256_hex(reframed.image.as_raw()),
        OPAQUE_REFRAME_SHA256
    );
}

/// SHA-256 of the raw RGBA bytes of the opaque [`keyframe`] reframed at 700 per mille with a
/// 60 per mille feather, as `reframe_picture` wrote them before the transparent path existed.
const OPAQUE_REFRAME_SHA256: &str =
    "9695336e6738cff06e95c719963b3ceb65264c4644da2f435d67f3dc9d9c7aa3";
