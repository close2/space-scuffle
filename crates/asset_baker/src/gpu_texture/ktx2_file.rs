//! The KTX 2.0 container of a flipbook texture array: BC7 sRGB, or uncompressed RGBA8 sRGB for
//! an identity that falls back (plan `docs/plans/2026-12-16-flipbook-media-memory.md`, D-2,
//! §6.1 and Amendment 1 §A1.4).
//!
//! # Responsibility
//! [`write`] lays a [`TextureArray`] out as a KTX 2.0 file (Khronos KTX File Format
//! Specification 2.0): the 80-byte header, the level index, a basic data format descriptor for
//! `VK_FORMAT_BC7_SRGB_BLOCK` or `VK_FORMAT_R8G8B8A8_SRGB`, the key/value data, and the levels
//! from the smallest up, each optionally Zstandard-supercompressed. [`read`] parses such a file back strictly, and
//! [`read_header`] reads only what admission needs (header and key/value data) without
//! decompressing a level.
//!
//! # How it fits
//! `gpu_texture` encodes atlases into [`TextureArray`]s and checks shipped files with [`read`]; the
//! client reads the same files (WP2), with the `ktx2` crate Bevy uses, which the round-trip
//! tests also run.
//!
//! # Invariants
//! - Only the two formats this project writes are accepted ([`TextureFormat`]): 2D, one face,
//!   `typeSize` 1, every level's uncompressed size exactly what [`level_bytes`] gives (BC7:
//!   `blocks × 16 × layers`; RGBA8: `texels × 4 × layers`).
//! - Key/value entries are written sorted by key with a NUL-terminated value, as the
//!   specification requires; reading refuses unsorted, duplicate or malformed entries.

use std::collections::BTreeMap;

/// `VK_FORMAT_BC7_SRGB_BLOCK`, the format of every identity that meets D-7′.
pub const VK_FORMAT_BC7_SRGB_BLOCK: u32 = 146;
/// `VK_FORMAT_R8G8B8A8_SRGB`, the format of an identity that falls back (Amendment 1 §A1.4).
pub const VK_FORMAT_R8G8B8A8_SRGB: u32 = 43;
/// Bytes of one RGBA8 texel.
pub const RGBA8_TEXEL_BYTES: usize = 4;
/// Bytes of one 4×4 BC7 block.
pub const BC7_BLOCK_BYTES: usize = 16;
/// Texels along each side of a BC7 block.
pub const BC7_BLOCK_SIDE: u32 = 4;

/// The KTX 2.0 file identifier, `«KTX 20»\r\n\x1A\n`.
const MAGIC: [u8; 12] = [
    0xAB, 0x4B, 0x54, 0x58, 0x20, 0x32, 0x30, 0xBB, 0x0D, 0x0A, 0x1A, 0x0A,
];
/// Bytes of the identifier and header together.
const HEADER_BYTES: usize = 80;
/// Bytes of one level index entry (offset, length, uncompressed length).
const LEVEL_INDEX_BYTES: usize = 24;
/// Bytes of the BC7 data format descriptor: its total size, a 24-byte basic block, one sample.
const DFD_BYTES_BC7: usize = 44;
/// Bytes of the RGBA8 data format descriptor: its total size, a 24-byte basic block, four
/// 16-byte samples.
const DFD_BYTES_RGBA8: usize = 92;
/// `KHR_DF_MODEL_BC7`.
const DF_MODEL_BC7: u32 = 134;
/// `KHR_DF_MODEL_RGBSDA`.
const DF_MODEL_RGBSDA: u32 = 1;
/// `KHR_DF_CHANNEL_RGBSDA_ALPHA`.
const DF_CHANNEL_ALPHA: u32 = 15;
/// `KHR_DF_SAMPLE_DATATYPE_LINEAR` in the channel byte: alpha is linear in an sRGB format.
const DF_QUALIFIER_LINEAR: u32 = 0x10;
/// `KHR_DF_PRIMARIES_BT709`.
const DF_PRIMARIES_BT709: u32 = 1;
/// `KHR_DF_TRANSFER_SRGB`.
const DF_TRANSFER_SRGB: u32 = 2;
/// `KHR_DF_VERSIONNUMBER_1_3`, the descriptor version KTX 2.0 requires.
const DF_VERSION: u32 = 2;
/// Bytes of the basic descriptor block without samples.
const DF_BLOCK_BASE_BYTES: u32 = 24;
/// Bytes of one sample of a basic descriptor block.
const DF_SAMPLE_BYTES: u32 = 16;
/// Bit length minus one of the single BC7 sample (128 bits).
const DF_SAMPLE_BITS_MINUS_ONE: u32 = 127;

/// The libzstd level of the supercompressed files: the strongest standard level, since a file
/// is encoded once and read at every session start.
const ZSTD_LEVEL: i32 = 19;

/// Errors of writing or reading a KTX 2.0 file.
#[derive(Debug, thiserror::Error)]
pub enum Ktx2Error {
    /// The file is not a KTX 2.0 file of a format this project uses.
    #[error("not a BC7 or RGBA8 sRGB KTX2 texture array: {0}")]
    Format(String),
    /// A level could not be supercompressed or decompressed.
    #[error("Zstandard {action} of level {level} failed: {source}")]
    Zstandard {
        /// "compression" or "decompression".
        action: &'static str,
        /// The mip level.
        level: usize,
        /// The underlying error.
        source: std::io::Error,
    },
}

/// The supercompression of a file's levels (KTX2 `supercompressionScheme`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Supercompression {
    /// Levels stored as raw BC7 blocks (scheme 0).
    None,
    /// Each level compressed as one Zstandard frame (scheme 2).
    Zstandard,
}

impl Supercompression {
    /// The KTX2 scheme number.
    #[must_use]
    pub const fn scheme(self) -> u32 {
        match self {
            Self::None => 0,
            Self::Zstandard => 2,
        }
    }

    /// The supercompression of KTX2 scheme number `scheme`, if this project writes it.
    #[must_use]
    pub const fn from_scheme(scheme: u32) -> Option<Self> {
        match scheme {
            0 => Some(Self::None),
            2 => Some(Self::Zstandard),
            _ => None,
        }
    }
}

/// The texel format of a file: one of the two this project writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum TextureFormat {
    /// `VK_FORMAT_BC7_SRGB_BLOCK`: 4×4 blocks of 16 bytes.
    Bc7Srgb,
    /// `VK_FORMAT_R8G8B8A8_SRGB`: 4 bytes a texel, straight alpha (the fallback, §A1.4).
    Rgba8Srgb,
}

impl TextureFormat {
    /// The `vkFormat` number.
    #[must_use]
    pub const fn vk_format(self) -> u32 {
        match self {
            Self::Bc7Srgb => VK_FORMAT_BC7_SRGB_BLOCK,
            Self::Rgba8Srgb => VK_FORMAT_R8G8B8A8_SRGB,
        }
    }

    /// The format of `vkFormat` number `vk_format`, if this project writes it.
    #[must_use]
    pub const fn from_vk_format(vk_format: u32) -> Option<Self> {
        match vk_format {
            VK_FORMAT_BC7_SRGB_BLOCK => Some(Self::Bc7Srgb),
            VK_FORMAT_R8G8B8A8_SRGB => Some(Self::Rgba8Srgb),
            _ => None,
        }
    }

    /// Level data alignment without supercompression: lcm(texel block bytes, 4) (KTX2 §3.9.7).
    const fn alignment(self) -> usize {
        match self {
            Self::Bc7Srgb => BC7_BLOCK_BYTES,
            Self::Rgba8Srgb => RGBA8_TEXEL_BYTES,
        }
    }

    /// Bytes of the data format descriptor.
    const fn dfd_len(self) -> usize {
        match self {
            Self::Bc7Srgb => DFD_BYTES_BC7,
            Self::Rgba8Srgb => DFD_BYTES_RGBA8,
        }
    }
}

impl std::fmt::Display for TextureFormat {
    /// `BC7_SRGB` or `RGBA8_SRGB`, for reports.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Bc7Srgb => "BC7_SRGB",
            Self::Rgba8Srgb => "RGBA8_SRGB",
        })
    }
}

/// An sRGB texture array: format, texel size of level 0, layer count, every level's data
/// (level 0 first; within a level, layer after layer; BC7 blocks or RGBA8 texels row-major) and
/// the key/value data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextureArray {
    /// The texel format.
    pub format: TextureFormat,
    /// Width of level 0 in texels.
    pub width: u32,
    /// Height of level 0 in texels.
    pub height: u32,
    /// Array layers (frames).
    pub layers: u32,
    /// Uncompressed data of each level, level 0 first.
    pub levels: Vec<Vec<u8>>,
    /// Key/value data (KTX2 `kvData`), written sorted by key.
    pub key_values: BTreeMap<String, String>,
}

/// What [`read_header`] reads: the header fields and key/value data, no level data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ktx2Header {
    /// The texel format.
    pub format: TextureFormat,
    /// Width of level 0 in texels.
    pub width: u32,
    /// Height of level 0 in texels.
    pub height: u32,
    /// Array layers.
    pub layers: u32,
    /// Mip levels.
    pub level_count: u32,
    /// The supercompression of the levels.
    pub supercompression: Supercompression,
    /// The key/value data.
    pub key_values: BTreeMap<String, String>,
}

/// Texel size of `level` for a level-0 size of `width` × `height`: each halves, at least 1.
#[must_use]
pub fn level_size(width: u32, height: u32, level: usize) -> (u32, u32) {
    let shift = u32::try_from(level).unwrap_or(u32::MAX).min(31);
    ((width >> shift).max(1), (height >> shift).max(1))
}

/// Uncompressed bytes of `level` of a `layers`-layer array of `format` and level-0 size
/// `width` × `height`: BC7 in whole 4×4 blocks of 16 bytes, RGBA8 in 4-byte texels, per layer.
#[must_use]
pub fn level_bytes(
    format: TextureFormat,
    width: u32,
    height: u32,
    layers: u32,
    level: usize,
) -> usize {
    let (w, h) = level_size(width, height, level);
    let per_layer = match format {
        TextureFormat::Bc7Srgb => {
            w.div_ceil(BC7_BLOCK_SIDE) as usize
                * h.div_ceil(BC7_BLOCK_SIDE) as usize
                * BC7_BLOCK_BYTES
        }
        TextureFormat::Rgba8Srgb => w as usize * h as usize * RGBA8_TEXEL_BYTES,
    };
    per_layer * layers as usize
}

/// Lays `texture` out as a KTX 2.0 file with `supercompression`.
///
/// # Errors
/// [`Ktx2Error::Format`] when a level's size does not match the texture's geometry;
/// [`Ktx2Error::Zstandard`] when a level cannot be compressed.
pub fn write(
    texture: &TextureArray,
    supercompression: Supercompression,
) -> Result<Vec<u8>, Ktx2Error> {
    check_geometry(
        texture.width,
        texture.height,
        texture.layers,
        texture.levels.len(),
    )?;
    for (level, data) in texture.levels.iter().enumerate() {
        let expected = level_bytes(
            texture.format,
            texture.width,
            texture.height,
            texture.layers,
            level,
        );
        if data.len() != expected {
            return Err(Ktx2Error::Format(format!(
                "level {level} holds {} bytes, expected {expected}",
                data.len()
            )));
        }
    }
    let stored: Vec<Vec<u8>> = match supercompression {
        Supercompression::None => texture.levels.clone(),
        Supercompression::Zstandard => texture
            .levels
            .iter()
            .enumerate()
            .map(|(level, data)| {
                zstd::bulk::compress(data, ZSTD_LEVEL).map_err(|source| Ktx2Error::Zstandard {
                    action: "compression",
                    level,
                    source,
                })
            })
            .collect::<Result<_, _>>()?,
    };
    let key_values = key_value_bytes(&texture.key_values);
    let level_count = texture.levels.len();
    let dfd_offset = HEADER_BYTES + level_count * LEVEL_INDEX_BYTES;
    let dfd = dfd_bytes(texture.format, supercompression);
    let kvd_offset = dfd_offset + dfd.len();
    let mut out = Vec::with_capacity(
        kvd_offset + key_values.len() + stored.iter().map(Vec::len).sum::<usize>(),
    );
    out.extend_from_slice(&MAGIC);
    let header = [
        texture.format.vk_format(),
        1, // typeSize: 1 for a block-compressed format and for 8-bit channels
        texture.width,
        texture.height,
        0, // pixelDepth: 2D
        texture.layers,
        1, // faceCount
        u32_of(level_count),
        supercompression.scheme(),
        u32_of(dfd_offset),
        u32_of(dfd.len()),
        u32_of(kvd_offset),
        u32_of(key_values.len()),
    ];
    for word in header {
        out.extend_from_slice(&word.to_le_bytes());
    }
    out.extend_from_slice(&0_u64.to_le_bytes()); // sgdByteOffset: no global data
    out.extend_from_slice(&0_u64.to_le_bytes()); // sgdByteLength
    let index_at = out.len();
    out.resize(index_at + level_count * LEVEL_INDEX_BYTES, 0);
    out.extend_from_slice(&dfd);
    out.extend_from_slice(&key_values);
    // Levels are stored from the smallest to the largest (KTX2 §3.9).
    for level in (0..level_count).rev() {
        if supercompression == Supercompression::None {
            out.resize(out.len().next_multiple_of(texture.format.alignment()), 0);
        }
        let offset = out.len();
        out.extend_from_slice(&stored[level]);
        let entry = index_at + level * LEVEL_INDEX_BYTES;
        let words = [offset, stored[level].len(), texture.levels[level].len()];
        for (i, word) in words.into_iter().enumerate() {
            let at = entry + i * 8;
            out[at..at + 8].copy_from_slice(&(word as u64).to_le_bytes());
        }
    }
    Ok(out)
}

/// A count or offset as a KTX2 32-bit field (files stay far below 4 GiB).
fn u32_of(value: usize) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

/// The basic data format descriptor of `format` (`bytesPlane0` is 0, "unsized", for a
/// supercompressed file, as KTX2 §3.10.2 requires): BC7 sRGB as one 128-bit sample of 4×4
/// blocks of 16 bytes; RGBA8 sRGB as four 8-bit samples, alpha linear.
fn dfd_bytes(format: TextureFormat, supercompression: Supercompression) -> Vec<u8> {
    let (model, block_side, plane_bytes, samples): (u32, u32, usize, Vec<[u32; 4]>) = match format {
        TextureFormat::Bc7Srgb => (
            DF_MODEL_BC7,
            BC7_BLOCK_SIDE,
            BC7_BLOCK_BYTES,
            // Bit offset 0, 128 bits, channel 0 (BC7 colour); position 0; full range.
            vec![[DF_SAMPLE_BITS_MINUS_ONE << 16, 0, 0, u32::MAX]],
        ),
        TextureFormat::Rgba8Srgb => (
            DF_MODEL_RGBSDA,
            1,
            RGBA8_TEXEL_BYTES,
            [0, 1, 2, DF_CHANNEL_ALPHA | DF_QUALIFIER_LINEAR]
                .into_iter()
                .zip(0_u32..)
                .map(|(channel, i)| [(i * 8) | (7 << 16) | (channel << 24), 0, 0, 255])
                .collect(),
        ),
    };
    let bytes_plane0 = match supercompression {
        Supercompression::None => u32_of(plane_bytes),
        Supercompression::Zstandard => 0,
    };
    let sample_count = u32_of(samples.len());
    let mut words: Vec<u32> = vec![
        u32_of(format.dfd_len()),
        0, // vendorId 0 (Khronos), descriptorType 0 (basic)
        DF_VERSION | ((DF_BLOCK_BASE_BYTES + DF_SAMPLE_BYTES * sample_count) << 16),
        model | (DF_PRIMARIES_BT709 << 8) | (DF_TRANSFER_SRGB << 16), // flags 0: straight alpha
        (block_side - 1) | ((block_side - 1) << 8),
        bytes_plane0,
        0,
    ];
    words.extend(samples.into_iter().flatten());
    words.iter().flat_map(|word| word.to_le_bytes()).collect()
}

/// The key/value data: per entry its length, `key\0value\0`, padded to 4 bytes.
fn key_value_bytes(key_values: &BTreeMap<String, String>) -> Vec<u8> {
    let mut out = Vec::new();
    for (key, value) in key_values {
        let length = key.len() + 1 + value.len() + 1;
        out.extend_from_slice(&u32_of(length).to_le_bytes());
        out.extend_from_slice(key.as_bytes());
        out.push(0);
        out.extend_from_slice(value.as_bytes());
        out.push(0);
        out.resize(out.len().next_multiple_of(4), 0);
    }
    out
}

/// Refuses a geometry this project never writes.
fn check_geometry(width: u32, height: u32, layers: u32, levels: usize) -> Result<(), Ktx2Error> {
    if width == 0 || height == 0 || layers == 0 || levels == 0 {
        return Err(Ktx2Error::Format(format!(
            "empty geometry {width}x{height}, {layers} layers, {levels} levels"
        )));
    }
    if levels > full_chain(width, height) {
        return Err(Ktx2Error::Format(format!(
            "{levels} levels exceed the {} of a {width}x{height} chain",
            full_chain(width, height)
        )));
    }
    Ok(())
}

/// Levels of a full mip chain down to one texel.
fn full_chain(width: u32, height: u32) -> usize {
    width.max(height).max(1).bit_width() as usize
}

/// A little-endian `u32` at `at`.
fn word(bytes: &[u8], at: usize) -> Result<u32, Ktx2Error> {
    bytes
        .get(at..at + 4)
        .and_then(|slice| slice.try_into().ok())
        .map(u32::from_le_bytes)
        .ok_or_else(|| Ktx2Error::Format(format!("file ends before byte {}", at + 4)))
}

/// A little-endian `u64` at `at`, as an offset or length.
fn offset(bytes: &[u8], at: usize) -> Result<usize, Ktx2Error> {
    bytes
        .get(at..at + 8)
        .and_then(|slice| slice.try_into().ok())
        .map(u64::from_le_bytes)
        .and_then(|value| usize::try_from(value).ok())
        .ok_or_else(|| Ktx2Error::Format(format!("file ends before byte {}", at + 8)))
}

/// `bytes[at..at + length]`, or a format error.
fn span(bytes: &[u8], at: usize, length: usize) -> Result<&[u8], Ktx2Error> {
    at.checked_add(length)
        .and_then(|end| bytes.get(at..end))
        .ok_or_else(|| Ktx2Error::Format(format!("span {at}+{length} is outside the file")))
}

/// Reads the header and key/value data of a KTX 2.0 file and checks that it is a BC7 or RGBA8
/// sRGB array this project could have written; no level is read.
///
/// # Errors
/// [`Ktx2Error::Format`] naming the first field that differs.
pub fn read_header(bytes: &[u8]) -> Result<Ktx2Header, Ktx2Error> {
    if bytes.get(..MAGIC.len()) != Some(&MAGIC[..]) {
        return Err(Ktx2Error::Format("no KTX 2.0 identifier".into()));
    }
    let field = |index: usize| word(bytes, MAGIC.len() + index * 4);
    let (format, type_size) = (field(0)?, field(1)?);
    let (width, height, depth) = (field(2)?, field(3)?, field(4)?);
    let (layers, faces, level_count) = (field(5)?, field(6)?, field(7)?);
    let texture_format = TextureFormat::from_vk_format(format)
        .filter(|_| type_size == 1)
        .ok_or_else(|| {
            Ktx2Error::Format(format!(
                "vkFormat {format} (typeSize {type_size}), expected \
                 {VK_FORMAT_BC7_SRGB_BLOCK} or {VK_FORMAT_R8G8B8A8_SRGB}"
            ))
        })?;
    if depth != 0 || faces != 1 {
        return Err(Ktx2Error::Format(format!("depth {depth}, {faces} faces")));
    }
    check_geometry(width, height, layers, level_count as usize)?;
    let scheme = field(8)?;
    let supercompression = Supercompression::from_scheme(scheme)
        .ok_or_else(|| Ktx2Error::Format(format!("supercompression scheme {scheme}")))?;
    let dfd = span(bytes, field(9)? as usize, field(10)? as usize)?;
    if dfd != dfd_bytes(texture_format, supercompression) {
        return Err(Ktx2Error::Format(format!(
            "the data format descriptor is not that of {texture_format}"
        )));
    }
    let kvd = span(bytes, field(11)? as usize, field(12)? as usize)?;
    Ok(Ktx2Header {
        format: texture_format,
        width,
        height,
        layers,
        level_count,
        supercompression,
        key_values: parse_key_values(kvd)?,
    })
}

/// Parses key/value data: sorted, unique, UTF-8 keys and NUL-terminated UTF-8 values.
fn parse_key_values(mut kvd: &[u8]) -> Result<BTreeMap<String, String>, Ktx2Error> {
    let mut out = BTreeMap::new();
    let mut previous: Option<String> = None;
    while !kvd.is_empty() {
        let length = word(kvd, 0)? as usize;
        let entry = span(kvd, 4, length)?;
        let bad = || Ktx2Error::Format("a malformed key/value entry".into());
        let nul = entry.iter().position(|byte| *byte == 0).ok_or_else(bad)?;
        let key = std::str::from_utf8(&entry[..nul]).map_err(|_| bad())?;
        let value = entry[nul + 1..].strip_suffix(&[0]).ok_or_else(bad)?;
        let value = std::str::from_utf8(value).map_err(|_| bad())?;
        if previous.as_deref().is_some_and(|before| before >= key) {
            return Err(Ktx2Error::Format(format!("key '{key}' is out of order")));
        }
        previous = Some(key.to_string());
        out.insert(key.to_string(), value.to_string());
        let consumed = (4 + length).next_multiple_of(4);
        kvd = kvd.get(consumed..).unwrap_or_default();
    }
    Ok(out)
}

/// Reads a whole KTX 2.0 file written by [`write`], decompressing every level.
///
/// # Errors
/// As [`read_header`]; [`Ktx2Error::Format`] for a level outside the file or of the wrong size;
/// [`Ktx2Error::Zstandard`] for a level that does not decompress.
pub fn read(bytes: &[u8]) -> Result<TextureArray, Ktx2Error> {
    let header = read_header(bytes)?;
    let mut levels = Vec::with_capacity(header.level_count as usize);
    for level in 0..header.level_count as usize {
        let entry = HEADER_BYTES + level * LEVEL_INDEX_BYTES;
        let stored = span(bytes, offset(bytes, entry)?, offset(bytes, entry + 8)?)?;
        let uncompressed = offset(bytes, entry + 16)?;
        let expected = level_bytes(
            header.format,
            header.width,
            header.height,
            header.layers,
            level,
        );
        if uncompressed != expected {
            return Err(Ktx2Error::Format(format!(
                "level {level} declares {uncompressed} bytes, expected {expected}"
            )));
        }
        let data = match header.supercompression {
            Supercompression::None => stored.to_vec(),
            Supercompression::Zstandard => {
                zstd::bulk::decompress(stored, expected).map_err(|source| Ktx2Error::Zstandard {
                    action: "decompression",
                    level,
                    source,
                })?
            }
        };
        if data.len() != expected {
            return Err(Ktx2Error::Format(format!(
                "level {level} holds {} bytes, expected {expected}",
                data.len()
            )));
        }
        levels.push(data);
    }
    Ok(TextureArray {
        format: header.format,
        width: header.width,
        height: header.height,
        layers: header.layers,
        levels,
        key_values: header.key_values,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(levels: usize) -> TextureArray {
        sample_of(TextureFormat::Bc7Srgb, levels)
    }

    fn sample_of(format: TextureFormat, levels: usize) -> TextureArray {
        let (width, height, layers) = (16, 8, 3);
        let levels = (0..levels)
            .map(|level| {
                let bytes = level_bytes(format, width, height, layers, level);
                (0..bytes)
                    .map(|i| u8::try_from((i * 7 + level) % 256).unwrap_or(0))
                    .collect()
            })
            .collect();
        let key_values = [("ss.b", "two"), ("KTXwriter", "test"), ("ss.a", "one")]
            .into_iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        TextureArray {
            format,
            width,
            height,
            layers,
            levels,
            key_values,
        }
    }

    #[test]
    fn level_sizes_halve_and_round_up_to_blocks() {
        assert_eq!(level_size(512, 512, 7), (4, 4));
        assert_eq!(level_size(16, 8, 3), (2, 1));
        let bc7 = TextureFormat::Bc7Srgb;
        assert_eq!(level_bytes(bc7, 512, 512, 1, 0), 128 * 128 * 16);
        // A 2x1 level still takes one whole block per layer.
        assert_eq!(level_bytes(bc7, 16, 8, 3, 3), 3 * 16);
        // RGBA8 has no blocks: a 2x1 level is 8 bytes a layer.
        let rgba8 = TextureFormat::Rgba8Srgb;
        assert_eq!(level_bytes(rgba8, 512, 512, 1, 0), 512 * 512 * 4);
        assert_eq!(level_bytes(rgba8, 16, 8, 3, 3), 3 * 8);
        assert_eq!(full_chain(512, 512), 10);
    }

    #[test]
    fn both_schemes_round_trip_with_sorted_key_values() -> Result<(), Ktx2Error> {
        let formats = [TextureFormat::Bc7Srgb, TextureFormat::Rgba8Srgb];
        let schemes = [Supercompression::None, Supercompression::Zstandard];
        for (format, scheme) in formats.into_iter().flat_map(|f| schemes.map(|s| (f, s))) {
            let texture = sample_of(format, 4);
            let bytes = write(&texture, scheme)?;
            assert_eq!(read(&bytes)?, texture);
            let header = read_header(&bytes)?;
            assert_eq!(header.format, format);
            assert_eq!(header.supercompression, scheme);
            assert_eq!(header.level_count, 4);
            let keys: Vec<&String> = header.key_values.keys().collect();
            assert_eq!(keys, ["KTXwriter", "ss.a", "ss.b"]);
        }
        Ok(())
    }

    #[test]
    fn unaligned_levels_are_aligned_without_supercompression() -> Result<(), Ktx2Error> {
        for format in [TextureFormat::Bc7Srgb, TextureFormat::Rgba8Srgb] {
            let bytes = write(&sample_of(format, 4), Supercompression::None)?;
            for level in 0..4 {
                let at = offset(&bytes, HEADER_BYTES + level * LEVEL_INDEX_BYTES)?;
                assert_eq!(at % format.alignment(), 0, "level {level} at {at}");
            }
        }
        Ok(())
    }

    #[test]
    fn wrong_sizes_formats_and_truncations_are_refused() -> Result<(), Ktx2Error> {
        let mut short = sample(2);
        short.levels[1].pop();
        assert!(matches!(
            write(&short, Supercompression::None),
            Err(Ktx2Error::Format(_))
        ));
        let bytes = write(&sample(2), Supercompression::Zstandard)?;
        let mut other_format = bytes.clone();
        other_format[12..16].copy_from_slice(&145_u32.to_le_bytes());
        assert!(read_header(&other_format).is_err());
        // RGBA8 in the header with BC7's descriptor is refused too.
        let mut mixed = bytes.clone();
        mixed[12..16].copy_from_slice(&VK_FORMAT_R8G8B8A8_SRGB.to_le_bytes());
        assert!(read_header(&mixed).is_err());
        assert!(read(&bytes[..bytes.len() - 3]).is_err());
        assert!(read_header(&bytes[..40]).is_err());
        let mut no_magic = bytes;
        no_magic[0] = 0;
        assert!(read_header(&no_magic).is_err());
        Ok(())
    }

    #[test]
    fn malformed_key_values_are_refused() {
        let entry = |key: &str, value: &[u8]| {
            let mut out = Vec::new();
            let length = key.len() + 1 + value.len();
            out.extend_from_slice(&u32_of(length).to_le_bytes());
            out.extend_from_slice(key.as_bytes());
            out.push(0);
            out.extend_from_slice(value);
            out.resize(out.len().next_multiple_of(4), 0);
            out
        };
        assert!(parse_key_values(&entry("a", b"x\0")).is_ok());
        assert!(
            parse_key_values(&entry("a", b"x")).is_err(),
            "value without NUL"
        );
        let unsorted = [entry("b", b"1\0"), entry("a", b"2\0")].concat();
        assert!(parse_key_values(&unsorted).is_err());
        let duplicate = [entry("a", b"1\0"), entry("a", b"2\0")].concat();
        assert!(parse_key_values(&duplicate).is_err());
    }
}
