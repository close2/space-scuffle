//! The flipbook texture budget and the tier a session's working set is uploaded at.
//!
//! Plan `docs/plans/2026-12-16-flipbook-media-memory.md`, D-5 as amended by Amendment 2 §A2.5.
//! `assets/catalog/media_budget.ron` holds a default budget in MiB, budgets by the card's
//! memory, named presets and an ordered ladder of tiers. A tier names the finest mip level a session uploads (`first_mip`) and whether
//! damaged companion atlases are composed in (`damaged`). When a session starts, the client sums
//! the GPU bytes of its working set for each tier from the files' headers ([`AtlasFootprint`]), as
//! this card stores them ([`TextureLayout`]), adds what the game holds beside its atlases
//! (`beside_atlases_mib`) and takes the **first tier whose sum fits** ([`MediaBudget::choose`]).
//! If none fits it takes the last tier and says so in the media summary line: not an error, the
//! driver pages and the game runs slower.
//!
//! Invariants:
//! - The budget is the player's (`--media-budget`, `--media-budget-mib`), else the file's for the
//!   memory of the card in use, else the file's default (Q0241 (c)). The card's memory is read
//!   once, at startup, and only when the player chose no budget ([`MediaBudget::for_session`],
//!   [`card_memory`]); without a figure the default holds and the summary line says why.
//! - Beside the budget the choice of a tier depends only on the files' headers, the card's
//!   [`TextureLayout`] and a tier the player forces.
//! - The loader is strict (the `bubble_optics.ron` pattern): a missing file, a parse error, an
//!   unknown version, an empty ladder, a duplicate name, cards out of order or a zero budget is a typed
//!   [`MediaBudgetError`] that stops presentation; a tier whose `first_mip` lies beyond a GPU
//!   file's mip chain is refused when that file is counted ([`AtlasFootprint::bytes`]).
//! - Byte counts are in bytes (`u64`); MiB and GiB appear only in the data file and the summary
//!   line.

use crate::card_memory::{self, NoFigure};
use crate::media::TextureLayout;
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
    /// A budget (the default, a card's or a preset's) is zero MiB.
    #[error("the media budget {name} is zero MiB")]
    ZeroBudget {
        /// `budget_mib`, `cards` or the preset's name.
        name: String,
    },
    /// The entries of `cards` are not listed from the largest card down.
    #[error("the media budget's cards are not listed largest first at {from_mib} MiB")]
    CardOrder {
        /// The first entry that is not smaller than the one before it.
        from_mib: u32,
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

/// The budget of cards from a size up.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CardBudget {
    /// The smallest memory in MiB of a card it is for.
    pub from_mib: u32,
    /// Its budget in MiB.
    pub budget_mib: u32,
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
    /// The default budget in MiB: the graphics memory the whole game may take.
    pub budget_mib: u32,
    /// What the game takes beside its flipbook atlases, and the system beside the game, in MiB.
    pub beside_atlases_mib: u32,
    /// Budgets by the memory of the card in use, largest card first.
    pub cards: Vec<CardBudget>,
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

    /// Parses and validates a budget document: version 1, non-zero budgets, cards from
    /// the largest down, at least one tier, unique tier and preset names.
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
        let budgets = std::iter::once(("budget_mib", file.budget_mib))
            .chain(file.cards.iter().map(|card| ("cards", card.budget_mib)))
            .chain(
                file.presets
                    .iter()
                    .map(|preset| (preset.name.as_str(), preset.budget_mib)),
            );
        for (name, mib) in budgets {
            if mib == 0 {
                return Err(MediaBudgetError::ZeroBudget { name: name.into() });
            }
        }
        for pair in file.cards.windows(2) {
            if pair[1].from_mib >= pair[0].from_mib {
                return Err(MediaBudgetError::CardOrder {
                    from_mib: pair[1].from_mib,
                });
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
/// `--media-tier <name>`. Every field `None` selects the budget of the card in use, or the file's
/// default, and the automatic step-down.
#[derive(Debug, Clone, Default, PartialEq, Eq, Resource)]
pub struct BudgetSelection {
    /// A preset's name.
    pub preset: Option<String>,
    /// A budget in MiB.
    pub mib: Option<u32>,
    /// A tier forced for every session.
    pub tier: Option<String>,
}

/// Where a budget comes from, for the summary line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BudgetSource {
    /// The player's flag, as given.
    Player(String),
    /// The memory in MiB of the card in use.
    Card(u64),
    /// The file's default, and why the card did not decide.
    Default(String),
}

impl std::fmt::Display for BudgetSource {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Player(flag) => formatter.write_str(flag),
            Self::Card(mib) => write!(formatter, "for a card of {mib} MiB"),
            Self::Default(why) => write!(formatter, "the default: {why}"),
        }
    }
}

/// The budget and ladder a client runs with: the file resolved against the command line and the card.
#[derive(Debug, Clone, PartialEq, Eq, Resource)]
pub struct MediaBudget {
    /// The budget in bytes.
    pub budget_bytes: u64,
    /// The part of the budget that is not for atlases, in bytes.
    pub beside_bytes: u64,
    /// Where the budget comes from.
    pub source: BudgetSource,
    /// The file's budgets by card, largest card first.
    pub cards: Vec<CardBudget>,
    /// The ladder, best first.
    pub tiers: Vec<MediaTier>,
    /// The index of a tier `--media-tier` forces.
    pub forced: Option<usize>,
}

impl MediaBudget {
    /// Resolves `file` against `selection`; the card is not asked yet ([`Self::for_session`]).
    ///
    /// # Errors
    /// [`MediaBudgetError::ConflictingBudget`], [`MediaBudgetError::UnknownPreset`],
    /// [`MediaBudgetError::ZeroBudget`] for `--media-budget-mib 0`, or
    /// [`MediaBudgetError::UnknownTier`].
    pub fn resolve(
        file: &MediaBudgetFile,
        selection: &BudgetSelection,
    ) -> Result<Self, MediaBudgetError> {
        let (mib, source) = match (&selection.preset, selection.mib) {
            (Some(_), Some(_)) => return Err(MediaBudgetError::ConflictingBudget),
            (Some(name), None) => file
                .presets
                .iter()
                .find(|preset| &preset.name == name)
                .map(|preset| {
                    let flag = format!("--media-budget {name}");
                    (preset.budget_mib, BudgetSource::Player(flag))
                })
                .ok_or_else(|| MediaBudgetError::UnknownPreset { name: name.clone() })?,
            (None, Some(0)) => {
                return Err(MediaBudgetError::ZeroBudget {
                    name: "--media-budget-mib".into(),
                })
            }
            (None, Some(mib)) => {
                let flag = format!("--media-budget-mib {mib}");
                (mib, BudgetSource::Player(flag))
            }
            (None, None) => {
                let why = "the card was not asked".into();
                (file.budget_mib, BudgetSource::Default(why))
            }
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
            beside_bytes: u64::from(file.beside_atlases_mib) * MIB,
            source,
            cards: file.cards.clone(),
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

    /// The budget of a session on the card behind `adapter` (`None`: the app does not render):
    /// `chosen`, or without one the file below `assets_root` with nothing selected, fitted to the
    /// card's memory unless the player chose the budget.
    ///
    /// # Errors
    /// Those of [`Self::load`]. Not knowing the card's memory is none.
    pub fn for_session(
        chosen: Option<&Self>,
        assets_root: &Path,
        adapter: Option<&wgpu::AdapterInfo>,
    ) -> Result<Self, MediaBudgetError> {
        let budget = match chosen {
            Some(chosen) => chosen.clone(),
            None => Self::load(assets_root, &BudgetSelection::default())?,
        };
        Ok(match budget.source {
            BudgetSource::Default(_) => budget.fitted_to(card_memory::of_adapter(adapter)),
            BudgetSource::Player(_) | BudgetSource::Card(_) => budget,
        })
    }

    /// This default budget, or the one of the first card entry that `card` (bytes) reaches.
    fn fitted_to(mut self, card: Result<u64, NoFigure>) -> Self {
        let entry = card.map(|bytes| {
            let mib = bytes / MIB;
            let reached = |entry: &&CardBudget| u64::from(entry.from_mib) <= mib;
            (mib, self.cards.iter().find(reached).copied())
        });
        self.source = match entry {
            Ok((mib, Some(entry))) => {
                self.budget_bytes = u64::from(entry.budget_mib) * MIB;
                BudgetSource::Card(mib)
            }
            Ok((mib, None)) => BudgetSource::Default(format!("no entry for a card of {mib} MiB")),
            Err(why) => BudgetSource::Default(why.to_string()),
        };
        self
    }

    /// Chooses the tier of a working set whose distinct uploads are `uploads` on a card that stores
    /// them in `layout`: the forced tier if any, else the first tier that fits the budget with what
    /// the game takes beside its atlases, else the last tier.
    ///
    /// # Errors
    /// [`MediaBudgetError::FirstMipBeyondChain`] when a tier that is counted starts beyond an
    /// upload's chain (every tier is counted, so the error does not depend on the budget).
    pub fn choose(
        &self,
        uploads: &[UploadFootprint],
        layout: TextureLayout,
    ) -> Result<TierChoice, MediaBudgetError> {
        let fits = |bytes: u64| bytes.saturating_add(self.beside_bytes) <= self.budget_bytes;
        let mut per_tier = Vec::with_capacity(self.tiers.len());
        for tier in &self.tiers {
            per_tier.push(working_set_bytes(tier, uploads, layout)?);
        }
        let fitting = per_tier.iter().position(|&bytes| fits(bytes));
        let index = self
            .forced
            .or(fitting)
            .unwrap_or(self.tiers.len().saturating_sub(1));
        Ok(TierChoice {
            index,
            bytes: per_tier.get(index).copied().unwrap_or(0),
            fits: per_tier.get(index).is_some_and(|&bytes| fits(bytes)),
            forced: self.forced.is_some(),
        })
    }

    /// The media summary line of `choice`, e.g. "Media tier full (from mip 0, damaged clips):
    /// 3.24 of 4.00 GiB (for a card of 4096 MiB), 2.26 of them atlases."; a working set that does not fit says so.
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
            "Media tier {} (from mip {}, {clips}): {:.2} of {:.2} GiB ({}), {:.2} of them \
             atlases{how}.",
            tier.name,
            tier.first_mip,
            gib(choice.bytes + self.beside_bytes),
            gib(self.budget_bytes),
            self.source,
            gib(choice.bytes)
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
    /// The working set's GPU bytes at that tier, as the card stores them.
    pub bytes: u64,
    /// Whether they fit the budget with what the game takes beside them.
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
    /// The bytes this atlas takes on a card of `layout`, from the tier's first level down to the last.
    ///
    /// # Errors
    /// [`MediaBudgetError::FirstMipBeyondChain`] when `first_mip` is not a level of the file's
    /// chain.
    pub fn bytes(&self, tier: &MediaTier, layout: TextureLayout) -> Result<u64, MediaBudgetError> {
        let first = if self.has_chain { tier.first_mip } else { 0 };
        if first >= self.levels {
            return Err(MediaBudgetError::FirstMipBeyondChain {
                tier: tier.name.clone(),
                first_mip: tier.first_mip,
                levels: self.levels,
                atlas: self.atlas.clone(),
            });
        }
        let levels = self.levels - first;
        let finest = [
            (self.width >> first).max(1),
            (self.height >> first).max(1),
            self.layers,
        ];
        let [width, height, layers] = layout.stored(finest, levels);
        Ok((0..levels)
            .map(|level| {
                ktx2_file::level_bytes(self.format, width, height, layers, level as usize) as u64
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

/// The GPU bytes of `uploads` at `tier` on a card of `layout`.
fn working_set_bytes(
    tier: &MediaTier,
    uploads: &[UploadFootprint],
    layout: TextureLayout,
) -> Result<u64, MediaBudgetError> {
    let mut total = 0_u64;
    for upload in uploads {
        total += match (&upload.companion, tier.damaged) {
            // One array of both files' frames, which have the same size.
            (Some(companion), true) => AtlasFootprint {
                layers: upload.atlas.layers + companion.layers,
                ..upload.atlas.clone()
            }
            .bytes(tier, layout)?,
            _ => upload.atlas.bytes(tier, layout)?,
        };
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
        let smallest = file.cards.last().ok_or("no cards")?;
        assert_eq!(smallest.from_mib, 0, "every card has an entry");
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
            format!("(format_version: {version}, budget_mib: {mib}, beside_atlases_mib: 0, cards: [], presets: [{presets}], tiers: [{tiers}])")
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
        let with_cards = |cards: &str| {
            let text = doc(1, 1, "", tier).replace("cards: []", &format!("cards: [{cards}]"));
            MediaBudgetFile::parse(&text)
        };
        assert!(matches!(
            with_cards("(from_mib: 1, budget_mib: 1), (from_mib: 1, budget_mib: 2)"),
            Err(MediaBudgetError::CardOrder { from_mib: 1 })
        ));
        assert!(matches!(
            with_cards("(from_mib: 1, budget_mib: 0)"),
            Err(MediaBudgetError::ZeroBudget { name }) if name == "cards"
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
            (default.budget_bytes, default.source.to_string().as_str()),
            (4096 * MIB, "the default: the card was not asked")
        );
        let small = MediaBudget::resolve(&file, &select(Some("2gib"), None, None))?;
        assert_eq!(
            (small.budget_bytes, small.source.to_string().as_str()),
            (2048 * MIB, "--media-budget 2gib")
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
    /// under both presets, on synthetic headers, for atlases alone.
    #[test]
    fn the_largest_match_picks_the_tiers_of_the_amendment_2_table() -> TestResult {
        let file = MediaBudgetFile {
            beside_atlases_mib: 0,
            ..shipped()?
        };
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
            let choice = budget.choose(uploads, TextureLayout::Exact)?;
            assert_eq!(tier_name(budget, &choice), tier, "{}", budget.source);
            assert!(choice.fits);
            assert!(
                (gib(choice.bytes) - table_gib).abs() < 0.02,
                "{} GiB",
                gib(choice.bytes)
            );
        }
        let quarter = large.tiers.len() - 1;
        let bytes = working_set_bytes(&large.tiers[quarter], &untrimmed, TextureLayout::Exact)?;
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
        let full = working_set_bytes(&ladder.tiers[0], &uploads, TextureLayout::Exact)?;
        let mut budget = ladder.clone();
        budget.budget_bytes = full + budget.beside_bytes;
        assert_eq!(
            budget.choose(&uploads, TextureLayout::Exact)?.index,
            0,
            "exactly at the budget fits"
        );
        budget.budget_bytes = full + budget.beside_bytes - 1;
        assert_eq!(
            budget.choose(&uploads, TextureLayout::Exact)?.index,
            1,
            "one byte over steps down"
        );
        budget.budget_bytes = 1;
        let none = budget.choose(&uploads, TextureLayout::Exact)?;
        assert_eq!((none.index, none.fits), (ladder.tiers.len() - 1, false));
        assert!(budget.summary(&none).contains("no tier fits"));
        budget.forced = Some(0);
        let forced = budget.choose(&uploads, TextureLayout::Exact)?;
        assert_eq!((forced.index, forced.fits, forced.forced), (0, false, true));
        assert_eq!(
            budget.choose(&uploads, TextureLayout::Exact)?,
            forced,
            "same inputs, same tier"
        );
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
            budget.choose(&[short], TextureLayout::Exact),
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
        let choice = budget.choose(std::slice::from_ref(&png), TextureLayout::Exact)?;
        assert_eq!(choice.bytes, 4 * 512 * 512 * 4);
        let quarter = &budget.tiers[budget.tiers.len() - 1];
        assert_eq!(
            png.atlas.bytes(quarter, TextureLayout::Exact)?,
            choice.bytes
        );
        Ok(())
    }

    /// A match of two factions as shipped on 2026-12-28, 1.1 GiB of texels.
    fn match_of_two_factions() -> Vec<UploadFootprint> {
        let atlases = |count: usize, width, height, layers| {
            let atlas = AtlasFootprint {
                width,
                height,
                ..bc7(layers, 512)
            };
            std::iter::repeat_n(
                UploadFootprint {
                    atlas,
                    companion: None,
                },
                count,
            )
        };
        atlases(16, 512, 320, 192)
            .chain(atlases(6, 480, 320, 144))
            .chain(atlases(60, 416, 320, 32))
            .collect()
    }

    /// Cards of 1 to 8 GB, some reporting a little less, once storing texels as they are and once
    /// rounding up.
    #[test]
    fn the_cards_memory_decides_the_budget_and_with_it_the_tier() -> TestResult {
        let default = MediaBudget::resolve(&shipped()?, &BudgetSelection::default())?;
        let uploads = match_of_two_factions();
        let quarter = "quarter_without_damaged";
        let expected = [
            (1024, 1024, quarter, quarter),
            (1998, 2048, "half", "half"),
            (2048, 2048, "half", "half"),
            (3019, 3072, "full", "half"),
            (3072, 3072, "full", "half"),
            (4040, 4096, "full", "full"),
            (4096, 4096, "full", "full"),
            (6144, 4096, "full", "full"),
            (8192, 6144, "full", "full"),
            (24564, 6144, "full", "full"),
        ];
        for (mib, budget_mib, exact, rounded) in expected {
            let budget = default.clone().fitted_to(Ok(mib * MIB));
            assert_eq!(budget.budget_bytes, budget_mib * MIB, "{mib} MiB");
            assert_eq!(budget.source, BudgetSource::Card(mib));
            for (layout, tier) in [
                (TextureLayout::Exact, exact),
                (TextureLayout::PowersOfTwo, rounded),
            ] {
                let choice = budget.choose(&uploads, layout)?;
                assert_eq!(tier_name(&budget, &choice), tier, "{mib} MiB, {layout:?}");
                assert_eq!(choice.fits, mib > 1024);
            }
        }
        Ok(())
    }

    #[test]
    fn without_a_figure_the_default_holds_and_the_line_says_why() -> TestResult {
        let default = MediaBudget::resolve(&shipped()?, &BudgetSelection::default())?;
        for why in [
            NoFigure::NotACard(wgpu::DeviceType::IntegratedGpu),
            NoFigure::Unclear { count: 2 },
            NoFigure::NoSource,
        ] {
            let budget = default.clone().fitted_to(Err(why.clone()));
            assert_eq!(budget.budget_bytes, default.budget_bytes);
            let line = budget.summary(&budget.choose(&[], TextureLayout::Exact)?);
            assert!(line.contains(&format!("(the default: {why})")), "{line}");
        }
        let budget = default.fitted_to(Ok(2048 * MIB));
        let line = budget.summary(&budget.choose(&[], TextureLayout::Exact)?);
        assert!(
            line.contains("of 2.00 GiB (for a card of 2048 MiB)"),
            "{line}"
        );
        Ok(())
    }

    #[test]
    fn a_session_keeps_the_players_budget_and_asks_for_the_card_otherwise() -> TestResult {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        for selection in [
            select(Some("2gib"), None, None),
            select(None, Some(512), None),
        ] {
            let chosen = MediaBudget::load(&root, &selection)?;
            assert_eq!(
                MediaBudget::for_session(Some(&chosen), &root, None)?,
                chosen
            );
        }
        let forced_tier = MediaBudget::load(&root, &select(None, None, Some("half")))?;
        for chosen in [None, Some(&forced_tier)] {
            let session = MediaBudget::for_session(chosen, &root, None)?;
            let why = NoFigure::NoAdapter.to_string();
            assert_eq!(session.source, BudgetSource::Default(why));
            assert_eq!(session.forced, chosen.and_then(|budget| budget.forced));
        }
        Ok(())
    }

    /// Cards of 2, 3, 4, 6 and 8 GB, once storing texels as they are and once rounding every array
    /// up to powers of two, as the RX 580 does.
    #[test]
    fn a_match_gets_the_tier_that_fits_the_card_with_the_rest_of_the_game() -> TestResult {
        let file = shipped()?;
        let uploads = match_of_two_factions();
        let expected = [
            (2, "half", "half"),
            (3, "full", "half"),
            (4, "full", "full"),
            (6, "full", "full"),
            (8, "full", "full"),
        ];
        for (card_gib, exact, rounded) in expected {
            let budget = MediaBudget::resolve(&file, &select(None, Some(card_gib * 1024), None))?;
            for (layout, tier) in [
                (TextureLayout::Exact, exact),
                (TextureLayout::PowersOfTwo, rounded),
            ] {
                let choice = budget.choose(&uploads, layout)?;
                assert_eq!(
                    tier_name(&budget, &choice),
                    tier,
                    "{card_gib} GiB, {layout:?}, {:.2} GiB",
                    gib(choice.bytes)
                );
                assert!(choice.fits);
                assert!(choice.bytes + budget.beside_bytes <= budget.budget_bytes);
            }
        }
        Ok(())
    }

    /// A damaged companion is frames of the same array, so both are rounded up together.
    #[test]
    fn a_companion_is_counted_in_the_array_it_is_composed_into() -> TestResult {
        let file = shipped()?;
        let upload = UploadFootprint {
            atlas: bc7(144, 512),
            companion: Some(bc7(48, 512)),
        };
        let together = working_set_bytes(&file.tiers[0], &[upload], TextureLayout::PowersOfTwo)?;
        let of_256 = bc7(256, 512).bytes(&file.tiers[0], TextureLayout::Exact)?;
        assert_eq!(together, of_256);
        Ok(())
    }

    #[test]
    fn the_summary_names_tier_bytes_and_budget() -> TestResult {
        let file = shipped()?;
        let budget = MediaBudget::resolve(&file, &select(Some("4gib"), None, None))?;
        let choice = budget.choose(&largest_match(360), TextureLayout::Exact)?;
        assert_eq!(
            budget.summary(&choice),
            "Media tier full (from mip 0, damaged clips): 3.28 of 4.00 GiB (--media-budget \
             4gib), 2.28 of them atlases."
        );
        Ok(())
    }
}
