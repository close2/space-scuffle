//! What two machines compare before a match: the digests cover what decides it, and nothing else.
//!
//! # Responsibility
//! The proof of [`client::content_identity`] on copies of the shipped assets: the digested files
//! suffice to build and play a match, a new file in the catalog must be sorted into rules or
//! presentation here, a change of any rule file or map is seen, and line ends are not.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use client::content_identity::{
    build_label, identity, map_digest, map_file, map_slug, report, rules_digest, rules_files,
};
use lockstep::Slug;
use opponent::{load_opponents, OpponentSlot, ScriptLibrary};
use sim_core::catalog::RuntimeCatalogs;
use sim_core::checksum::CHECKSUM_SCHEMA_VERSION;
use sim_core::scenario::{build_world_with_catalogs, PlayerSetup, StartLoadoutCatalog};
use sim_map::MapFile;
use sim_types::{Tick, TickBundle};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

/// The catalog files that only change how a match looks or sounds. A new file of the catalog
/// directory belongs here or, if the simulation reads it, into what `rules_files` lists.
const PRESENTATION: [&str; 17] = [
    "bubble_optics.ron",
    "bubble_stills.ron",
    "card_names.ron",
    "card_words.ron",
    "creep_look.ron",
    "damaged_look.ron",
    "doodads.ron",
    "effects.ron",
    "fog_of_war.ron",
    "map_entity_visuals.ron",
    "media_budget.ron",
    "media_style.ron",
    "minimap.ron",
    "playback_rates.ron",
    "sounds.ron",
    "terrain_themes.ron",
    "unit_models.ron",
];

fn shipped() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets")
}

/// The names of the files directly in `directory`, sorted.
fn names_in(directory: &Path) -> TestResult<BTreeSet<String>> {
    let mut names = BTreeSet::new();
    for entry in std::fs::read_dir(directory)? {
        let name = entry?.file_name();
        names.insert(name.to_str().ok_or("a Unicode name")?.to_owned());
    }
    Ok(names)
}

fn maps() -> TestResult<Vec<Slug>> {
    let names = names_in(&shipped().join("maps"))?;
    let maps: Vec<Slug> = names
        .iter()
        .filter_map(|name| map_slug(Path::new(name)))
        .collect();
    assert_ne!(maps.first(), None);
    Ok(maps)
}

/// A copy of the shipped catalogs, opponents and maps, each file passed through `edit`.
fn copy_of_shipped(edit: impl Fn(Vec<u8>) -> Vec<u8>) -> TestResult<tempfile::TempDir> {
    let root = tempfile::tempdir()?;
    for directory in ["catalog", "opponents", "maps"] {
        std::fs::create_dir(root.path().join(directory))?;
        for name in names_in(&shipped().join(directory))? {
            let content = std::fs::read(shipped().join(directory).join(&name))?;
            std::fs::write(root.path().join(directory).join(name), edit(content))?;
        }
    }
    Ok(root)
}

#[test]
fn every_file_of_the_catalog_is_either_a_rule_or_presentation() -> TestResult {
    let rules: BTreeSet<String> = rules_files(&shipped())?.into_iter().collect();
    for name in names_in(&shipped().join("catalog"))? {
        let digested = rules.contains(&format!("catalog/{name}"));
        let presentation = PRESENTATION.contains(&name.as_str());
        assert!(
            digested != presentation,
            "catalog/{name}: a rule file must be in rules_files, any other in PRESENTATION"
        );
    }
    for name in names_in(&shipped().join("opponents"))? {
        assert!(rules.contains(&format!("opponents/{name}")), "{name}");
    }
    assert!(rules.iter().all(|file| !file.contains('\\')));
    Ok(())
}

/// A file the loaders of a match came to read beside the digested ones would be missing here.
#[test]
fn the_digested_files_and_a_map_suffice_to_play() -> TestResult {
    let root = tempfile::tempdir()?;
    let root = root.path();
    let mut files: Vec<PathBuf> = rules_files(&shipped())?
        .into_iter()
        .map(PathBuf::from)
        .collect();
    files.extend(maps()?.iter().map(map_file));
    for file in &files {
        std::fs::create_dir_all(root.join(file).parent().ok_or("a directory")?)?;
        std::fs::copy(shipped().join(file), root.join(file))?;
    }
    let catalogs = RuntimeCatalogs::load_from_directory(root.join("catalog"))?;
    let loadouts = StartLoadoutCatalog::load(root.join("catalog/start_loadouts.ron"))?;
    let scripts = ScriptLibrary::load(root)?;
    for map in maps()? {
        let document = MapFile::load(&root.join(map_file(&map)))?.decode()?;
        for entry in scripts.scripts() {
            let players = [0, 1].map(|player_slot| PlayerSetup {
                player_slot,
                loadout_slug: entry.script.loadout.clone(),
            });
            let slots = [OpponentSlot {
                player_slot: 1,
                script: entry.path.clone(),
                level: None,
            }];
            let opponent = load_opponents(root, &slots, &players, &catalogs)?;
            let mut opponent = opponent[0].start(&document, 7);
            let mut world = build_world_with_catalogs(
                &document,
                &loadouts,
                &players,
                7,
                catalogs.units.clone(),
                catalogs.upgrades.clone(),
            )?;
            let mut commands = Vec::new();
            opponent.decide(&world, &mut commands);
            world.step(&TickBundle {
                tick: Tick(world.current_tick),
                commands,
                state_checksum: None,
            });
            assert_eq!(world.diagnostics(), []);
        }
    }
    Ok(())
}

#[test]
fn a_change_of_any_rule_file_is_seen_and_presentation_is_not() -> TestResult {
    let root = copy_of_shipped(|content| content)?;
    let root = root.path();
    let base = rules_digest(root)?;
    assert_eq!(base, rules_digest(&shipped())?);
    let edited = |file: &str| -> TestResult<bool> {
        let path = root.join(file);
        let before = std::fs::read(&path)?;
        std::fs::write(&path, [&before[..], b"// edited\n"].concat())?;
        let seen = rules_digest(root)? != base;
        std::fs::write(&path, before)?;
        Ok(seen)
    };
    for file in rules_files(root)? {
        assert!(edited(&file)?, "{file}");
    }
    for name in PRESENTATION {
        assert!(!edited(&format!("catalog/{name}"))?, "{name}");
    }
    for name in names_in(&root.join("maps"))? {
        assert!(!edited(&format!("maps/{name}"))?, "{name}");
    }
    // A script added or renamed counts too.
    std::fs::write(root.join("opponents/zz_new.ron"), "()")?;
    assert_ne!(rules_digest(root)?, base);
    Ok(())
}

#[test]
fn each_map_has_its_own_digest() -> TestResult {
    let root = copy_of_shipped(|content| content)?;
    let root = root.path();
    let digests = maps()?
        .iter()
        .map(|map| map_digest(root, map).map(|digest| digest.0))
        .collect::<Result<BTreeSet<_>, _>>()?;
    assert_eq!(digests.len(), maps()?.len());
    let map = maps()?.remove(0);
    let before = map_digest(root, &map)?;
    let path = root.join(map_file(&map));
    std::fs::write(&path, [&std::fs::read(&path)?[..], b" "].concat())?;
    assert_ne!(map_digest(root, &map)?, before);
    assert!(map_digest(root, &Slug::new("no_such_map")?).is_err());
    assert_eq!(map_slug(Path::new("maps/a.decor.ron")), None);
    assert_eq!(map_slug(Path::new("maps/A B.scmap.ron")), None);
    Ok(())
}

/// `content` as a checkout or an editor on Windows may leave it: lines end with CR LF.
fn with_windows_line_ends(content: Vec<u8>) -> Vec<u8> {
    let text: Vec<u8> = content.into_iter().filter(|&byte| byte != b'\r').collect();
    text.split(|&byte| byte == b'\n')
        .collect::<Vec<_>>()
        .join(&b"\r\n"[..])
}

/// A program with its assets beside it, here as a package made on Windows holds them, tells the
/// other computer what `cargo run` in the checkout does. Cargo names the checkout to this test and
/// so to the program, which must take its own files all the same: they lack one map.
#[test]
fn a_package_of_another_system_has_the_identity_of_the_checkout() -> TestResult {
    let scratch = Path::new(env!("CARGO_TARGET_TMPDIR"));
    std::fs::create_dir_all(scratch)?;
    let package = tempfile::tempdir_in(scratch)?;
    let assets = copy_of_shipped(with_windows_line_ends)?;
    let left_out = maps()?.remove(0);
    std::fs::remove_file(assets.path().join(map_file(&left_out)))?;
    let beside = package.path().join("assets");
    for directory in ["catalog", "opponents", "maps", "shaders"] {
        std::fs::create_dir_all(beside.join(directory))?;
    }
    for directory in ["catalog", "opponents", "maps"] {
        for name in names_in(&assets.path().join(directory))? {
            let file = Path::new(directory).join(name);
            std::fs::copy(assets.path().join(&file), beside.join(&file))?;
        }
    }
    std::fs::write(beside.join("shaders/bubble_dome.wgsl"), [])?;
    let program = package
        .path()
        .join(format!("game{}", std::env::consts::EXE_SUFFIX));
    // A link, not a copy: the program with its debug information is large.
    std::fs::hard_link(env!("CARGO_BIN_EXE_client"), &program)?;
    let output = std::process::Command::new(&program)
        .arg("--content-identity")
        .env_remove("SPACE_SCUFFLE_ASSETS")
        .output()?;
    assert!(output.status.success(), "{output:?}");
    let expected: Vec<String> = report(&shipped())?
        .lines()
        .filter(|line| !line.starts_with(&format!("identity map {left_out} ")))
        .map(str::to_owned)
        .collect();
    let printed = String::from_utf8(output.stdout)?;
    assert_eq!(printed.lines().collect::<Vec<_>>(), expected);
    assert_eq!(expected.len(), 1 + maps()?.len());
    Ok(())
}

#[test]
fn line_ends_do_not_change_the_digests() -> TestResult {
    let windows = copy_of_shipped(with_windows_line_ends)?;
    assert!(std::fs::read(windows.path().join("catalog/units.ron"))?.contains(&b'\r'));
    assert_eq!(rules_digest(windows.path())?, rules_digest(&shipped())?);
    for map in maps()? {
        assert_eq!(
            map_digest(windows.path(), &map)?,
            map_digest(&shipped(), &map)?
        );
    }
    Ok(())
}

#[test]
fn the_identity_names_the_checksum_schema_the_simulation_and_the_rules() -> TestResult {
    let identity = identity(&shipped())?;
    assert_eq!(identity.build, build_label());
    assert!(identity
        .build
        .as_str()
        .contains(&format!(" schema {CHECKSUM_SCHEMA_VERSION} simulation ")));
    assert_eq!(identity.rules, rules_digest(&shipped())?);
    assert!(rules_digest(Path::new("no/such/root")).is_err());
    Ok(())
}
