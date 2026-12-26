//! The reduced model file `<unit>.unitmodel`, which `tools/unit_models/reduce.py` writes.
//!
//! One triangle list with its materials written into the vertices, and the joint matrices of every
//! pose of its clips, sampled at a fixed rate. All little-endian: the magic, the five counts of the
//! header, each clip's pose count and length in seconds, then the lanes in the order
//! [`ModelFile::parse`] reads them. The tool's `README.md` describes them.

use bevy::prelude::*;
use bevy::render::mesh::{Indices, MeshVertexAttribute, PrimitiveTopology, VertexAttributeValues};
use bevy::render::primitives::Aabb;
use bevy::render::render_asset::RenderAssetUsages;
use bevy::render::render_resource::VertexFormat;
use bevy::render::storage::ShaderStorageBuffer;

use super::pose::{Clip, ModelClips};

/// First bytes of a model file.
const MAGIC: &[u8; 4] = b"SSUM";
/// The only version this client reads.
const VERSION: u32 = 1;
/// Floats of one joint matrix: three rows of four.
const MATRIX_FLOATS: usize = 12;

/// Vertex paint: a colour as its square roots, and the share of the atlas in its place.
pub const ATTRIBUTE_PAINT: MeshVertexAttribute =
    MeshVertexAttribute::new("Vertex_ModelPaint", 0x5355_4d01, VertexFormat::Unorm8x4);
/// Vertex finish: roughness, and light of its own in eighths of its colour.
pub const ATTRIBUTE_FINISH: MeshVertexAttribute =
    MeshVertexAttribute::new("Vertex_ModelFinish", 0x5355_4d02, VertexFormat::Unorm8x4);
/// The four joints that carry a vertex.
pub const ATTRIBUTE_JOINTS: MeshVertexAttribute =
    MeshVertexAttribute::new("Vertex_ModelJoints", 0x5355_4d03, VertexFormat::Uint8x4);
/// How much each of them does.
pub const ATTRIBUTE_WEIGHTS: MeshVertexAttribute =
    MeshVertexAttribute::new("Vertex_ModelWeights", 0x5355_4d04, VertexFormat::Unorm8x4);

/// What is wrong with a model file.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ModelFileError {
    /// It is no model file, or one of another version.
    #[error("not a unit model of version {VERSION}")]
    Header,
    /// It ends before its counts say, or after.
    #[error("the file's length does not match its header")]
    Length,
    /// It does not hold the two clips, walk and attack, with at least two poses each.
    #[error("the model must hold a walk and an attack clip")]
    Clips,
    /// An index or a joint points outside its list, or a number is not finite.
    #[error("an index, a joint or a number of the model is out of range")]
    Values,
}

/// A parsed model.
#[derive(Debug, Clone)]
pub struct ModelFile {
    /// Vertices in the bind pose, metres.
    positions: Vec<[f32; 3]>,
    normals: Vec<[f32; 3]>,
    uvs: Vec<[f32; 2]>,
    paint: Vec<[u8; 4]>,
    finish: Vec<[u8; 4]>,
    joints: Vec<[u8; 4]>,
    weights: Vec<[u8; 4]>,
    indices: Vec<u16>,
    /// Rows of the joint matrices, pose by pose.
    poses: Vec<f32>,
    /// Joints a pose has.
    joint_count: u32,
    /// Where the clips lie in the poses.
    pub clips: ModelClips,
}

/// Reads lanes off the front of a file.
struct Lanes<'a>(&'a [u8]);

impl Lanes<'_> {
    /// The next `count` groups of `N` four-byte numbers, each made by `number`.
    fn words<T: Copy + Default, const N: usize>(
        &mut self,
        count: usize,
        number: fn([u8; 4]) -> T,
    ) -> Result<Vec<[T; N]>, ModelFileError> {
        let bytes = self.bytes(count.saturating_mul(N).saturating_mul(4))?;
        let mut numbers = bytes.as_chunks().0.iter().map(|word| number(*word));
        Ok((0..count)
            .map(|_| std::array::from_fn(|_| numbers.next().unwrap_or_default()))
            .collect())
    }

    /// The next `count` groups of four bytes.
    fn quads(&mut self, count: usize) -> Result<Vec<[u8; 4]>, ModelFileError> {
        let bytes = self.bytes(count.saturating_mul(4))?;
        Ok(bytes.as_chunks().0.to_vec())
    }

    /// The next `count` bytes.
    fn bytes(&mut self, count: usize) -> Result<&[u8], ModelFileError> {
        let (taken, rest) = self
            .0
            .split_at_checked(count)
            .ok_or(ModelFileError::Length)?;
        self.0 = rest;
        Ok(taken)
    }
}

impl ModelFile {
    /// Parses and checks a file.
    ///
    /// # Errors
    /// The first [`ModelFileError`] that applies.
    pub fn parse(bytes: &[u8]) -> Result<Self, ModelFileError> {
        let mut lanes = Lanes(bytes);
        if lanes.bytes(MAGIC.len()) != Ok(MAGIC.as_slice()) {
            return Err(ModelFileError::Header);
        }
        let header = lanes.words::<u32, 5>(1, u32::from_le_bytes)?;
        let [version, vertices, index_count, joint_count, clip_count] = header[0];
        if version != VERSION {
            return Err(ModelFileError::Header);
        }
        if clip_count != 2 {
            return Err(ModelFileError::Clips);
        }
        let mut first = 0;
        let mut clip = || {
            let poses = lanes.words::<u32, 1>(1, u32::from_le_bytes)?[0][0];
            let seconds = lanes.words::<f32, 1>(1, f32::from_le_bytes)?[0][0];
            if !(2..10_000).contains(&poses) || !(0.05..60.0).contains(&seconds) {
                return Err(ModelFileError::Clips);
            }
            let clip = Clip {
                first,
                poses,
                seconds,
            };
            first += poses;
            Ok(clip)
        };
        let clips = ModelClips {
            walk: clip()?,
            attack: clip()?,
        };
        let matrices = first as usize * joint_count as usize;
        let (count, index_count) = (vertices as usize, index_count as usize);
        let model = Self {
            positions: lanes.words(count, f32::from_le_bytes)?,
            normals: lanes.words(count, f32::from_le_bytes)?,
            uvs: lanes.words(count, f32::from_le_bytes)?,
            paint: lanes.quads(count)?,
            finish: lanes.quads(count)?,
            joints: lanes.quads(count)?,
            weights: lanes.quads(count)?,
            indices: lanes
                .bytes(index_count.saturating_mul(2))?
                .as_chunks()
                .0
                .iter()
                .map(|pair| u16::from_le_bytes(*pair))
                .collect(),
            poses: lanes
                .words::<f32, MATRIX_FLOATS>(matrices, f32::from_le_bytes)?
                .into_flattened(),
            joint_count,
            clips,
        };
        if !lanes.0.is_empty() {
            return Err(ModelFileError::Length);
        }
        model.check()?;
        Ok(model)
    }

    /// Checks that every index, joint and number is usable.
    fn check(&self) -> Result<(), ModelFileError> {
        let indices = self.indices.len().is_multiple_of(3)
            && self
                .indices
                .iter()
                .all(|&index| usize::from(index) < self.positions.len());
        let joints = self
            .joints
            .iter()
            .flatten()
            .all(|&joint| u32::from(joint) < self.joint_count);
        let floats = [&self.positions, &self.normals]
            .into_iter()
            .flatten()
            .flatten();
        let finite = floats
            .chain(self.uvs.iter().flatten())
            .chain(&self.poses)
            .all(|number| number.is_finite());
        if indices && joints && finite && !self.indices.is_empty() {
            Ok(())
        } else {
            Err(ModelFileError::Values)
        }
    }

    /// The mesh in its bind pose.
    #[must_use]
    pub fn mesh(&self) -> Mesh {
        Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::RENDER_WORLD,
        )
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, self.positions.clone())
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, self.normals.clone())
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, self.uvs.clone())
        .with_inserted_attribute(
            ATTRIBUTE_PAINT,
            VertexAttributeValues::Unorm8x4(self.paint.clone()),
        )
        .with_inserted_attribute(
            ATTRIBUTE_FINISH,
            VertexAttributeValues::Unorm8x4(self.finish.clone()),
        )
        .with_inserted_attribute(
            ATTRIBUTE_JOINTS,
            VertexAttributeValues::Uint8x4(self.joints.clone()),
        )
        .with_inserted_attribute(
            ATTRIBUTE_WEIGHTS,
            VertexAttributeValues::Unorm8x4(self.weights.clone()),
        )
        .with_inserted_indices(Indices::U16(self.indices.clone()))
    }

    /// The joint matrices as the shader reads them: three rows a joint, pose by pose.
    #[must_use]
    pub fn pose_buffer(&self) -> ShaderStorageBuffer {
        ShaderStorageBuffer::new(
            bytemuck::cast_slice(&self.poses),
            RenderAssetUsages::RENDER_WORLD,
        )
    }

    /// Joints of a pose, as the shader reads them.
    #[must_use]
    #[expect(
        clippy::cast_precision_loss,
        reason = "a vertex names its joints in a byte"
    )]
    pub fn joints(&self) -> f32 {
        self.joint_count as f32
    }

    /// A box around the bind pose, wide enough for the limbs' reach in every pose.
    #[must_use]
    pub fn bounds(&self) -> Aabb {
        let reach = self
            .positions
            .iter()
            .map(|position| Vec3::from(*position).length())
            .fold(0.0, f32::max)
            * 1.3;
        Aabb::from_min_max(Vec3::new(-reach, 0.0, -reach), Vec3::splat(reach))
    }
}

#[cfg(test)]
#[allow(clippy::expect_used, reason = "a failed test is a panic")]
mod tests {
    use super::*;

    /// A triangle on one joint, with two poses a clip.
    fn file() -> Vec<u8> {
        let mut bytes = MAGIC.to_vec();
        for word in [VERSION, 3, 3, 1, 2] {
            bytes.extend(word.to_le_bytes());
        }
        for seconds in [0.5_f32, 1.0] {
            bytes.extend(2_u32.to_le_bytes());
            bytes.extend(seconds.to_le_bytes());
        }
        bytes.extend(std::iter::repeat_n(0_u8, 3 * (12 + 12 + 8 + 16)));
        for index in [0_u16, 1, 2] {
            bytes.extend(index.to_le_bytes());
        }
        bytes.extend(std::iter::repeat_n(0_u8, 4 * MATRIX_FLOATS * 4));
        bytes
    }

    #[test]
    fn a_whole_file_parses_and_a_damaged_one_says_what_is_wrong() {
        let whole = file();
        let model = ModelFile::parse(&whole).expect("a model");
        assert_eq!(model.clips.attack.first, 2);
        assert_eq!(model.poses.len(), 48);
        let error = |bytes: &[u8]| ModelFile::parse(bytes).err();
        assert_eq!(error(b"PNG"), Some(ModelFileError::Header));
        assert_eq!(error(&whole[..80]), Some(ModelFileError::Length));
        let longer = [whole.as_slice(), &[0]].concat();
        assert_eq!(error(&longer), Some(ModelFileError::Length));
        let mut wild = whole;
        let index = wild.len() - 4 * MATRIX_FLOATS * 4 - 2;
        wild[index] = 9;
        assert_eq!(error(&wild), Some(ModelFileError::Values));
    }
}
