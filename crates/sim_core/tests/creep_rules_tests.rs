//! CR-1 of plan `2026-12-02-creep` (WP1): the creep rules of `assets/catalog/creep_rules.ron`
//! load from the runtime catalog directory, their masks are the 5.0.14 footprints row for row
//! (cell counts and row widths as the evidence `docs/evidence/2026-12-02-creep.md` records them),
//! and the archetypes' creep fields are checked against them at load: an unknown source name is
//! a load error naming the file and field at fault, and a renamed source is a data-only change
//! (charter §3.3, C6).
//!
//! WP1 is latent: no shipped archetype names a source, requires a flag, or sets a creep speed or
//! off-creep damage yet, which the census test pins so a later package's data change is visible.

use sim_core::catalog::{CatalogLoadError, CreepMask, RuntimeCatalogs};
use sim_core::SimCoreError;
use sim_types::{PlacementFlags, SimScalar};
use std::error::Error;
use std::path::{Path, PathBuf};

type TestResult = Result<(), Box<dyn Error>>;

/// The catalog files [`RuntimeCatalogs::load_from_directory`] reads.
const FILES: [&str; 9] = [
    "factions.ron",
    "units.ron",
    "structures.ron",
    "upgrades.ron",
    "movement_rules.ron",
    "placement_rules.ron",
    "creep_rules.ron",
    "statuses.ron",
    "ability_effects.ron",
];

fn catalog_directory() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/catalog")
}

fn shipped() -> Result<RuntimeCatalogs, CatalogLoadError> {
    RuntimeCatalogs::load_from_directory(catalog_directory())
}

/// A private copy of the shipped catalog directory, removed by [`Bundle::finish`].
struct Bundle {
    directory: PathBuf,
}

impl Bundle {
    fn new(label: &str) -> Result<Self, std::io::Error> {
        let directory = std::env::temp_dir().join(format!(
            "space-scuffle-creep-rules-{}-{label}",
            std::process::id()
        ));
        if directory.exists() {
            std::fs::remove_dir_all(&directory)?;
        }
        std::fs::create_dir_all(&directory)?;
        for file in FILES {
            std::fs::copy(catalog_directory().join(file), directory.join(file))?;
        }
        Ok(Self { directory })
    }

    /// Rewrites `file` through `edit`.
    fn edit(
        &self,
        file: &str,
        edit: impl FnOnce(&str) -> Result<String, Box<dyn Error>>,
    ) -> TestResult {
        let path = self.directory.join(file);
        let text = std::fs::read_to_string(&path)?;
        std::fs::write(path, edit(&text)?)?;
        Ok(())
    }

    fn load(&self) -> Result<RuntimeCatalogs, CatalogLoadError> {
        RuntimeCatalogs::load_from_directory(&self.directory)
    }

    fn finish(self) -> Result<(), std::io::Error> {
        std::fs::remove_dir_all(self.directory)
    }
}

/// `text` with the first `needle` after the first occurrence of `anchor` replaced by
/// `replacement`.
fn replace_after(
    text: &str,
    anchor: &str,
    needle: &str,
    replacement: &str,
) -> Result<String, Box<dyn Error>> {
    let start = text
        .find(anchor)
        .ok_or_else(|| format!("anchor {anchor}"))?;
    let at = start
        + text[start..]
            .find(needle)
            .ok_or_else(|| format!("{needle} after {anchor}"))?;
    Ok(format!(
        "{}{replacement}{}",
        &text[..at],
        &text[at + needle.len()..]
    ))
}

/// The number of cells in each row of `mask`, from the lowest `dy` up.
fn row_widths(mask: &CreepMask) -> Vec<usize> {
    let mut widths: Vec<(i8, usize)> = Vec::new();
    for &(_, dy) in mask.cells() {
        match widths.last_mut() {
            Some((row, count)) if *row == dy => *count += 1,
            _ => widths.push((dy, 1)),
        }
    }
    widths.into_iter().map(|(_, count)| count).collect()
}

/// The exact ticks of `text` read as authored data.
fn ticks(text: &str) -> Result<SimScalar, ron::error::SpannedError> {
    ron::from_str(text)
}

/// CR-1: every shipped source's masks have the cells of their 5.0.14 footprints, its timing the
/// game's periods and delay, and the decay `CreepDecayTime` with Q0166's default count.
#[test]
fn shipped_masks_and_timing_match_the_game_data() -> TestResult {
    let catalogs = shipped()?;
    let rules = catalogs.units.creep_rules();
    let names: Vec<&str> = rules
        .sources()
        .iter()
        .map(|rule| rule.name.as_str())
        .collect();
    assert_eq!(
        names,
        [
            "make_creep_8x6",
            "make_creep_4x4",
            "make_creep_2x2_overlord"
        ]
    );

    let town_hall = &rules.sources()[0];
    let build = town_hall
        .build
        .as_ref()
        .ok_or("makeCreep8x6 has a Build mask")?;
    assert_eq!(build.len(), 9, "Footprint8x6CreepSourceBuild 3x3");
    assert_eq!(town_hall.birth.len(), 69, "Footprint8x6CreepSourceStart");
    assert_eq!(row_widths(&town_hall.birth), [5, 7, 9, 9, 9, 9, 9, 7, 5]);
    assert_eq!(
        town_hall.grown.len(),
        525,
        "voidmulti Footprint8x6CreepSourceGrown"
    );
    assert_eq!(
        row_widths(&town_hall.grown),
        [
            5, 9, 13, 15, 17, 19, 21, 23, 23, 25, 25, 27, 27, 27, 27, 27, 25, 25, 23, 23, 21, 19,
            17, 15, 13, 9, 5
        ]
    );
    assert_eq!(
        town_hall.start, town_hall.grown,
        "Start is the grown footprint"
    );
    assert_eq!(town_hall.period_ticks, ticks("6.285714")?, "0.352 Normal s");
    assert_eq!(town_hall.delay_ticks, SimScalar::ZERO);

    let tumor = &rules.sources()[1];
    assert!(tumor.build.is_none());
    assert_eq!(tumor.birth.len(), 9, "Footprint4x4CreepSourceStart");
    assert_eq!(tumor.grown.len(), 333, "Footprint4x4CreepSourceGrown");
    assert_eq!(
        row_widths(&tumor.grown),
        [5, 9, 13, 15, 17, 17, 19, 19, 21, 21, 21, 21, 21, 19, 19, 17, 17, 15, 13, 9, 5]
    );
    assert_eq!(tumor.start, tumor.grown);
    assert_eq!(tumor.period_ticks, ticks("11.25")?, "0.63 Normal s");

    let overlord = &rules.sources()[2];
    assert!(overlord.build.is_none());
    assert_eq!(overlord.birth.cells(), [(-1, -1), (0, -1), (-1, 0), (0, 0)]);
    assert_eq!(
        overlord.start, overlord.birth,
        "Start is the 2x2 start footprint"
    );
    assert_eq!(
        overlord.grown.len(),
        69,
        "Footprint2x2OverlordCreepSourceGrown Place"
    );
    assert_eq!(row_widths(&overlord.grown), [5, 7, 9, 9, 9, 9, 9, 7, 5]);
    assert_eq!(overlord.period_ticks, ticks("11.25")?);
    assert_eq!(overlord.delay_ticks, ticks("26.785714")?, "1.5 Normal s");

    for rule in rules.sources() {
        assert_eq!(rule.cells_per_period, 1, "{}: Q0166 default", rule.name);
        assert!(rule.birth.is_within(&rule.grown), "{}", rule.name);
    }
    let decay = rules.decay().ok_or("a loaded file has a decay rule")?;
    assert_eq!(
        decay.step_ticks,
        ticks("18.75")?,
        "CreepDecayTime 1.05 Normal s"
    );
    assert_eq!(decay.cells_per_step, 1, "Q0166 default");
    Ok(())
}

/// Every mask is centred: the 8x6 and 4x4 masks on their anchor cell, the 2x2 masks on the
/// anchor's low corner (their area is `-1..1`), so each is symmetric about its centre.
#[test]
fn shipped_masks_are_point_symmetric_about_their_centre() -> TestResult {
    let catalogs = shipped()?;
    for rule in catalogs.units.creep_rules().sources() {
        let masks = [
            Some(&rule.birth),
            Some(&rule.grown),
            Some(&rule.start),
            rule.build.as_ref(),
        ];
        for mask in masks.into_iter().flatten() {
            let even = mask.cells().iter().any(|&(dx, _)| dx == -1)
                && !mask.cells().iter().any(|&(dx, _)| dx == 1);
            let mirror = |v: i8| {
                if even {
                    -1 - i64::from(v)
                } else {
                    -i64::from(v)
                }
            };
            for &(dx, dy) in mask.cells() {
                assert!(
                    mask.covers(mirror(dx), mirror(dy)),
                    "{}: ({dx}, {dy}) has no mirror",
                    rule.name
                );
            }
        }
    }
    Ok(())
}

/// WP1 is latent (plan §8): no shipped archetype names a creep source or generation switch,
/// requires a placement flag, takes off-creep damage or moves faster on creep.
#[test]
fn no_shipped_archetype_uses_creep_yet() -> TestResult {
    let catalogs = shipped()?;
    for arch in catalogs.units.archetypes() {
        assert_eq!(
            arch.placement_requires,
            PlacementFlags::empty(),
            "{}",
            arch.slug
        );
        assert!(
            !arch.placement_excludes.has(sim_types::PlacementFlag::Creep),
            "{}",
            arch.slug
        );
        assert_eq!(arch.creep_speed_multiplier, SimScalar::ONE, "{}", arch.slug);
        assert!(arch.capabilities.creep_source.is_none(), "{}", arch.slug);
        assert!(
            arch.capabilities.creep_generation.is_none(),
            "{}",
            arch.slug
        );
        assert!(
            arch.capabilities.off_creep_damage.is_none(),
            "{}",
            arch.slug
        );
    }
    Ok(())
}

/// CR-1: a structure naming an unknown source fails to load, naming `structures.ron` and the
/// field; a unit's generation switch naming one fails naming `units.ron`.
#[test]
fn an_unknown_source_is_a_load_error_in_the_naming_file() -> TestResult {
    let bundle = Bundle::new("unknown-structure-source")?;
    bundle.edit("structures.ron", |text| {
        replace_after(
            text,
            "slug: \"ancient_tree_dome\"",
            "placement_requires: [],",
            "placement_requires: [],\n            creep_source: Some(\"no_such_source\"),",
        )
    })?;
    match bundle.load() {
        Err(CatalogLoadError::Invalid {
            path,
            source:
                SimCoreError::CatalogInvalidValue {
                    definition, field, ..
                },
        }) => {
            assert!(path.ends_with("structures.ron"), "{path:?}");
            assert_eq!(definition, "ancient_tree_dome");
            assert_eq!(field, "creep_source");
        }
        other => return Err(format!("expected an unknown-source error, got {other:?}").into()),
    }
    bundle.finish()?;

    let bundle = Bundle::new("unknown-unit-source")?;
    bundle.edit("units.ron", |text| {
        replace_after(
            text,
            "slug: \"amber_pollen_dome\"",
            "capabilities: (",
            "capabilities: (\n                creep_generation: Some((source: \"no_such_source\")),",
        )
    })?;
    match bundle.load() {
        Err(CatalogLoadError::Invalid {
            path,
            source:
                SimCoreError::CatalogInvalidValue {
                    definition, field, ..
                },
        }) => {
            assert!(path.ends_with("units.ron"), "{path:?}");
            assert_eq!(definition, "amber_pollen_dome");
            assert_eq!(field, "capabilities.creep_generation.source");
        }
        other => return Err(format!("expected an unknown-source error, got {other:?}").into()),
    }
    bundle.finish()?;
    Ok(())
}

/// A generation switch may require only structures, each once.
#[test]
fn a_generation_switch_requires_known_structures() -> TestResult {
    for (required, ok) in [
        (r#"["canopy_grove_dome", "primal_world_tree_dome"]"#, true),
        (r#"["no_such_structure"]"#, false),
        (r#"["razor_mantis"]"#, false),
        (r#"["canopy_grove_dome", "canopy_grove_dome"]"#, false),
    ] {
        let bundle = Bundle::new("generation-requirements")?;
        let line = format!(
            "capabilities: (\n                creep_generation: Some((source: \"make_creep_2x2_overlord\", \
             requires_any_structure: {required})),"
        );
        bundle.edit("units.ron", |text| {
            replace_after(
                text,
                "slug: \"amber_pollen_dome\"",
                "capabilities: (",
                &line,
            )
        })?;
        let result = bundle.load();
        if ok {
            let catalogs = result?;
            let generation = catalogs
                .units
                .get_by_slug("amber_pollen_dome")
                .and_then(|arch| arch.capabilities.creep_generation.clone())
                .ok_or("the switch loads")?;
            assert_eq!(
                catalogs.units.creep_rules().source_id(&generation.source),
                Some(sim_types::CreepSourceId(2))
            );
            assert_eq!(generation.requires_any_structure.len(), 2);
        } else {
            assert!(
                matches!(
                    &result,
                    Err(CatalogLoadError::Invalid {
                        source: SimCoreError::CatalogInvalidValue { field, .. },
                        ..
                    }) if field == "capabilities.creep_generation.requires_any_structure"
                ),
                "{required}: {result:?}"
            );
        }
        bundle.finish()?;
    }
    Ok(())
}

/// Charter §3.3 (C6): renaming a source in `creep_rules.ron` and in the row that names it is a
/// data-only change; the archetype resolves to the renamed rule.
#[test]
fn a_renamed_source_is_a_data_change() -> TestResult {
    let bundle = Bundle::new("renamed-source")?;
    bundle.edit("creep_rules.ron", |text| {
        Ok(text.replace("\"make_creep_8x6\"", "\"renamed_town_hall_creep\""))
    })?;
    bundle.edit("structures.ron", |text| {
        replace_after(
            text,
            "slug: \"ancient_tree_dome\"",
            "placement_requires: [],",
            "placement_requires: [],\n            creep_source: Some(\"renamed_town_hall_creep\"),",
        )
    })?;
    let catalogs = bundle.load()?;
    let name = catalogs
        .units
        .get_by_slug("ancient_tree_dome")
        .and_then(|arch| arch.capabilities.creep_source.clone())
        .ok_or("the source loads")?;
    let rules = catalogs.units.creep_rules();
    let id = rules.source_id(&name).ok_or("the renamed rule")?;
    assert_eq!(rules.source(id).map(|rule| rule.grown.len()), Some(525));
    assert_eq!(rules.source_id("make_creep_8x6"), None);
    bundle.finish()?;
    Ok(())
}

/// A malformed `creep_rules.ron` fails naming that file; a speed factor below 1 fails naming
/// `units.ron`.
#[test]
fn bad_creep_data_names_its_file() -> TestResult {
    let bundle = Bundle::new("bad-mask")?;
    bundle.edit("creep_rules.ron", |text| {
        Ok(text.replacen("\"ooo\",", "\"oo\",", 1))
    })?;
    match bundle.load() {
        Err(CatalogLoadError::Invalid { path, source }) => {
            assert!(path.ends_with("creep_rules.ron"), "{path:?}");
            assert!(matches!(
                source,
                SimCoreError::CatalogInvalidValue { ref field, .. } if field == "build_mask"
            ));
        }
        other => return Err(format!("expected a mask error, got {other:?}").into()),
    }
    bundle.finish()?;

    let bundle = Bundle::new("slow-on-creep")?;
    bundle.edit("units.ron", |text| {
        replace_after(
            text,
            "slug: \"razor_mantis\"",
            "max_speed:",
            "creep_speed_multiplier: 0.9,\n            max_speed:",
        )
    })?;
    match bundle.load() {
        Err(CatalogLoadError::Invalid {
            path,
            source:
                SimCoreError::CatalogInvalidValue {
                    definition, field, ..
                },
        }) => {
            assert!(path.ends_with("units.ron"), "{path:?}");
            assert_eq!(definition, "razor_mantis");
            assert_eq!(field, "creep_speed_multiplier");
        }
        other => return Err(format!("expected a speed error, got {other:?}").into()),
    }
    bundle.finish()?;

    let bundle = Bundle::new("fast-on-creep")?;
    bundle.edit("units.ron", |text| {
        replace_after(
            text,
            "slug: \"razor_mantis\"",
            "max_speed:",
            "creep_speed_multiplier: 1.3,\n            max_speed:",
        )
    })?;
    let catalogs = bundle.load()?;
    let factor = catalogs
        .units
        .get_by_slug("razor_mantis")
        .map(|arch| arch.creep_speed_multiplier)
        .ok_or("the unit")?;
    assert_eq!(factor, ticks("1.3")?);
    bundle.finish()?;
    Ok(())
}
