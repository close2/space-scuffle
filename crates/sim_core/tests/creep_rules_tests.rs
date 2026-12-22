//! CR-1 of plan `2026-12-02-creep` (WP1): the creep rules of `assets/catalog/creep_rules.ron`
//! load from the runtime catalog directory, their masks are the 5.0.14 footprints row for row
//! (cell counts and row widths as the evidence `docs/evidence/2026-12-02-creep.md` records them),
//! and the archetypes' creep fields are checked against them at load: an unknown source name is
//! a load error naming the file and field at fault, and a renamed source is a data-only change
//! (charter §3.3, C6).
//!
//! The census test pins the one shipped creep generation switch (WP6) by its data; its
//! behaviour is `creep_generation_tests.rs`'s (CR-7). The town halls' sources and placement
//! flags, the speeds of WP4 and the off-creep damage of WP5 are pinned by
//! `creep_placement_tests.rs`, `creep_speed_tests.rs` and `creep_damage_tests.rs`.

use sim_core::catalog::{CatalogLoadError, CreepMask, RuntimeCatalogs};
use sim_core::SimCoreError;
use sim_types::{PlacementFlags, SimScalar};
use std::error::Error;
use std::path::{Path, PathBuf};

type TestResult = Result<(), Box<dyn Error>>;

/// The catalog files [`RuntimeCatalogs::load_from_directory`] reads.
const FILES: [&str; 11] = [
    "factions.ron",
    "units.ron",
    "structures.ron",
    "upgrades.ron",
    "movement_rules.ron",
    "placement_rules.ron",
    "creep_rules.ron",
    "match_rules.ron",
    "statuses.ron",
    "ability_effects.ron",
    "faction_derivations.ron",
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
            "make_creep_2x2_overlord",
            "nydus_creep_growth"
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

    // Plan `2026-12-09-nydus-network` P-15: `NydusCreepGrowth` (voidmulti BehaviorData:49-55).
    let worm = &rules.sources()[3];
    assert!(worm.build.is_none(), "no Build mask");
    assert_eq!(
        worm.birth.len(),
        22,
        "CreepGrowthMediumNydusCreepSourceStart Place"
    );
    assert_eq!(
        row_widths(&worm.birth),
        [5, 5, 5, 4, 3],
        "the game's rows, from the lowest y"
    );
    assert_eq!(worm.grown, tumor.grown, "Footprint4x4CreepSourceGrown");
    assert_eq!(worm.start, tumor.grown, "Start is the grown footprint");
    assert_eq!(worm.period_ticks, ticks("11.25")?, "0.63 Normal s");
    assert_eq!(worm.delay_ticks, SimScalar::ZERO);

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
/// anchor's low corner (their area is `-1..1`), so each is symmetric about its centre. The one
/// exception is 5.0.14's own: the Nydus Worm's birth mask
/// (`CreepGrowthMediumNydusCreepSourceStart`, voidmulti Footprint:14-23) cuts two corners of one
/// side, and its rows are checked against the game's in
/// `shipped_masks_and_timing_match_the_game_data`.
#[test]
fn shipped_masks_are_point_symmetric_about_their_centre() -> TestResult {
    let catalogs = shipped()?;
    for rule in catalogs.units.creep_rules().sources() {
        let birth = (rule.name != "nydus_creep_growth").then_some(&rule.birth);
        let masks = [
            birth,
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

/// WP6 census: exactly two authored rows have a creep generation switch, both air units with the
/// same switch (5.0.14's Overlord and its transport form, the only `GenerateCreep` holders in the
/// melee catalog; the form since plan `2026-12-07-transport-unload-cadence` Amendment 1, A1.7).
/// Its rule is the only one with a delay, its 2×2 birth mask has four cells, and its switch
/// requires any of the two upgraded town halls: the structures that name a town hall's source
/// and are not the first of their line (they have a prerequisite). A required flag is only ever
/// `Creep`. The town halls' sources and WP3's placement data are pinned by
/// `creep_placement_tests.rs`, WP4's speeds by `creep_speed_tests.rs`, WP5's damage by
/// `creep_damage_tests.rs`.
#[test]
fn one_shipped_unit_generates_creep() -> TestResult {
    let catalogs = shipped()?;
    let units = &catalogs.units;
    for arch in units.archetypes() {
        assert!(
            PlacementFlags::CREEP.contains(arch.placement_requires),
            "{}",
            arch.slug
        );
    }
    // A derived faction's rows are their sources' (`coven_catalog_tests.rs`): the census counts
    // authored rows.
    let switches: Vec<_> = units
        .archetypes()
        .filter(|arch| !units.factions().is_derived(arch.faction))
        .filter_map(|arch| Some((arch, arch.capabilities.creep_generation.as_ref()?)))
        .collect();
    let [(holder, generation), (form, form_generation)] = switches.as_slice() else {
        return Err(format!("two switches expected, got {}", switches.len()).into());
    };
    assert_eq!(
        holder.default_locomotion.mover_type,
        sim_types::MoverType::Air
    );
    assert_eq!(
        form.default_locomotion.mover_type,
        sim_types::MoverType::Air
    );
    assert_eq!(
        generation, form_generation,
        "one switch for the Overlord and its form"
    );
    let rule = units
        .creep_rules()
        .source_id(&generation.source)
        .and_then(|id| units.creep_rules().source(id))
        .ok_or("the switch names a loaded rule")?;
    assert!(rule.delay_ticks > SimScalar::from_i32(26));
    assert!(rule.delay_ticks < SimScalar::from_i32(27));
    assert_eq!(rule.birth.cells().len(), 4);
    let delayed = units
        .creep_rules()
        .sources()
        .iter()
        .filter(|source| source.delay_ticks > SimScalar::ZERO)
        .count();
    assert_eq!(delayed, 1, "only the generation rule waits");
    let mut upgraded: Vec<&str> = units
        .archetypes()
        .filter(|arch| !units.factions().is_derived(arch.faction))
        .filter(|arch| arch.capabilities.creep_source.is_some())
        // The upgraded town halls are reached by morph (plan
        // `2026-12-02-morphs-larva-warpin-power` WP4), so their requirement is the morph's.
        .filter(|arch| arch.morph_only)
        .map(|arch| arch.slug.as_str())
        .collect();
    upgraded.sort_unstable();
    let mut required: Vec<&str> = generation
        .requires_any_structure
        .iter()
        .map(String::as_str)
        .collect();
    required.sort_unstable();
    assert_eq!(required, upgraded);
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
            "creep_source: Some(\"make_creep_8x6\"),",
            "creep_source: Some(\"no_such_source\"),",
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
            "source: \"make_creep_2x2_overlord\"",
            "source: \"no_such_source\"",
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
        let line = format!("requires_any_structure: {required},");
        bundle.edit("units.ron", |text| {
            replace_after(
                text,
                "slug: \"amber_pollen_dome\"",
                "requires_any_structure: [\"canopy_grove_dome\", \"primal_world_tree_dome\"],",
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
        Ok(text.replace("\"make_creep_8x6\"", "\"renamed_town_hall_creep\""))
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
            "creep_speed_multiplier: 1.3,",
            "creep_speed_multiplier: 0.9,",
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
            "creep_speed_multiplier: 1.3,",
            "creep_speed_multiplier: 1.5,",
        )
    })?;
    let catalogs = bundle.load()?;
    let factor = catalogs
        .units
        .get_by_slug("razor_mantis")
        .map(|arch| arch.creep_speed_multiplier)
        .ok_or("the unit")?;
    assert_eq!(factor, ticks("1.5")?);
    bundle.finish()?;
    Ok(())
}
