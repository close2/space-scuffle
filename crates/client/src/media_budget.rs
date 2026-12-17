//! The flipbook texture budget and the tier a session's working set is uploaded at.
//!
//! Plan `docs/plans/2026-12-16-flipbook-media-memory.md`, D-5 as amended by Amendment 2 §A2.5.
//! `assets/catalog/media_budget.ron` holds a default budget in MiB, named presets and an ordered
//! ladder of tiers. A tier names the finest mip level a session uploads (`first_mip`) and whether
//! damaged companion atlases are composed in (`damaged`). When a session starts, the client sums
//! the exact GPU bytes of its working set for each tier from the files' headers
//! ([`AtlasFootprint`]) and takes the **first tier whose bytes fit** ([`MediaBudget::choose`]).
//! If none fits it takes the last tier and says so in the media summary line: not an error, the
//! driver pages and the game runs slower.
//!
//! Invariants:
//! - The choice depends only on this file, the command line ([`BudgetSelection`]) and the files'
//!   headers, never on the device: CI, the RX 580 and the owner's machine pick the same tier for
//!   the same match (§A2.5; reading the device's memory is O-5, Q0241 (c)).
//! - The loader is strict (the `bubble_optics.ron` pattern): a missing file, a parse error, an
//!   unknown version, an empty ladder, a duplicate name or a zero budget is a typed
//!   [`MediaBudgetError`] that stops presentation; a tier whose `first_mip` lies beyond a GPU
//!   file's mip chain is refused when that file is counted ([`AtlasFootprint::bytes`]).
//! - Byte counts are in bytes (`u64`); MiB and GiB appear only in the data file and the summary
//!   line.

use asset_baker::gpu_texture::ktx2_file::{self, TextureFormat};
use bevy::prelude::Resource;
use serde::Deserialize;
use std::path::{Path, PathBuf};

/// The data file's path below the assets root.
pub const MEDIA_BUDGET_PATH: &str = "catalog/media_budget.ron";

/// The only `format_version` this loader reads.
const FORMAT_VERSION: u32 = 1;

/// Bytes in one MiB.
const MIB: u64 = 1024 * 1024;

/// A budget file, a command-line selection or a working set that cannot be used.
#[derive(Debug, thiserror::Error)]
pub enum MediaBudgetError {
    /// The file could not be read.
    #[error("cannot read the media budget {path}: {source}")]
    Read {
        /// The exact runtime path.
        path: PathBuf,
        /// The operating system's error.
        source: std::io::Error,
    },
    /// The file is not a budget document.
    #[error("invalid media budget syntax: {0}")]
    Parse(#[from] ron::error::SpannedError),
    /// The file's `format_version` is not one this client reads.
    #[error("media budget format_version {found} is not {FORMAT_VERSION}")]
    Version {
        /// The version found.
        found: u32,
    },
    /// A budget (the default or a preset's) is zero MiB.
    #[error("the media budget {name} is zero MiB")]
    ZeroBudget {
        /// `budget_mib` or the preset's name.
        name: String,
    },
    /// The ladder has no tier.
    #[error("the media budget has no tier")]
    EmptyLadder,
    /// Two tiers or two presets share a name.
    #[error("the media budget names {name} twice")]
    Duplicate {
        /// The repeated name.
        name: String,
    },
    /// `--media-tier` names no tier of the ladder.
    #[error("unknown media tier {name}")]
    UnknownTier {
        /// The name given.
        name: String,
    },
    /// `--media-budget` names no preset.
    #[error("unknown media budget preset {name}")]
    UnknownPreset {
        /// The name given.
        name: String,
    },
    /// Both `--media-budget` and `--media-budget-mib` were given.
    #[error("--media-budget and --media-budget-mib select the same budget; give one")]
    ConflictingBudget,
    /// A tier's `first_mip` lies beyond a GPU file's mip chain.
    #[error("media tier {tier} starts at mip {first_mip}, beyond the {levels} levels of {atlas}")]
    FirstMipBeyondChain {
        /// The tier's name.
        tier: String,
        /// The tier's finest level.
        first_mip: u32,
        /// The file's level count.
        levels: u32,
        /// The atlas whose file is too short.
        atlas: String,
    },
    /// A tier's first level of a block-compressed GPU file is not whole 4×4 blocks, which a
    /// block-compressed texture's first level must be (a trimmed rectangle is aligned for the
    /// levels down to the trim margin's, plan `2026-12-16-flipbook-media-memory.md` WP5).
    #[error(
        "media tier {tier} starts at mip {first_mip}, whose {size:?} texels of {atlas} are not \
         whole 4x4 blocks"
    )]
    PartialBlocks {
        /// The tier's name.
        tier: String,
        /// The tier's finest level.
        first_mip: u32,
        /// That level's size (width, height).
        size: [u32; 2],
        /// The atlas.
        atlas: String,
    },
}

/// One rung of the ladder.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MediaTier {
    /// Name used by `--media-tier` and the summary line.
    pub name: String,
    /// The finest mip level uploaded (0: the file's full size, 1: half, 2: quarter).
    pub first_mip: u32,
    /// Whether damaged companion atlases are composed in.
    pub damaged: bool,
}

/// A named budget selected with `--media-budget <name>`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BudgetPreset {
    /// The preset's name.
    pub name: String,
    /// Its budget in MiB.
    pub budget_mib: u32,
}

/// The validated contents of `media_budget.ron`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MediaBudgetFile {
    /// Must be 1.
    pub format_version: u32,
    /// The default budget in MiB.
    pub budget_mib: u32,
    /// Named budgets.
    pub presets: Vec<BudgetPreset>,
    /// Tiers, best first.
    pub tiers: Vec<MediaTier>,
}

impl MediaBudgetFile {
    /// Reads and validates the file at `path`.
    ///
    /// # Errors
    /// [`MediaBudgetError::Read`], [`MediaBudgetError::Parse`] or the first rule of
    /// [`Self::parse`] the file breaks.
    pub fn load(path: &Path) -> Result<Self, MediaBudgetError> {
        let text = std::fs::read_to_string(path).map_err(|source| MediaBudgetError::Read {
            path: path.to_path_buf(),
            source,
        })?;
        Self::parse(&text)
    }

    /// Parses and validates a budget document: version 1, non-zero budgets, at least one tier,
    /// unique tier and preset names.
    ///
    /// # Errors
    /// The first [`MediaBudgetError`] that applies.
    pub fn parse(text: &str) -> Result<Self, MediaBudgetError> {
        let file: Self = ron::from_str(text)?;
        if file.format_version != FORMAT_VERSION {
            return Err(MediaBudgetError::Version {
                found: file.format_version,
            });
        }
        let budgets = std::iter::once(("budget_mib", file.budget_mib)).chain(
            file.presets
                .iter()
                .map(|preset| (preset.name.as_str(), preset.budget_mib)),
        );
        for (name, mib) in budgets {
            if mib == 0 {
                return Err(MediaBudgetError::ZeroBudget { name: name.into() });
            }
        }
        if file.tiers.is_empty() {
            return Err(MediaBudgetError::EmptyLadder);
        }
        let tier_names = file.tiers.iter().map(|tier| tier.name.as_str());
        let preset_names = file.presets.iter().map(|preset| preset.name.as_str());
        first_duplicate(tier_names)
            .or_else(|| first_duplicate(preset_names))
            .map_or(Ok(file), |name| Err(MediaBudgetError::Duplicate { name }))
    }
}

/// The first name `names` yields twice.
fn first_duplicate<'a>(names: impl Iterator<Item = &'a str>) -> Option<String> {
    let mut seen = std::collections::BTreeSet::new();
    names
        .into_iter()
        .find(|name| !seen.insert(*name))
        .map(str::to_owned)
}

/// What the command line selects: `--media-budget <preset>`, `--media-budget-mib <n>` and
/// `--media-tier <name>`. Every field `None` selects the file's default budget and the automatic
/// step-down.
#[derive(Debug, Clone, Default, PartialEq, Eq, Resource)]
pub struct BudgetSelection {
    /// A preset's name.
    pub preset: Option<String>,
    /// A budget in MiB.
    pub mib: Option<u32>,
    /// A tier forced for every session.
    pub tier: Option<String>,
}

/// The budget and ladder a client runs with: the file resolved against the command line.
#[derive(Debug, Clone, PartialEq, Eq, Resource)]
pub struct MediaBudget {
    /// The budget in bytes.
    pub budget_bytes: u64,
    /// The budget's label in the summary line: the preset's name, `budget_mib` for the file's
    /// default, or `--media-budget-mib` for a number given on the command line.
    pub label: String,
    /// The ladder, best first.
    pub tiers: Vec<MediaTier>,
    /// The index of a tier `--media-tier` forces.
    pub forced: Option<usize>,
}

impl MediaBudget {
    /// Resolves `file` against `selection`.
    ///
    /// # Errors
    /// [`MediaBudgetError::ConflictingBudget`], [`MediaBudgetError::UnknownPreset`],
    /// [`MediaBudgetError::ZeroBudget`] for `--media-budget-mib 0`, or
    /// [`MediaBudgetError::UnknownTier`].
    pub fn resolve(
        file: &MediaBudgetFile,
        selection: &BudgetSelection,
    ) -> Result<Self, MediaBudgetError> {
        let (mib, label) = match (&selection.preset, selection.mib) {
            (Some(_), Some(_)) => return Err(MediaBudgetError::ConflictingBudget),
            (Some(name), None) => file
                .presets
                .iter()
                .find(|preset| &preset.name == name)
                .map(|preset| (preset.budget_mib, preset.name.clone()))
                .ok_or_else(|| MediaBudgetError::UnknownPreset { name: name.clone() })?,
            (None, Some(0)) => {
                return Err(MediaBudgetError::ZeroBudget {
                    name: "--media-budget-mib".into(),
                })
            }
            (None, Some(mib)) => (mib, "--media-budget-mib".into()),
            (None, None) => (file.budget_mib, "budget_mib".into()),
        };
        let forced = selection
            .tier
            .as_ref()
            .map(|name| {
                file.tiers
                    .iter()
                    .position(|tier| &tier.name == name)
                    .ok_or_else(|| MediaBudgetError::UnknownTier { name: name.clone() })
            })
            .transpose()?;
        Ok(Self {
            budget_bytes: u64::from(mib) * MIB,
            label,
            tiers: file.tiers.clone(),
            forced,
        })
    }

    /// Loads `catalog/media_budget.ron` below `assets_root` and resolves it against `selection`.
    ///
    /// # Errors
    /// Those of [`MediaBudgetFile::load`] and [`Self::resolve`].
    pub fn load(assets_root: &Path, selection: &BudgetSelection) -> Result<Self, MediaBudgetError> {
        Self::resolve(
            &MediaBudgetFile::load(&assets_root.join(MEDIA_BUDGET_PATH))?,
            selection,
        )
    }

    /// Chooses the tier of a working set whose distinct uploads are `uploads`: the forced tier
    /// if any, else the first tier whose bytes fit the budget, else the last tier.
    ///
    /// # Errors
    /// [`MediaBudgetError::FirstMipBeyondChain`] when a tier that is counted starts beyond an
    /// upload's chain (every tier is counted, so the error does not depend on the budget).
    pub fn choose(&self, uploads: &[UploadFootprint]) -> Result<TierChoice, MediaBudgetError> {
        let mut per_tier = Vec::with_capacity(self.tiers.len());
        for tier in &self.tiers {
            per_tier.push(working_set_bytes(tier, uploads)?);
        }
        let fitting = per_tier
            .iter()
            .position(|&bytes| bytes <= self.budget_bytes);
        let index = self
            .forced
            .or(fitting)
            .unwrap_or(self.tiers.len().saturating_sub(1));
        Ok(TierChoice {
            index,
            bytes: per_tier.get(index).copied().unwrap_or(0),
            fits: per_tier
                .get(index)
                .is_some_and(|&bytes| bytes <= self.budget_bytes),
            forced: self.forced.is_some(),
        })
    }

    /// The media summary line of `choice`, e.g. "Media tier full (from mip 0, damaged clips):
    /// 2.26 of 4.00 GiB (4gib)."; a working set that does not fit says so.
    #[must_use]
    pub fn summary(&self, choice: &TierChoice) -> String {
        let Some(tier) = self.tiers.get(choice.index) else {
            return String::new();
        };
        let clips = if tier.damaged {
            "damaged clips"
        } else {
            "no damaged clips"
        };
        let how = match (choice.forced, choice.fits) {
            (true, _) => " (forced by --media-tier)",
            (false, true) => "",
            (false, false) => "; no tier fits, the driver pages",
        };
        format!(
            "Media tier {} (from mip {}, {clips}): {:.2} of {:.2} GiB ({}){how}.",
            tier.name,
            tier.first_mip,
            gib(choice.bytes),
            gib(self.budget_bytes),
            self.label
        )
    }
}

/// `bytes` in GiB, for the summary line only.
#[expect(
    clippy::cast_precision_loss,
    reason = "presentation of a byte count to two decimals"
)]
fn gib(bytes: u64) -> f64 {
    bytes as f64 / (1024.0 * 1024.0 * 1024.0)
}

/// The tier [`MediaBudget::choose`] picked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TierChoice {
    /// Its index in the ladder.
    pub index: usize,
    /// The working set's GPU bytes at that tier.
    pub bytes: u64,
    /// Whether those bytes fit the budget.
    pub fits: bool,
    /// Whether `--media-tier` forced it.
    pub forced: bool,
}

/// The GPU shape of one atlas file: what its upload costs at each first mip level.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AtlasFootprint {
    /// The atlas's name, for errors.
    pub atlas: String,
    /// Texel format.
    pub format: TextureFormat,
    /// Level-0 width in texels.
    pub width: u32,
    /// Level-0 height in texels.
    pub height: u32,
    /// Array layers (frames).
    pub layers: u32,
    /// Mip levels the file holds; 1 for an atlas decoded from its PNG master.
    pub levels: u32,
    /// Whether the atlas has a mip chain to step down along. An atlas decoded from its PNG
    /// master (until work package 1b) has none: it costs its one RGBA8 level in every tier.
    pub has_chain: bool,
}

impl AtlasFootprint {
    /// The bytes uploaded for this atlas from level `first_mip` down to the last level.
    ///
    /// # Errors
    /// [`MediaBudgetError::FirstMipBeyondChain`] when `first_mip` is not a level of the file's
    /// chain.
    pub fn bytes(&self, tier: &MediaTier) -> Result<u64, MediaBudgetError> {
        let first = if self.has_chain { tier.first_mip } else { 0 };
        if first >= self.levels {
            return Err(MediaBudgetError::FirstMipBeyondChain {
                tier: tier.name.clone(),
                first_mip: tier.first_mip,
                levels: self.levels,
                atlas: self.atlas.clone(),
            });
        }
        Ok((first..self.levels)
            .map(|level| {
                ktx2_file::level_bytes(
                    self.format,
                    self.width,
                    self.height,
                    self.layers,
                    level as usize,
                ) as u64
            })
            .sum())
    }
}

/// One distinct upload of a working set: an atlas and, for an identity with a damaged clip, its
/// companion (composed in only under a tier with `damaged`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UploadFootprint {
    /// The atlas itself.
    pub atlas: AtlasFootprint,
    /// Its damaged companion, if one ships.
    pub companion: Option<AtlasFootprint>,
}

/// The GPU bytes of `uploads` at `tier`.
fn working_set_bytes(
    tier: &MediaTier,
    uploads: &[UploadFootprint],
) -> Result<u64, MediaBudgetError> {
    let mut total = 0_u64;
    for upload in uploads {
        total += upload.atlas.bytes(tier)?;
        if let (true, Some(companion)) = (tier.damaged, &upload.companion) {
            total += companion.bytes(tier)?;
        }
    }
    Ok(total)
}

#[cfg(test)]
mod tests {
    use super::*;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    fn shipped() -> Result<MediaBudgetFile, MediaBudgetError> {
        MediaBudgetFile::load(
            &Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../assets")
                .join(MEDIA_BUDGET_PATH),
        )
    }

    fn select(preset: Option<&str>, mib: Option<u32>, tier: Option<&str>) -> BudgetSelection {
        BudgetSelection {
            preset: preset.map(str::to_owned),
            mib,
            tier: tier.map(str::to_owned),
        }
    }

    /// A 512 × 512 BC7 file with its full chain (10 levels), `side` × `side` after a trim.
    fn bc7(layers: u32, side: u32) -> AtlasFootprint {
        AtlasFootprint {
            atlas: "fixture".into(),
            format: TextureFormat::Bc7Srgb,
            width: side,
            height: side,
            layers,
            levels: 32 - side.leading_zeros(),
            has_chain: true,
        }
    }

    /// The largest match of §A2.2 at 48 frames: 86 identities, 9,952 default layers and one
    /// 48-frame damaged companion each, every frame `side` × `side`.
    fn largest_match(side: u32) -> Vec<UploadFootprint> {
        (0..86_u32)
            .map(|index| UploadFootprint {
                atlas: bc7(if index < 62 { 116 } else { 115 }, side),
                companion: Some(bc7(48, side)),
            })
            .collect()
    }

    fn tier_name(budget: &MediaBudget, choice: &TierChoice) -> String {
        budget.tiers[choice.index].name.clone()
    }

    #[test]
    fn the_shipped_file_loads_with_the_amendment_2_ladder() -> TestResult {
        let file = shipped()?;
        assert_eq!(file.budget_mib, 4096);
        let presets: Vec<_> = file
            .presets
            .iter()
            .map(|p| (p.name.as_str(), p.budget_mib))
            .collect();
        assert_eq!(presets, [("4gib", 4096), ("2gib", 2048)]);
        let tiers: Vec<_> = file
            .tiers
            .iter()
            .map(|t| (t.name.as_str(), t.first_mip, t.damaged))
            .collect();
        assert_eq!(
            tiers,
            [
                ("full", 0, true),
                ("full_without_damaged", 0, false),
                ("half", 1, true),
                ("half_without_damaged", 1, false),
                ("quarter_without_damaged", 2, false),
            ]
        );
        Ok(())
    }

    #[test]
    fn bad_files_are_typed_errors() {
        let tier = "(name: \"a\", first_mip: 0, damaged: false)";
        let doc = |version: u32, mib: u32, presets: &str, tiers: &str| {
            format!("(format_version: {version}, budget_mib: {mib}, presets: [{presets}], tiers: [{tiers}])")
        };
        assert!(matches!(
            MediaBudgetFile::parse(&doc(2, 1, "", tier)),
            Err(MediaBudgetError::Version { found: 2 })
        ));
        assert!(matches!(
            MediaBudgetFile::parse(&doc(1, 0, "", tier)),
            Err(MediaBudgetError::ZeroBudget { .. })
        ));
        assert!(matches!(
            MediaBudgetFile::parse(&doc(1, 1, "(name: \"p\", budget_mib: 0)", tier)),
            Err(MediaBudgetError::ZeroBudget { name }) if name == "p"
        ));
        assert!(matches!(
            MediaBudgetFile::parse(&doc(1, 1, "", "")),
            Err(MediaBudgetError::EmptyLadder)
        ));
        assert!(matches!(
            MediaBudgetFile::parse(&doc(1, 1, "", &format!("{tier}, {tier}"))),
            Err(MediaBudgetError::Duplicate { name }) if name == "a"
        ));
        assert!(matches!(
            MediaBudgetFile::parse(&doc(
                1,
                1,
                "(name: \"p\", budget_mib: 1), (name: \"p\", budget_mib: 2)",
                tier
            )),
            Err(MediaBudgetError::Duplicate { name }) if name == "p"
        ));
        assert!(matches!(
            MediaBudgetFile::parse("(format_version: 1)"),
            Err(MediaBudgetError::Parse(_))
        ));
        assert!(matches!(
            MediaBudgetFile::parse(
                &doc(1, 1, "", tier).replace("damaged: false", "damaged: false, extra: 1")
            ),
            Err(MediaBudgetError::Parse(_))
        ));
        assert!(matches!(
            MediaBudgetFile::load(Path::new("/nonexistent/media_budget.ron")),
            Err(MediaBudgetError::Read { .. })
        ));
    }

    #[test]
    fn the_command_line_selects_presets_numbers_and_tiers() -> TestResult {
        let file = shipped()?;
        let default = MediaBudget::resolve(&file, &BudgetSelection::default())?;
        assert_eq!(
            (default.budget_bytes, default.label.as_str()),
            (4096 * MIB, "budget_mib")
        );
        let small = MediaBudget::resolve(&file, &select(Some("2gib"), None, None))?;
        assert_eq!(
            (small.budget_bytes, small.label.as_str()),
            (2048 * MIB, "2gib")
        );
        let custom = MediaBudget::resolve(&file, &select(None, Some(512), Some("half")))?;
        assert_eq!((custom.budget_bytes, custom.forced), (512 * MIB, Some(2)));
        assert!(matches!(
            MediaBudget::resolve(&file, &select(Some("8gib"), None, None)),
            Err(MediaBudgetError::UnknownPreset { name }) if name == "8gib"
        ));
        assert!(matches!(
            MediaBudget::resolve(&file, &select(None, None, Some("ultra"))),
            Err(MediaBudgetError::UnknownTier { name }) if name == "ultra"
        ));
        assert!(matches!(
            MediaBudget::resolve(&file, &select(Some("2gib"), Some(1), None)),
            Err(MediaBudgetError::ConflictingBudget)
        ));
        assert!(matches!(
            MediaBudget::resolve(&file, &select(None, Some(0), None)),
            Err(MediaBudgetError::ZeroBudget { .. })
        ));
        Ok(())
    }

    /// §A2.2's table: the largest match at 48 frames, untrimmed (512 px) and trimmed (360 px),
    /// under both presets, on synthetic headers.
    #[test]
    fn the_largest_match_picks_the_tiers_of_the_amendment_2_table() -> TestResult {
        let file = shipped()?;
        let untrimmed = largest_match(512);
        let trimmed = largest_match(360);
        let large = MediaBudget::resolve(&file, &select(Some("4gib"), None, None))?;
        let small = MediaBudget::resolve(&file, &select(Some("2gib"), None, None))?;
        let expected = [
            (&large, &trimmed, "full", 2.26),
            (&large, &untrimmed, "full_without_damaged", 3.24),
            (&small, &trimmed, "full_without_damaged", 1.60),
            (&small, &untrimmed, "half", 1.15),
        ];
        for (budget, uploads, tier, table_gib) in expected {
            let choice = budget.choose(uploads)?;
            assert_eq!(tier_name(budget, &choice), tier, "{}", budget.label);
            assert!(choice.fits);
            assert!(
                (gib(choice.bytes) - table_gib).abs() < 0.02,
                "{} GiB",
                gib(choice.bytes)
            );
        }
        let quarter = large.tiers.len() - 1;
        let bytes = working_set_bytes(&large.tiers[quarter], &untrimmed)?;
        assert!((gib(bytes) - 0.20).abs() < 0.01);
        Ok(())
    }

    #[test]
    fn tier_choice_at_below_and_above_the_budget() -> TestResult {
        let file = shipped()?;
        let uploads = vec![UploadFootprint {
            atlas: bc7(10, 512),
            companion: Some(bc7(5, 512)),
        }];
        let ladder = MediaBudget::resolve(&file, &BudgetSelection::default())?;
        let full = working_set_bytes(&ladder.tiers[0], &uploads)?;
        let mut budget = ladder.clone();
        budget.budget_bytes = full;
        assert_eq!(
            budget.choose(&uploads)?.index,
            0,
            "exactly at the budget fits"
        );
        budget.budget_bytes = full - 1;
        assert_eq!(
            budget.choose(&uploads)?.index,
            1,
            "one byte over steps down"
        );
        budget.budget_bytes = 1;
        let none = budget.choose(&uploads)?;
        assert_eq!((none.index, none.fits), (ladder.tiers.len() - 1, false));
        assert!(budget.summary(&none).contains("no tier fits"));
        budget.forced = Some(0);
        let forced = budget.choose(&uploads)?;
        assert_eq!((forced.index, forced.fits, forced.forced), (0, false, true));
        assert_eq!(budget.choose(&uploads)?, forced, "same inputs, same tier");
        Ok(())
    }

    #[test]
    fn a_tier_beyond_a_chain_is_refused_and_a_png_atlas_costs_its_one_level() -> TestResult {
        let file = shipped()?;
        let budget = MediaBudget::resolve(&file, &BudgetSelection::default())?;
        let short = UploadFootprint {
            atlas: AtlasFootprint {
                levels: 2,
                ..bc7(4, 512)
            },
            companion: None,
        };
        assert!(matches!(
            budget.choose(&[short]),
            Err(MediaBudgetError::FirstMipBeyondChain {
                first_mip: 2,
                levels: 2,
                ..
            })
        ));
        let png = UploadFootprint {
            atlas: AtlasFootprint {
                format: TextureFormat::Rgba8Srgb,
                levels: 1,
                has_chain: false,
                ..bc7(4, 512)
            },
            companion: None,
        };
        let choice = budget.choose(std::slice::from_ref(&png))?;
        assert_eq!(choice.bytes, 4 * 512 * 512 * 4);
        let quarter = &budget.tiers[budget.tiers.len() - 1];
        assert_eq!(png.atlas.bytes(quarter)?, choice.bytes);
        Ok(())
    }

    #[test]
    fn the_summary_names_tier_bytes_and_budget() -> TestResult {
        let file = shipped()?;
        let budget = MediaBudget::resolve(&file, &select(Some("4gib"), None, None))?;
        let choice = budget.choose(&largest_match(512))?;
        assert_eq!(
            budget.summary(&choice),
            "Media tier full_without_damaged (from mip 0, no damaged clips): 3.24 of 4.00 GiB \
             (4gib)."
        );
        Ok(())
    }
}
