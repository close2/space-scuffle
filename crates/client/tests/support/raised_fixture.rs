//! Stages a temporary assets root where an archetype with installed media carries the Thermal
//! Tripod's authored `raised_body` block from the real `assets/catalog/units.ron` (plan
//! `2026-11-28-raised-bubble-mist-pillar` §6).

#![allow(clippy::expect_used, clippy::panic, clippy::struct_field_names)]

use std::path::Path;

use serde::Deserialize;
use sim_core::catalog::RuntimeCatalogs;
use sim_types::UnitTypeId;

/// Test-only fixture slugs loaded from `tests/data/raised_body_fixture.ron`.
#[derive(Debug, Deserialize)]
struct FixtureConfig {
    source_slug: String,
    host_slug: String,
    small_slug: String,
    ground_attacker_slug: String,
}

/// Resolved `UnitTypeId`s in the staged temporary catalog.
#[derive(Debug, Clone, Copy)]
pub struct RaisedFixtureIds {
    /// Raised mobile unit with installed media and the Tripod's `raised_body` block.
    pub host: UnitTypeId,
    /// Small ground unit (`brood_mite`) for walk-under / sort checks.
    pub small: UnitTypeId,
    /// Ground-only attacker for foot-plane strike checks.
    pub ground_attacker: UnitTypeId,
}

/// Extracts the `raised_body: Some((...)),` block (including leading comment/indentation) from
/// `source_slug`'s entry in `units.ron`.
fn extract_raised_body_block(raw: &str, source_slug: &str) -> String {
    let marker = format!("slug: \"{source_slug}\",");
    let start = raw
        .find(&marker)
        .unwrap_or_else(|| panic!("{source_slug} missing from units.ron"));
    let slice = &raw[start..];
    let field = slice
        .find("raised_body:")
        .unwrap_or_else(|| panic!("{source_slug} has no raised_body field in units.ron"));
    let block_start = start + field;
    let rest = &raw[block_start..];
    let mut depth = 0i32;
    let mut seen_paren = false;
    let mut end_rel = None;
    for (idx, ch) in rest.char_indices() {
        match ch {
            '(' => {
                depth += 1;
                seen_paren = true;
            }
            ')' => {
                depth -= 1;
            }
            ',' if seen_paren && depth == 0 => {
                end_rel = Some(idx + 1);
                break;
            }
            _ => {}
        }
    }
    let end = block_start + end_rel.expect("unterminated raised_body block in units.ron");
    raw[block_start..end].to_owned()
}

/// Patches `host_slug` in `units.ron` to be a `CliffWalker` with `collision_radius: 1.0` and
/// the extracted `raised_body` block.
fn patch_units_ron(raw: &str, config: &FixtureConfig) -> String {
    let raised_block = extract_raised_body_block(raw, &config.source_slug);
    let host_marker = format!("slug: \"{}\",", config.host_slug);
    let host_start = raw
        .find(&host_marker)
        .unwrap_or_else(|| panic!("{} missing from units.ron", config.host_slug));
    let after_host = &raw[host_start..];
    let veo_rel = after_host
        .find("veo_prompts:")
        .unwrap_or_else(|| panic!("{} missing veo_prompts in units.ron", config.host_slug));
    let mut host_section = after_host[..veo_rel].to_owned();
    host_section = host_section.replacen("mover_type: Ground,", "mover_type: CliffWalker,", 1);
    assert!(
        host_section.contains("mover_type: CliffWalker,"),
        "expected mover_type: Ground on {}",
        config.host_slug
    );
    // Replace collision_radius so drawn_radius == 1.0 matches the Tripod's top_radius == 1.0.
    let rad_pos = host_section
        .find("collision_radius:")
        .expect("collision_radius on host");
    let rad_end = host_section[rad_pos..]
        .find(',')
        .expect("comma after collision_radius")
        + rad_pos
        + 1;
    host_section.replace_range(rad_pos..rad_end, "collision_radius: 1.0,");

    let mut out = String::with_capacity(raw.len() + raised_block.len() + 32);
    out.push_str(&raw[..host_start]);
    out.push_str(&host_section);
    out.push_str(&raised_block);
    out.push_str("\n            ");
    out.push_str(&after_host[veo_rel..]);
    out
}

/// Creates a temporary assets root backed by symlinks to `assets_dir`, with `units.ron` patched
/// so `host_slug` carries `source_slug`'s `raised_body` block.
pub fn stage_raised_assets_root(
    assets_dir: &Path,
) -> Result<(tempfile::TempDir, RaisedFixtureIds), Box<dyn std::error::Error>> {
    let config: FixtureConfig = ron::from_str(include_str!("../data/raised_body_fixture.ron"))?;
    let temp = tempfile::tempdir()?;
    for entry in std::fs::read_dir(assets_dir)? {
        let entry = entry?;
        if entry.file_name() != "catalog" {
            std::os::unix::fs::symlink(entry.path(), temp.path().join(entry.file_name()))?;
        }
    }
    let temp_catalog = temp.path().join("catalog");
    std::fs::create_dir(&temp_catalog)?;
    let src_catalog = assets_dir.join("catalog");
    for entry in std::fs::read_dir(&src_catalog)? {
        let entry = entry?;
        if entry.file_name() != "units.ron" {
            std::os::unix::fs::symlink(entry.path(), temp_catalog.join(entry.file_name()))?;
        }
    }
    let raw_units = std::fs::read_to_string(src_catalog.join("units.ron"))?;
    let patched_units = patch_units_ron(&raw_units, &config);
    std::fs::write(temp_catalog.join("units.ron"), patched_units)?;

    let catalogs = RuntimeCatalogs::load_from_directory(&temp_catalog)?;
    let host = catalogs
        .units
        .id_by_slug(&config.host_slug)
        .ok_or("host_slug missing from patched catalog")?;
    let small = catalogs
        .units
        .id_by_slug(&config.small_slug)
        .ok_or("small_slug missing from patched catalog")?;
    let ground_attacker = catalogs
        .units
        .id_by_slug(&config.ground_attacker_slug)
        .ok_or("ground_attacker_slug missing from patched catalog")?;
    Ok((
        temp,
        RaisedFixtureIds {
            host,
            small,
            ground_attacker,
        },
    ))
}
