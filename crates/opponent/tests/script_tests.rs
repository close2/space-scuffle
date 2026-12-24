//! The script files and slots an opponent is loaded from, and every way they can be wrong.
//!
//! # Responsibility
//! Holds the shipped scripts to the catalogs, one for every start loadout a skirmish scenario
//! uses, and each typed refusal of a broken script or slot.
//!
//! # Invariants
//! - Reads the shipped `assets/` at their runtime paths. Slugs come from data.

use opponent::{
    load_opponents, ArmyFirst, CastingPlan, LevelSet, OpponentError, OpponentScript, OpponentSlot,
    ScriptLibrary, Strategy,
};
use sim_core::catalog::RuntimeCatalogs;
use sim_core::scenario::{PlayerSetup, ScenarioManifest};
use sim_types::Supply;
use std::collections::BTreeSet;
use std::error::Error;
use std::path::{Path, PathBuf};

type TestResult = Result<(), Box<dyn Error>>;

const CASTING: CastingPlan = CastingPlan {
    reaction_ticks: 12,
    least_enemy: 3,
    linger_ticks: 75,
    helped: 4,
    area_worth: 4,
};

fn assets() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets")
}

fn catalogs() -> Result<RuntimeCatalogs, Box<dyn Error>> {
    Ok(RuntimeCatalogs::load_from_directory(
        assets().join("catalog"),
    )?)
}

/// A shipped script to break.
fn sample() -> Result<OpponentScript, Box<dyn Error>> {
    let library = ScriptLibrary::load(&assets())?;
    Ok(library
        .scripts()
        .first()
        .ok_or("a script ships")?
        .script
        .clone())
}

#[test]
fn every_skirmish_loadout_has_a_script_that_resolves() -> TestResult {
    let (library, catalogs) = (ScriptLibrary::load(&assets())?, catalogs()?);
    for entry in library.scripts() {
        let strategy = entry.script.resolve(&catalogs)?;
        assert_eq!(strategy.goals.len(), entry.script.goals.len());
        assert_eq!(strategy.army.len(), entry.script.army.len());
    }
    let mut played = BTreeSet::new();
    for file in std::fs::read_dir(assets().join("scenarios"))? {
        let path = file?.path();
        let name = path.file_stem().and_then(|stem| stem.to_str());
        if name.is_some_and(|name| name.ends_with("skirmish")) {
            let manifest = ScenarioManifest::from_ron_str(&std::fs::read_to_string(&path)?)?;
            played.extend(
                manifest
                    .players
                    .into_iter()
                    .map(|player| player.loadout_slug),
            );
        }
    }
    assert!(
        played.len() >= 4,
        "every faction has a skirmish: {played:?}"
    );
    for loadout in &played {
        assert!(
            library.for_loadout(loadout).next().is_some(),
            "no script plays {loadout}"
        );
    }
    Ok(())
}

#[test]
fn a_broken_script_is_refused_by_the_field_at_fault() -> TestResult {
    let catalogs = catalogs()?;
    let refusal = |change: &dyn Fn(&mut OpponentScript)| -> Result<OpponentError, Box<dyn Error>> {
        let mut script = sample()?;
        change(&mut script);
        Ok(script
            .resolve(&catalogs)
            .err()
            .ok_or("the script must be refused")?)
    };
    assert!(matches!(
        refusal(&|script| script.format_version = 2)?,
        OpponentError::Version(2)
    ));
    assert!(matches!(
        refusal(&|script| script.decision_ticks = 0)?,
        OpponentError::OutOfRange("decision_ticks")
    ));
    assert!(matches!(
        refusal(&|script| script.army.clear())?,
        OpponentError::OutOfRange("army")
    ));
    assert!(matches!(
        refusal(&|script| script.goals[0].count = 0)?,
        OpponentError::OutOfRange("goals.count")
    ));
    assert!(matches!(
        refusal(&|script| script.attack.largest_wave = 0)?,
        OpponentError::OutOfRange("attack.largest_wave")
    ));
    assert!(matches!(
        refusal(&|script| {
            script.army_first = Some(ArmyFirst {
                workers: 0,
                army: 1,
            });
        })?,
        OpponentError::OutOfRange("army_first.workers")
    ));
    assert!(matches!(
        refusal(&|script| {
            script.casting = Some(CastingPlan {
                least_enemy: 0,
                ..CASTING
            });
        })?,
        OpponentError::OutOfRange("casting.least_enemy")
    ));
    assert!(matches!(
        refusal(&|script| {
            script.casting = Some(CastingPlan {
                area_worth: 0,
                ..CASTING
            });
        })?,
        OpponentError::OutOfRange("casting.area_worth")
    ));
    assert!(matches!(
        refusal(&|script| {
            if let Some(plan) = &mut script.surrender {
                plan.outmatched_percent = 99;
            }
        })?,
        OpponentError::OutOfRange("surrender.outmatched_percent")
    ));
    assert!(matches!(
        refusal(&|script| script.goals[0].have = "no_such_thing".to_owned())?,
        OpponentError::UnknownIdentity { role: "goal", .. }
    ));
    assert!(matches!(
        refusal(&|script| script.worker = script.extractor.clone())?,
        OpponentError::Unsuitable { role: "worker", .. }
    ));
    assert!(matches!(
        refusal(&|script| script.goals[1].new_base = true)?,
        OpponentError::Unsuitable {
            role: "new_base",
            ..
        }
    ));
    assert!(matches!(
        refusal(&|script| script.expansion.attempts = 0)?,
        OpponentError::OutOfRange("expansion.attempts")
    ));
    assert!(matches!(
        refusal(&|script| script.supply_provider = script.extractor.clone())?,
        OpponentError::Unsuitable {
            role: "supply_provider",
            ..
        }
    ));
    assert!(matches!(
        refusal(&|script| script.army[0].unit = script.worker.clone())?,
        OpponentError::Unsuitable { role: "army", .. }
    ));
    Ok(())
}

#[test]
fn a_goal_of_another_faction_is_refused() -> TestResult {
    let (library, catalogs) = (ScriptLibrary::load(&assets())?, catalogs()?);
    let [first, second, ..] = library.scripts() else {
        return Err("two scripts ship".into());
    };
    let mut script = first.script.clone();
    script.goals[0].have.clone_from(&second.script.extractor);
    assert!(matches!(
        script.resolve(&catalogs),
        Err(OpponentError::Unsuitable { role: "goal", .. })
    ));
    Ok(())
}

#[test]
fn a_slot_must_be_a_player_once_and_match_its_script() -> TestResult {
    let (library, catalogs) = (ScriptLibrary::load(&assets())?, catalogs()?);
    let [first, second, ..] = library.scripts() else {
        return Err("two scripts ship".into());
    };
    let players = [PlayerSetup {
        player_slot: 1,
        loadout_slug: first.script.loadout.clone(),
    }];
    let slot = |player_slot: u8, script: &Path| OpponentSlot {
        player_slot,
        script: script.to_owned(),
        level: None,
    };
    let load = |slots: &[OpponentSlot]| load_opponents(&assets(), slots, &players, &catalogs);
    let good = slot(1, &first.path);
    assert_eq!(load(std::slice::from_ref(&good))?.len(), 1);
    assert_eq!(load(&[])?.len(), 0);
    assert!(matches!(
        load(&[good.clone(), good]),
        Err(OpponentError::Slot(1))
    ));
    assert!(matches!(
        load(&[slot(0, &first.path)]),
        Err(OpponentError::Slot(0))
    ));
    assert!(matches!(
        load(&[slot(1, &second.path)]),
        Err(OpponentError::Loadout { slot: 1, .. })
    ));
    assert!(matches!(
        load(&[slot(1, Path::new("opponents/absent.ron"))]),
        Err(OpponentError::Io { .. })
    ));
    assert!(matches!(
        load(&[slot(1, Path::new("catalog/units.ron"))]),
        Err(OpponentError::Ron { .. })
    ));
    Ok(())
}

/// Three levels or more ship; each plays every script, and a weaker one never has more of anything
/// compared here. Bases are not: a second one does not make every level stronger.
#[test]
fn every_level_plays_every_script_and_only_withholds() -> TestResult {
    let (library, catalogs) = (ScriptLibrary::load(&assets())?, catalogs()?);
    let levels = LevelSet::load(&assets())?;
    assert!(levels.levels().len() >= 3);
    for loadout in levels
        .levels()
        .iter()
        .flat_map(|level| level.workers_percent_of.keys())
    {
        assert!(library.for_loadout(loadout).next().is_some(), "{loadout}");
    }
    for entry in library.scripts() {
        let full = entry.script.resolve(&catalogs)?;
        let played: Vec<_> = levels
            .levels()
            .iter()
            .map(|level| level.adjust(&entry.script.loadout, full.clone()))
            .chain([full.clone()])
            .collect();
        for pair in played.windows(2) {
            let (weak, strong) = (&pair[0], &pair[1]);
            assert!(weak.workers <= strong.workers);
            let pause = |strategy: &Strategy| strategy.army_first.map(|p| (p.workers, p.army));
            assert!(pause(weak) <= pause(strong));
            // A pause no army of the level could end would stop the growth for good.
            let army = |strategy: &Strategy| strategy.army_first.map(|p| Supply::whole(p.army));
            assert!(army(weak).is_none_or(|army| army <= weak.army_supply));
            assert!(weak.army_supply <= strong.army_supply);
            assert!(weak.decision_ticks >= strong.decision_ticks);
            assert!(weak.reaction_ticks >= strong.reaction_ticks);
            assert!(weak.first_wave_tick >= strong.first_wave_tick);
            assert!(weak.attack.first_wave <= strong.attack.first_wave);
            assert!(weak.casting.is_none() || weak.casting == strong.casting);
        }
        assert!(played[0].workers < played[played.len() - 2].workers);
        assert_eq!(played[0].casting, None, "a first game meets no abilities");
    }
    Ok(())
}

/// A slot names its level; one without plays at the file's default, as every older scenario does.
#[test]
fn a_slot_names_its_level_or_plays_the_default() -> TestResult {
    let (library, catalogs) = (ScriptLibrary::load(&assets())?, catalogs()?);
    let levels = LevelSet::load(&assets())?;
    let entry = library.scripts().first().ok_or("a script ships")?;
    let players = [PlayerSetup {
        player_slot: 0,
        loadout_slug: entry.script.loadout.clone(),
    }];
    let path = entry.path.display();
    let load = |level: &str| -> Result<_, Box<dyn Error>> {
        let text = format!("(player_slot: 0, script: \"{path}\"{level})");
        let slot: OpponentSlot = ron::from_str(&text)?;
        assert_eq!(
            ron::from_str::<OpponentSlot>(&ron::to_string(&slot)?)?,
            slot
        );
        Ok(load_opponents(&assets(), &[slot], &players, &catalogs))
    };
    let default = load("")??;
    assert_eq!(default[0].level_name, levels.get(None)?.display_name);
    for level in levels.levels() {
        let loaded = load(&format!(", level: Some(\"{}\")", level.slug))??;
        assert_eq!(loaded[0].level_name, level.display_name);
        assert_eq!(
            loaded[0].strategy,
            level.adjust(&entry.script.loadout, entry.script.resolve(&catalogs)?)
        );
    }
    assert!(matches!(
        load(", level: Some(\"no_such_level\")")?,
        Err(OpponentError::UnknownLevel(slug)) if slug == "no_such_level"
    ));
    Ok(())
}
