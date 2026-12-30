//! Everything `docs/media/missing-audio.md` asks for is asked for by the game, and the other way round.

#![allow(clippy::unwrap_used, clippy::panic)]

use std::collections::BTreeMap;
use std::path::PathBuf;

use sim_core::catalog::{RuntimeCatalogs, UnitCatalog};

use super::catalog::Sounds;
use super::cues::Cue;
use super::interface::SELECT_BUILDING;
use super::world::{BEGUN, DESTROYED, NAMES};
use crate::effects::catalog::schema::EventKind;
use crate::effects::catalog::EffectCatalog;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn read(path: &str) -> String {
    std::fs::read_to_string(root().join(path)).unwrap()
}

/// The names of the page and whether each is a loop. A unit's row stands for its two answers.
fn page() -> BTreeMap<String, bool> {
    let page = read("docs/media/missing-audio.md");
    let mut names = BTreeMap::new();
    let mut folder = None;
    for line in page.lines() {
        if line.starts_with("## ") {
            folder = None;
        }
        if let Some((_, rest)) = line.split_once("folder `audio/") {
            folder = rest.split_once('`').map(|(folder, _)| folder);
        }
        let cells: Vec<_> = line.trim_matches('|').split('|').map(str::trim).collect();
        let name = cells[0]
            .strip_prefix('`')
            .and_then(|name| name.strip_suffix('`'));
        let (Some(folder), Some(name), true) = (folder, name, line.starts_with('|')) else {
            continue;
        };
        if folder == "units/<slug>/" {
            for event in ["select", "order"] {
                names.insert(format!("units/{name}/{event}"), false);
            }
        } else {
            let looped = cells[2].starts_with("loop");
            assert_eq!(names.insert(name.to_owned(), looped), None, "{name} twice");
        }
    }
    names
}

/// Whether an effect that sounds as a loop has an end: it is held by its cause, or laid again and again.
fn may_loop(effects: &EffectCatalog, name: &str) -> bool {
    let effect = effects.effects.iter().find(|effect| effect.name == name);
    let effect = effect.unwrap();
    let is_held =
        matches!(effect.event, EventKind::Area | EventKind::Link) || effect.sustain.is_some();
    // The burn of a beam is laid at each of its strikes.
    is_held || effect.repeat.is_some() || name == "beam_burn"
}

/// What asks for the sound `name`, and whether that may be a loop.
fn who_asks(
    name: &str,
    (sounds, units, effects): (&Sounds, &UnitCatalog, &EffectCatalog),
    looks: &str,
) -> Option<(&'static str, bool)> {
    let factions = || units.factions().factions();
    let own = &sounds.own;
    if effects.effects.iter().any(|effect| effect.name == name) {
        // An effect nobody names is never born.
        let is_named = looks.contains(&format!("\"{name}\""));
        return is_named.then(|| ("an effect", may_loop(effects, name)));
    }
    if Cue::ALL.iter().any(|cue| cue.name() == name) {
        return Some(("the interface", false));
    }
    if own.shots.iter().any(|own| own.sound == name) {
        return Some(("a shot", false));
    }
    if own.launches.iter().any(|own| own.sound == name) {
        return Some(("a launch", false));
    }
    let ability = own.abilities.iter().find(|own| own.sound == name);
    if let Some(own) = ability {
        let unit = units.get_by_slug(&own.unit)?;
        let ability = unit.abilities.iter().find(|a| a.name == own.ability)?;
        return Some(("an ability", ability.effect.healer().is_some()));
    }
    if NAMES.contains(&name) {
        return Some(("the world", name == "building_burns"));
    }
    if factions().any(|faction| {
        [BEGUN, DESTROYED, SELECT_BUILDING]
            .map(|event| format!("{event}{}", faction.slug))
            .iter()
            .any(|n| n == name)
    }) {
        return Some(("a building", false));
    }
    let (slug, _) = name.strip_prefix("units/")?.split_once('/')?;
    units.get_by_slug(slug).map(|_| ("a unit", false))
}

#[test]
fn every_sound_of_the_page_is_asked_for_and_every_loop_has_an_end() {
    let assets = root().join("assets");
    let sounds = Sounds::load(&assets).unwrap();
    let units = RuntimeCatalogs::load_from_directory(assets.join("catalog"));
    let units = units.unwrap().units;
    let effects = EffectCatalog::load(&assets.join("catalog/effects.ron"), &assets).unwrap();
    let vocabulary = read("assets/catalog/effects.ron");
    let defaults = vocabulary.rsplit_once("\n    defaults: (").unwrap().1;
    let looks = ["units", "structures"].map(|name| read(&format!("assets/catalog/{name}.ron")));
    // What an effect lays itself is written there as `effect: "<name>"` or `impact: Some("<name>")`.
    let lays = |line: &&str| line.contains("effect: \"") || line.contains("impact: Some(\"");
    let laid = vocabulary.lines().filter(lays);
    let laid: String = laid.collect();
    let looks = looks.concat() + defaults + &laid;
    let page = page();
    assert!(page.len() > 200, "{} names", page.len());
    let game = (&sounds, &units, &effects);
    for (name, &looped) in &page {
        let asked = who_asks(name, game, &looks);
        let (by, may_loop) = asked.unwrap_or_else(|| panic!("nothing asks for {name}"));
        // A held effect may also sound once, at its beginning.
        let fits = looped == may_loop || (by == "an effect" && !looped);
        assert!(fits, "{name}, asked for by {by}: loop {looped}");
    }
    // A name that only the game has would wait for its clip for ever.
    let own = &sounds.own;
    let shots = own.shots.iter().map(|own| own.sound.clone());
    let abilities = own.abilities.iter().map(|own| own.sound.clone());
    let launches = own.launches.iter().map(|own| own.sound.clone());
    let mut names: Vec<_> = shots.chain(abilities).chain(launches).collect();
    names.extend(Cue::ALL.map(|cue| cue.name().to_owned()));
    names.extend(NAMES.map(str::to_owned));
    for faction in units.factions().factions() {
        names.extend(
            [BEGUN, DESTROYED, SELECT_BUILDING].map(|event| format!("{event}{}", faction.slug)),
        );
    }
    for name in names {
        assert!(page.contains_key(&name), "{name} is not on the page");
    }
}

/// A misspelt name would be silent, or heard as the sound of the effect, without an error.
#[test]
fn the_units_with_sounds_of_their_own_do_what_sounds() {
    let assets = root().join("assets");
    let own = Sounds::load(&assets).unwrap().own;
    let units = RuntimeCatalogs::load_from_directory(assets.join("catalog"));
    let units = units.unwrap().units;
    for shot in &own.shots {
        let unit = units.get_by_slug(&shot.unit).unwrap();
        let fired =
            unit.effects.weapons.iter().any(|weapon| {
                weapon.mode == shot.mode && weapon.travel.as_ref() == Some(&shot.effect)
            });
        assert!(fired, "{shot:?}");
    }
    for own in &own.abilities {
        let unit = units.get_by_slug(&own.unit).unwrap();
        let ability = unit.abilities.iter().find(|a| a.name == own.ability);
        let ability = ability.unwrap_or_else(|| panic!("{own:?}"));
        let is_seen = ability.effect.healer().is_some() || ability.prep_ticks > 0;
        assert!(is_seen, "{own:?}");
    }
    for own in &own.launches {
        let member = units.id_by_slug(&own.unit).unwrap();
        let mut hangars = units
            .archetypes()
            .filter_map(|unit| unit.capabilities.hangar.as_ref());
        assert!(hangars.any(|hangar| hangar.member == member), "{own:?}");
    }
}

/// Mining goes on all match long.
#[test]
fn the_sounds_of_mining_are_quiet_and_rare() {
    let sounds = Sounds::load(&root().join("assets")).unwrap();
    for name in ["gather_minerals", "deliver_cargo"] {
        if let Some(id) = sounds.id(name) {
            let sound = sounds.sound(id);
            assert!(
                sound.gain <= 0.3 && sound.repeat >= 0.3,
                "{name}: {sound:?}"
            );
        }
    }
}
