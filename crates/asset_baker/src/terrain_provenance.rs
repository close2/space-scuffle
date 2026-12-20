//! The provenance record of a terrain theme's generated sources (plan `2026-12-16-map-look`
//! T-11) and its verification against the ledger.
//!
//! # Responsibility
//! - **Format.** [`TerrainProvenance`] is `<baked_dir>/<theme>.provenance.ron`: one
//!   [`TerrainSourceRecord`] per catalog entry whose source is a generated image (a layer or
//!   variant with an [`SourceOrigin`], the macro map, the detail map): the committed source's
//!   SHA-256, its origin (ledger request, media-repository path and commit) and the SHA-256 of
//!   every file the bake wrote from it.
//! - **Writing.** [`record_for_theme`] builds the record after a bake from the files on disk;
//!   `bake_theme` writes it in the same run, so a baked map-look texture never lacks one.
//! - **Verification.** [`verify_terrain_provenance`] lists every problem that keeps the record
//!   from vouching for the installed files: a catalog source missing from the record, a hash
//!   that no longer matches, or an origin whose ledger line is missing or names other bytes.
//!
//! # How it fits
//! The catalog (`assets/catalog/terrain_themes.ron`) states each generated source's origin; the
//! bake turns it into this record with hashes; `bake_integrity_tests` and
//! `terrain_assets_tests` call the verification against `docs/evidence/veo/ledger.jsonl`.
//!
//! # Invariants
//! - A record names a file by its path relative to `assets/`; it never points outside.
//! - Verification only hashes committed bytes and reads the ledger; it never re-bakes.
//! - The written file ends every line in `\n` on every host and lists records in catalog order.

use crate::ledger::{sha256_hex, LedgerEvent, LedgerRecord};
use crate::terrain_theme::{SourceOrigin, TerrainTheme, TerrainThemeError};
use ron::ser::PrettyConfig;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The `format_version` of a [`TerrainProvenance`] record.
pub const TERRAIN_PROVENANCE_FORMAT_VERSION: u32 = 1;

/// `<baked_dir>/<theme>.provenance.ron`: where a theme's generated sources came from and what
/// the bake made of them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TerrainProvenance {
    /// [`TERRAIN_PROVENANCE_FORMAT_VERSION`].
    pub format_version: u32,
    /// The theme's slug.
    pub theme: String,
    /// One record per generated source, in catalog order.
    pub sources: Vec<TerrainSourceRecord>,
}

/// One generated source of a theme and the files baked from it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TerrainSourceRecord {
    /// The catalog entry: a layer or variant name, `macro_map` or `detail`.
    pub look: String,
    /// The source's path relative to `assets/`.
    pub source: String,
    /// SHA-256 of the committed source, lowercase hex.
    pub source_sha256: String,
    /// Where the source came from.
    pub origin: SourceOrigin,
    /// SHA-256 of each baked file, by path relative to `assets/`.
    pub baked: BTreeMap<String, String>,
}

/// A generated source of a theme as the catalog states it: its look, source path, origin and
/// the baked files (relative to `assets/`) the bake writes from it.
struct CatalogSource<'a> {
    look: String,
    source: &'a str,
    origin: &'a SourceOrigin,
    baked: Vec<PathBuf>,
}

/// Every catalog entry of `theme` that names an origin, in catalog order (layers and their
/// variants, then the macro map, then the detail map).
fn catalog_sources(theme: &TerrainTheme) -> Vec<CatalogSource<'_>> {
    let mut out = Vec::new();
    for layer in theme.ordered_layers() {
        if let Some(origin) = &layer.origin {
            out.push(CatalogSource {
                look: layer.name.clone(),
                source: &layer.source,
                origin,
                baked: layer_files(theme, &layer.name),
            });
        }
        for variant in &layer.variants {
            if let Some(origin) = &variant.origin {
                out.push(CatalogSource {
                    look: variant.name.clone(),
                    source: &variant.source,
                    origin,
                    baked: layer_files(theme, &variant.name),
                });
            }
        }
    }
    if let Some(macro_map) = &theme.macro_map {
        if let Some(origin) = &macro_map.origin {
            out.push(CatalogSource {
                look: "macro_map".to_string(),
                source: &macro_map.source,
                origin,
                baked: vec![theme.baked_macro_path(macro_map)],
            });
        }
    }
    if let Some(detail) = &theme.detail {
        if let Some(origin) = &detail.origin {
            out.push(CatalogSource {
                look: "detail".to_string(),
                source: &detail.source,
                origin,
                baked: vec![theme.baked_detail_path(detail)],
            });
        }
    }
    out
}

/// The baked files of the array layer `name`: albedo, normal, ORM and tiled preview.
fn layer_files(theme: &TerrainTheme, name: &str) -> Vec<PathBuf> {
    let paths = theme.baked_paths_named(name);
    vec![paths.albedo, paths.normal, paths.orm, paths.tiled_preview]
}

/// SHA-256 of the file at `assets_dir/rel`.
fn hash_file(assets_dir: &Path, rel: &Path) -> Result<String, TerrainThemeError> {
    let path = assets_dir.join(rel);
    let bytes = std::fs::read(&path).map_err(|source| TerrainThemeError::Io { path, source })?;
    Ok(sha256_hex(&bytes))
}

/// The path as the record writes it: `/`-separated on every host.
fn record_path(path: &Path) -> String {
    path.components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("/")
}

/// Builds the provenance record of `theme` from the files under `assets_dir`.
///
/// # Errors
/// [`TerrainThemeError::Io`] if a source or baked file cannot be read.
pub fn record_for_theme(
    theme: &TerrainTheme,
    assets_dir: &Path,
) -> Result<TerrainProvenance, TerrainThemeError> {
    let mut sources = Vec::new();
    for entry in catalog_sources(theme) {
        let mut baked = BTreeMap::new();
        for file in &entry.baked {
            baked.insert(record_path(file), hash_file(assets_dir, file)?);
        }
        sources.push(TerrainSourceRecord {
            look: entry.look,
            source: entry.source.to_string(),
            source_sha256: hash_file(assets_dir, Path::new(entry.source))?,
            origin: entry.origin.clone(),
            baked,
        });
    }
    Ok(TerrainProvenance {
        format_version: TERRAIN_PROVENANCE_FORMAT_VERSION,
        theme: theme.slug.clone(),
        sources,
    })
}

/// Writes `record` to `assets_dir/<theme.provenance_path()>`.
///
/// # Errors
/// [`TerrainThemeError::Ron`] if serialisation fails, [`TerrainThemeError::Io`] if the file
/// cannot be written.
pub fn write_record(
    theme: &TerrainTheme,
    assets_dir: &Path,
    record: &TerrainProvenance,
) -> Result<PathBuf, TerrainThemeError> {
    let text = ron::ser::to_string_pretty(record, PrettyConfig::new().new_line("\n".to_string()))
        .map_err(|err| TerrainThemeError::Ron(err.to_string()))?;
    let path = assets_dir.join(theme.provenance_path());
    std::fs::write(&path, format!("{text}\n")).map_err(|source| TerrainThemeError::Io {
        path: path.clone(),
        source,
    })?;
    Ok(path)
}

/// Reads the provenance record of `theme` under `assets_dir`.
///
/// # Errors
/// [`TerrainThemeError::Io`] if it cannot be read, [`TerrainThemeError::Ron`] if it does not
/// parse.
pub fn read_record(
    theme: &TerrainTheme,
    assets_dir: &Path,
) -> Result<TerrainProvenance, TerrainThemeError> {
    let path = assets_dir.join(theme.provenance_path());
    let text = std::fs::read_to_string(&path).map_err(|source| TerrainThemeError::Io {
        path: path.clone(),
        source,
    })?;
    ron::from_str(&text).map_err(|err| TerrainThemeError::Ron(err.to_string()))
}

/// Every problem that keeps `theme`'s provenance record under `assets_dir` from vouching for
/// the installed files, given the ledger's `records`. Empty means verified.
///
/// Checks, for every catalog source with an origin: the record lists it with the same source
/// path and origin; the committed source and every baked file hash as recorded; and the ledger
/// has an `image_downloaded` line for the origin's request whose SHA-256 is the source's.
#[must_use]
pub fn verify_terrain_provenance(
    theme: &TerrainTheme,
    assets_dir: &Path,
    records: &[LedgerRecord],
) -> Vec<String> {
    let record = match read_record(theme, assets_dir) {
        Ok(record) => record,
        Err(err) => return vec![format!("provenance record unreadable: {err}")],
    };
    let mut problems = Vec::new();
    if record.format_version != TERRAIN_PROVENANCE_FORMAT_VERSION || record.theme != theme.slug {
        problems.push(format!(
            "record is format {} of theme '{}', expected format {} of '{}'",
            record.format_version, record.theme, TERRAIN_PROVENANCE_FORMAT_VERSION, theme.slug
        ));
    }
    let catalog = catalog_sources(theme);
    if record.sources.len() != catalog.len() {
        problems.push(format!(
            "record lists {} sources, the catalog {}",
            record.sources.len(),
            catalog.len()
        ));
    }
    for entry in &catalog {
        let Some(found) = record.sources.iter().find(|s| s.look == entry.look) else {
            problems.push(format!("'{}' is not in the record", entry.look));
            continue;
        };
        verify_entry(entry, found, assets_dir, records, &mut problems);
    }
    problems
}

/// Checks one catalog source against its record and the ledger, appending to `problems`.
fn verify_entry(
    entry: &CatalogSource<'_>,
    found: &TerrainSourceRecord,
    assets_dir: &Path,
    records: &[LedgerRecord],
    problems: &mut Vec<String>,
) {
    let look = &entry.look;
    if found.source != entry.source || &found.origin != entry.origin {
        problems.push(format!(
            "'{look}': source or origin differs from the catalog"
        ));
    }
    match hash_file(assets_dir, Path::new(entry.source)) {
        Ok(sha) if sha == found.source_sha256 => {}
        Ok(sha) => problems.push(format!("'{look}': source hashes {sha}, recorded otherwise")),
        Err(err) => problems.push(format!("'{look}': {err}")),
    }
    for file in &entry.baked {
        let key = record_path(file);
        match (found.baked.get(&key), hash_file(assets_dir, file)) {
            (Some(recorded), Ok(sha)) if *recorded == sha => {}
            (None, _) => problems.push(format!("'{look}': baked file {key} is not recorded")),
            (Some(_), Ok(_)) => problems.push(format!("'{look}': {key} differs from its record")),
            (Some(_), Err(err)) => problems.push(format!("'{look}': {err}")),
        }
    }
    let line = records.iter().find_map(|r| match &r.event {
        LedgerEvent::ImageDownloaded {
            request_id, sha256, ..
        } if *request_id == entry.origin.ledger_request => Some(sha256),
        _ => None,
    });
    match line {
        Some(sha) if *sha == found.source_sha256 => {}
        Some(sha) => problems.push(format!(
            "'{look}': ledger request {} downloaded {sha}, not the source",
            entry.origin.ledger_request
        )),
        None => problems.push(format!(
            "'{look}': the ledger has no image_downloaded line for request {}",
            entry.origin.ledger_request
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn record_paths_use_forward_slashes() {
        let path = Path::new("textures").join("terrain").join("x.png");
        assert_eq!(record_path(&path), "textures/terrain/x.png");
    }

    #[test]
    fn origin_form_is_checked() {
        let good = SourceOrigin {
            ledger_request: "r/1".to_string(),
            media_path: "raw/a/1.jpg".to_string(),
            media_commit: "0123456789abcdef0123456789abcdef01234567".to_string(),
        };
        assert!(good.check().is_ok());
        let short = SourceOrigin {
            media_commit: "be75e57e".to_string(),
            ..good.clone()
        };
        assert!(short.check().is_err());
        let escaping = SourceOrigin {
            media_path: "../x.jpg".to_string(),
            ..good.clone()
        };
        assert!(escaping.check().is_err());
        let absolute = SourceOrigin {
            media_path: "/x.jpg".to_string(),
            ..good
        };
        assert!(absolute.check().is_err());
    }
}
