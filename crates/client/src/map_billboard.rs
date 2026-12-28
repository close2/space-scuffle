//! The pictures of the map's own objects: mineral fields, gas geysers and watchtowers.
//!
//! # Responsibility
//! - [`MapVisualEntry`]: one kind of object as `assets/catalog/map_entity_visuals.ron` describes
//!   it, and which of its pictures stands on a cell ([`MapVisualEntry::variant`]).
//! - [`picture_material`]: the alpha-blended, unlit material a picture is drawn with.
//! - [`BillboardStand`]: where a picture stands, and its quad's place for a camera.
//! - [`mip_map_picture`]: gives a loaded picture its smaller levels.
//!
//! # How it fits
//! The battle (`runtime_battle::scene`) and the map editor (`editor::markers`) draw the same
//! objects through this module, so a map looks in the editor as it does in a match.
//!
//! # Invariants
//! - A picture is painted from the battle camera's high three-quarter view, so its quad faces the
//!   camera, as the doodads' quads do. An upright quad would show it at half its height.
//! - The picture's lowest row, the front of the object's base, touches the ground
//!   [`MapVisualEntry::foot_forward`] in front of the object's centre at every zoom.
//! - Every point of the quad has the depth of that front edge, so it is sorted against the
//!   transparent bubbles by where the object stands and not by how tall it is.

use bevy::asset::RenderAssetUsages;
use bevy::image::{ImageFilterMode, ImageSampler, ImageSamplerDescriptor};
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use serde::Deserialize;

/// The empty share of a picture's side below its lowest row: the sprite bake leaves a margin of
/// 20 per mille of the object's longer side on each side of it (`stills.bake` in
/// `media_style.ron`).
const FOOT_MARGIN: f32 = 0.02 / 1.04;

/// One kind of map object in `assets/catalog/map_entity_visuals.ron`.
#[derive(Debug, Clone, Deserialize)]
pub struct MapVisualEntry {
    /// Asset paths of its square pictures, relative to the assets root. Several are variants of
    /// one object, for kinds that stand side by side.
    pub sprites: Vec<String>,
    /// Width and height of the picture in world units.
    pub size: f32,
    /// How far in front of the object's centre the front of its base touches the ground, world
    /// units towards the camera.
    pub foot_forward: f32,
    /// Height above the ground of the point a click on the object is measured from, world units.
    pub pick_height: f32,
}

impl MapVisualEntry {
    /// Index into [`Self::sprites`] of the picture for the object on `cell`, map cells.
    ///
    /// Depends on the cell alone, so an object keeps its picture for the whole match, for every
    /// player and in the editor. The column alone decides: in the arcs of mineral fields of the
    /// offered maps neighbours never share a column, while the sum of column and row is equal
    /// for two fields on a falling diagonal.
    #[must_use]
    pub fn variant(&self, cell: (u32, u32)) -> usize {
        cell.0 as usize % self.sprites.len().max(1)
    }

    /// Why the entry cannot be drawn, if it cannot.
    #[must_use]
    pub fn fault(&self) -> Option<&'static str> {
        if self.sprites.is_empty() {
            return Some("an entry needs at least one sprite");
        }
        if !self.size.is_finite() || self.size <= 0.0 {
            return Some("size must be finite and positive");
        }
        if !self.foot_forward.is_finite() || !self.pick_height.is_finite() {
            return Some("foot_forward and pick_height must be finite");
        }
        None
    }

    /// Where the object with its centre at `ground` (Bevy world space, on the terrain) stands.
    #[must_use]
    pub const fn stand(&self, ground: Vec3) -> BillboardStand {
        BillboardStand {
            ground,
            size: self.size,
            foot_forward: self.foot_forward,
        }
    }
}

/// Where a map object's picture stands.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BillboardStand {
    /// The object's centre on the terrain, Bevy world space.
    ground: Vec3,
    /// Width and height of the picture, world units.
    size: f32,
    /// See [`MapVisualEntry::foot_forward`].
    foot_forward: f32,
}

impl BillboardStand {
    /// The place of the picture's centred square quad for a camera turned by `camera`: parallel
    /// to the screen, its lowest painted row on the ground in front of the object's centre.
    #[must_use]
    pub fn transform(&self, camera: Quat) -> Transform {
        let back = camera * Vec3::Z;
        // A camera looking straight down has no horizontal direction towards it; screen-down is
        // the limit of it.
        let towards = Vec3::new(back.x, 0.0, back.z)
            .try_normalize()
            .unwrap_or(camera * Vec3::NEG_Y);
        let foot = self.ground + towards * self.foot_forward;
        let up = camera * Vec3::Y;
        Transform::from_translation(foot + up * (self.size * (0.5 - FOOT_MARGIN)))
            .with_rotation(camera)
    }
}

/// The material that draws the picture `image` as it was painted, over what is behind it.
#[must_use]
pub fn picture_material(image: Handle<Image>) -> StandardMaterial {
    StandardMaterial {
        base_color_texture: Some(image),
        unlit: true,
        alpha_mode: AlphaMode::Blend,
        cull_mode: None,
        ..default()
    }
}

/// Gives the picture `handle` its smaller levels once it is loaded, and does nothing after that.
///
/// A picture is 512 texels wide and about 100 pixels on the screen; without smaller levels it
/// would glitter while the camera moves.
pub fn mip_map_picture(images: &mut Assets<Image>, handle: &Handle<Image>) {
    let waiting = images.get(handle).is_some_and(|image| {
        let descriptor = &image.texture_descriptor;
        descriptor.mip_level_count == 1
            && descriptor.size.width.max(descriptor.size.height)
                > asset_baker::gpu_texture::mips::MIN_LEVEL_SIDE
            && descriptor.format == TextureFormat::Rgba8UnormSrgb
    });
    if !waiting {
        return;
    }
    let Some(image) = images.get_mut(handle) else {
        return;
    };
    let size = image.texture_descriptor.size;
    let Some(base) =
        image::RgbaImage::from_raw(size.width, size.height, std::mem::take(&mut image.data))
    else {
        return;
    };
    *image = with_mips(&base);
}

/// `base` as a GPU image with all its levels, filtered between them.
fn with_mips(base: &image::RgbaImage) -> Image {
    let chain = asset_baker::gpu_texture::mips::mip_chain(base);
    let mut image = Image::new(
        Extent3d {
            width: base.width(),
            height: base.height(),
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        base.as_raw().clone(),
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::default(),
    );
    image.data = chain
        .iter()
        .flat_map(image::ImageBuffer::as_raw)
        .copied()
        .collect();
    image.texture_descriptor.mip_level_count = u32::try_from(chain.len()).unwrap_or(1);
    image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        mipmap_filter: ImageFilterMode::Linear,
        ..ImageSamplerDescriptor::linear()
    });
    image
}

#[cfg(test)]
#[allow(
    clippy::expect_used,
    reason = "a broken premise must fail the test loudly"
)]
mod tests {
    use super::*;

    fn entry(sprites: usize) -> MapVisualEntry {
        MapVisualEntry {
            sprites: vec![String::from("a.png"); sprites],
            size: 2.0,
            foot_forward: 0.5,
            pick_height: 0.4,
        }
    }

    /// The front of the base is on the ground, at its distance from the centre, whichever way
    /// the camera looks, and the quad is parallel to the screen.
    #[test]
    fn the_lowest_painted_row_touches_the_ground_in_front_of_the_centre() {
        let ground = Vec3::new(10.0, 1.5, 20.0);
        let stand = entry(1).stand(ground);
        for (yaw, pitch) in [
            (0.0, 58.0_f32),
            (0.0, 35.0),
            (90.0_f32, 58.0),
            (200.0, 90.0),
        ] {
            let camera = Quat::from_rotation_y(yaw.to_radians())
                * Quat::from_rotation_x(-pitch.to_radians());
            let placed = stand.transform(camera);
            let foot = placed.transform_point(Vec3::new(0.0, -1.0 + 2.0 * FOOT_MARGIN, 0.0));
            assert!((foot.y - ground.y).abs() < 1e-4, "{yaw} {pitch}: {foot}");
            assert!(
                (foot.distance(ground) - 0.5).abs() < 1e-4,
                "{yaw} {pitch}: {foot}"
            );
            assert!(
                (camera * Vec3::Z).dot(foot - ground) > -1e-4,
                "towards the camera"
            );
            assert!(placed.forward().dot(camera * Vec3::NEG_Z) > 0.999);
        }
    }

    #[test]
    fn an_entry_that_cannot_be_drawn_says_why() {
        assert_eq!(entry(1).fault(), None);
        assert!(entry(0).fault().is_some());
        assert!(MapVisualEntry {
            size: 0.0,
            ..entry(1)
        }
        .fault()
        .is_some());
        let lost = MapVisualEntry {
            foot_forward: f32::NAN,
            ..entry(1)
        };
        assert!(lost.fault().is_some());
    }

    #[test]
    fn a_picture_gets_its_smaller_levels_once() {
        let mut images = Assets::<Image>::default();
        let mut picture = with_mips(&image::RgbaImage::from_pixel(
            64,
            64,
            image::Rgba([10, 20, 200, 255]),
        ));
        picture.data.truncate(64 * 64 * 4);
        picture.texture_descriptor.mip_level_count = 1;
        let handle = images.add(picture);
        mip_map_picture(&mut images, &handle);
        let made = images.get(&handle).expect("the picture").clone();
        assert_eq!(made.texture_descriptor.mip_level_count, 5, "64 down to 4");
        assert_eq!(
            made.data.len(),
            4 * (64 * 64 + 32 * 32 + 16 * 16 + 8 * 8 + 4 * 4)
        );
        mip_map_picture(&mut images, &handle);
        assert_eq!(images.get(&handle).expect("the picture").data, made.data);
    }
}
