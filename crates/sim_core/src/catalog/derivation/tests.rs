//! Unit tests of the faction derivation (plan `2026-12-09-nocturne-coven-faction` U-D1 to U-D6).
//!
//! They run on a synthetic catalog, so they do not depend on the shipped roster: three
//! factions (`src`, the source; `dst`, the derived one; `other`, a third) with one weapon and
//! one armour class each, a source faction of four units, three structures and two upgrades, and
//! one unit, structure and upgrade of `other`. The raw rows are shipped rows used as templates,
//! re-identified and given exactly the references each test needs.

use super::super::larva::LarvaSpecDef;
use super::super::warp::WarpTrainDef;
use super::super::{parse_structures_file, parse_units_file};
use super::*;
use crate::upgrades::UpgradeCatalog;
use sim_types::{ImpactSpawn, RallyUsers, SpawnOrder};

type TestResult = Result<(), Box<dyn std::error::Error>>;

/// Three factions with one weapon and one armour class each.
const FACTIONS: &str = r#"(
    factions: [
        (faction_id: 0, slug: "src", display_name: "Source", accent_srgb: (1, 2, 3), lore: "s"),
        (faction_id: 1, slug: "dst", display_name: "Derived", accent_srgb: (4, 5, 6), lore: "d"),
        (faction_id: 2, slug: "other", display_name: "Other", accent_srgb: (7, 8, 9), lore: "o"),
    ],
    weapon_classes: [
        (class_id: 0, slug: "src_w", faction: "src", display_name: "Source Weapons"),
        (class_id: 1, slug: "dst_w", faction: "dst", display_name: "Derived Weapons"),
        (class_id: 2, slug: "other_w", faction: "other", display_name: "Other Weapons"),
    ],
    armor_classes: [
        (class_id: 0, slug: "src_a", faction: "src", display_name: "Source Armor"),
        (class_id: 1, slug: "dst_a", faction: "dst", display_name: "Derived Armor"),
        (class_id: 2, slug: "other_a", faction: "other", display_name: "Other Armor"),
    ],
)"#;

/// The upgrades: two of the source, one of `other`.
const UPGRADES: &str = r#"(upgrades: [
    (upgrade_id: 1, slug: "src_up1", name: "src_up1", display_name: "Up One", faction: "src",
     level: 1, mineral_cost: 100, gas_cost: 100, research_ticks: 10, researched_at: "src_hall",
     requires_structures: ["src_lair", "other_hall"],
     effects: [
        WeaponDamageLevel(weapon_class: "src_w", level: 1),
        ArmorLevel(armor_class: "src_a", level: 1),
        ModifyUnitStat(target_slug: "src_unit_a", max_hp_delta: 10),
        UnlockAbility(target_slug: "src_unit_b", ability_slug: "Raise"),
     ]),
    (upgrade_id: 2, slug: "src_up2", name: "src_up2", display_name: "Up Two", faction: "src",
     level: 1, mineral_cost: 100, gas_cost: 100, research_ticks: 10, researched_at: "src_lair",
     effects: [WeaponDamageLevel(weapon_class: "other_w", level: 1)]),
    (upgrade_id: 3, slug: "other_up", name: "other_up", display_name: "Other Up", faction: "other",
     level: 1, mineral_cost: 100, gas_cost: 100, research_ticks: 10, researched_at: "other_hall",
     effects: []),
])"#;

/// The derivation of `dst` from `src`; entries listed in descending ID order, so the tests see
/// that the derived rows are sorted.
const DERIVATION: &str = r#"(
    format_version: 1,
    derivations: [(
        faction: "dst",
        from: "src",
        weapon_classes: {"src_w": "dst_w"},
        armor_classes: {"src_a": "dst_a"},
        units: [
            (from: "src_unit_d", slug: "dst_unit_d", unit_type_id: 33, display_name: "Dst D",
             lore: "ld", sc2_analogue: "ad", weapon_names: {"Claw": "Talon"},
             veo_prompts: {Idle: "dst d"}),
            (from: "src_unit_c", slug: "dst_unit_c", unit_type_id: 32, display_name: "Dst C",
             lore: "lc", sc2_analogue: "ac", weapon_names: {"Claw": "Talon"},
             veo_prompts: {Idle: "dst c"}),
            (from: "src_unit_b", slug: "dst_unit_b", unit_type_id: 31, display_name: "Dst B",
             lore: "lb", sc2_analogue: "ab", weapon_names: {"Claw": "Talon"},
             veo_prompts: {Idle: "dst b"}),
            (from: "src_unit_a", slug: "dst_unit_a", unit_type_id: 30, display_name: "Dst A",
             lore: "la", sc2_analogue: "aa", weapon_names: {"Claw": "Talon", "Spike": "Barb"},
             veo_prompts: {Idle: "dst a"}),
        ],
        structures: [
            (from: "src_tumor", slug: "dst_tumor", structure_type_id: 132, display_name: "Dst Tumor",
             lore_description: "lt", sc2_inspiration: "it", veo_prompts: {"Idle": "dst tumor"}),
            (from: "src_lair", slug: "dst_lair", structure_type_id: 131, display_name: "Dst Lair",
             lore_description: "ll", sc2_inspiration: "il", veo_prompts: {"Idle": "dst lair"}),
            (from: "src_hall", slug: "dst_hall", structure_type_id: 130, display_name: "Dst Hall",
             lore_description: "lh", sc2_inspiration: "ih", veo_prompts: {"Idle": "dst hall"}),
        ],
        upgrades: [
            (from: "src_up2", slug: "dst_up2", upgrade_id: 5, display_name: "Dst Two"),
            (from: "src_up1", slug: "dst_up1", upgrade_id: 4, display_name: "Dst One"),
        ],
    )],
)"#;

/// The synthetic raw rows and their factions.
struct Fixture {
    factions: FactionCatalog,
    units: Vec<UnitArchetypeDef>,
    structures: Vec<StructureArchetypeDef>,
    upgrades: Vec<UpgradeDefFile>,
}

impl Fixture {
    /// The synthetic catalog, before any derivation.
    fn new() -> Result<Self, Box<dyn std::error::Error>> {
        let units = vec![
            unit_a()?,
            plain_unit("src_unit_b", 11, "src")?,
            plain_unit("src_unit_c", 12, "src")?,
            plain_unit("src_unit_d", 13, "src")?,
            plain_unit("other_unit", 20, "other")?,
        ];
        let structures = vec![
            hall()?,
            plain_structure("src_lair", 101, "src")?,
            plain_structure("src_tumor", 102, "src")?,
            plain_structure("other_hall", 110, "other")?,
        ];
        Ok(Self {
            factions: FactionCatalog::from_ron_str(FACTIONS)?,
            units,
            structures,
            upgrades: UpgradeCatalog::parse_file(UPGRADES)?.upgrades,
        })
    }

    /// Applies the derivation `text` to the rows.
    fn derive(&mut self, text: &str) -> Result<(), SimCoreError> {
        let file = parse(text)?;
        apply(
            &file,
            &self.factions,
            &mut RawRows {
                units: &mut self.units,
                structures: &mut self.structures,
                upgrades: &mut self.upgrades,
            },
        )?;
        Ok(())
    }

    /// The unit row `slug`.
    fn unit(&self, slug: &str) -> Result<&UnitArchetypeDef, String> {
        self.units
            .iter()
            .find(|row| row.slug == slug)
            .ok_or_else(|| format!("no unit {slug}"))
    }

    /// The structure row `slug`.
    fn structure(&self, slug: &str) -> Result<&StructureArchetypeDef, String> {
        self.structures
            .iter()
            .find(|row| row.slug == slug)
            .ok_or_else(|| format!("no structure {slug}"))
    }
}

/// The shipped raw rows, the templates of the synthetic ones.
fn shipped() -> Result<(Vec<UnitArchetypeDef>, Vec<StructureArchetypeDef>), SimCoreError> {
    let units = parse_units_file(include_str!("../../../../../assets/catalog/units.ron"))?;
    let structures =
        parse_structures_file(include_str!("../../../../../assets/catalog/structures.ron"))?;
    Ok((units.units, structures.structures))
}

/// A shipped armed unit re-identified as `slug` of `faction`, with no references but its
/// weapon's class and its armour class, and its weapon named `Claw`.
fn plain_unit(
    slug: &str,
    id: u16,
    faction: &str,
) -> Result<UnitArchetypeDef, Box<dyn std::error::Error>> {
    let (units, _) = shipped()?;
    let mut row = units
        .into_iter()
        .find(|row| row.ground_weapon.is_some() && row.modes.is_empty())
        .ok_or("a shipped armed unit without modes")?;
    let mut weapon = row.ground_weapon.take().ok_or("its weapon")?;
    weapon.name = "Claw".to_owned();
    weapon.weapon_class = Some(format!("{faction}_w"));
    weapon.impact_spawn = None;
    row.slug = slug.to_owned();
    row.unit_type_id = id;
    row.faction = faction.to_owned();
    row.ground_weapon = Some(weapon);
    row.air_weapon = None;
    row.weapon = None;
    row.capabilities = CapabilitiesDef::default();
    row.abilities.clear();
    row.requires_structures.clear();
    row.trains_units.clear();
    row.researches_upgrades.clear();
    row.armor_class = Some(format!("{faction}_a"));
    row.veo_prompts = BTreeMap::from([(AnimState::Idle, format!("{slug} idle"))]);
    Ok(row)
}

/// Unit A: one reference of every unit-side kind, to source and third-faction rows.
fn unit_a() -> Result<UnitArchetypeDef, Box<dyn std::error::Error>> {
    let (units, _) = shipped()?;
    let mut row = plain_unit("src_unit_a", 10, "src")?;
    if let Some(weapon) = &mut row.ground_weapon {
        weapon.impact_spawn = Some(ron::from_str(
            r#"(unit: "src_unit_d", per_strike: 1, search_range: 0.0, order: AttackTargetOrPoint)"#,
        )?);
    }
    let mut mode = units
        .iter()
        .find_map(|row| row.modes.first())
        .ok_or("a shipped mode")?
        .clone();
    let mut spike = row.ground_weapon.clone().ok_or("weapon")?;
    spike.name = "Spike".to_owned();
    spike.impact_spawn = None;
    mode.ground_weapon_override = Some(Some(spike));
    mode.air_weapon_override = None;
    row.modes = vec![mode];
    row.requires_structures = vec!["src_hall".to_owned(), "other_hall".to_owned()];
    row.trains_units = vec!["src_unit_b".to_owned()];
    row.researches_upgrades = vec!["src_up1".to_owned(), "other_up".to_owned()];
    row.abilities = vec![place_ability(&units, "src_tumor")?, siege_ability(&units)?];
    row.capabilities = capabilities(&units)?;
    Ok(row)
}

/// Unit A's capabilities: transport, hangar, death spawn, creep generation, morph, autocast.
fn capabilities(units: &[UnitArchetypeDef]) -> Result<CapabilitiesDef, Box<dyn std::error::Error>> {
    let mut morph = units
        .iter()
        .find_map(|row| row.capabilities.morphs.first())
        .ok_or("a shipped morph")?
        .clone();
    morph.into = "src_unit_b".to_owned();
    morph.via = Some("src_unit_c".to_owned());
    morph.requires_structures = vec!["src_lair".to_owned()];
    morph.requires_upgrades = vec!["src_up2".to_owned()];
    Ok(CapabilitiesDef {
        transport: Some(ron::from_str(
            r#"(cargo_space: 8, max_cargo_count: 8, max_cargo_size: 8, load_range: 1.0,
                max_unload_range: 1.0, unload_period_ticks: 1, cargo_death: true,
                smart_load: true, load_all_radius: None,
                passenger_types: ["src_unit_b", "other_unit"], passenger_factions: ["src", "other"],
                passenger_attributes: [], targeted_unload: false, garrison: None,
                hold: None, load_period_ticks: 0, initial_unload_delay_ticks: 0)"#,
        )?),
        hangar: Some(ron::from_str(
            r#"(member: "src_unit_d", max_count: 1, start_count: 0, build_ticks: 1,
                queue_size: 1, auto_build: false, leash: 1.0, on_death: KillMembers)"#,
        )?),
        death_spawn: Some(ron::from_str(
            r#"(unit: "src_unit_d", count: 1, delay_ticks: 0, search_range: 0.0,
                disabled_while_constructing: false)"#,
        )?),
        creep_generation: Some(CreepGenerationSpec {
            source: "creep_source_key".to_owned(),
            requires_any_structure: vec!["src_lair".to_owned(), "other_hall".to_owned()],
        }),
        morphs: vec![morph],
        autocasts: vec![AutocastSpec {
            source: AutocastSource::Morph("src_unit_b".to_owned()),
            name: "Morph Key".to_owned(),
            on_at_creation: false,
            toggle: None,
        }],
        ..CapabilitiesDef::default()
    })
}

/// A shipped ability turned into one that places `structure`.
fn place_ability(units: &[UnitArchetypeDef], structure: &str) -> Result<AbilitySpec, String> {
    let mut ability = units
        .iter()
        .find_map(|row| row.abilities.first())
        .ok_or("a shipped ability")?
        .clone();
    ability.name = "Raise".to_owned();
    ability.effect = AbilityEffectSpec::PlaceStructure(PlaceStructureSpec {
        structure: structure.to_owned(),
        site_excludes: Vec::new(),
    });
    Ok(ability)
}

/// A shipped ability turned into a siege toggle whose resolved weapon names source class 0 and
/// spawns source unit 13 (`src_unit_d`): the resolved-ID references.
fn siege_ability(units: &[UnitArchetypeDef]) -> Result<AbilitySpec, String> {
    let mut ability = place_ability(units, "src_tumor")?;
    let catalogs = crate::test_support::shipped_catalogs();
    let mut weapon = catalogs
        .units
        .archetypes()
        .find_map(|arch| arch.weapon.clone())
        .ok_or("a shipped resolved weapon")?;
    weapon.name = "Claw".to_owned();
    weapon.weapon_class = Some(WeaponClassId(0));
    weapon.impact_spawn = Some(ImpactSpawn {
        unit: UnitTypeId(13),
        per_strike: 1,
        search_range: sim_types::SimScalar::ZERO,
        timed_life: None,
        order: SpawnOrder::AttackTargetOrPoint,
    });
    ability.name = "Siege".to_owned();
    ability.effect = AbilityEffectSpec::SiegeModeToggle {
        cast_ticks: 0,
        sieged_weapon: Box::new(weapon),
    };
    Ok(ability)
}

/// A shipped structure re-identified as `slug` of `faction`, with no references.
fn plain_structure(
    slug: &str,
    id: u32,
    faction: &str,
) -> Result<StructureArchetypeDef, Box<dyn std::error::Error>> {
    let (_, structures) = shipped()?;
    let mut row = structures
        .into_iter()
        .find(|row| row.ground_weapon.is_none() && row.air_weapon.is_none())
        .ok_or("a shipped unarmed structure")?;
    row.slug = slug.to_owned();
    row.name = slug.to_owned();
    row.structure_type_id = id;
    row.faction = faction.to_owned();
    row.requires_structures.clear();
    row.trains_units.clear();
    row.rally = None;
    row.researches_upgrades.clear();
    row.abilities.clear();
    row.modes.clear();
    row.death_spawn = None;
    row.morphs.clear();
    row.autocasts.clear();
    row.warp_train = None;
    row.larva = None;
    row.transport = None;
    row.veo_prompts = BTreeMap::from([("Idle".to_owned(), format!("{slug} idle"))]);
    Ok(row)
}

/// The hall: one reference of every structure-side kind.
fn hall() -> Result<StructureArchetypeDef, Box<dyn std::error::Error>> {
    let mut row = plain_structure("src_hall", 100, "src")?;
    row.requires_structures = vec!["other_hall".to_owned()];
    row.trains_units = vec!["src_unit_a".to_owned(), "other_unit".to_owned()];
    row.rally = Some(RallySpec {
        max_waypoints: 1,
        slots: vec![RallySlotSpec {
            label: "Set Rally Point".to_owned(),
            used_by: RallyUsers::All,
            excludes: vec!["src_unit_a".to_owned()],
            on_resources: true,
            smart_on_ground: true,
        }],
    });
    row.researches_upgrades = vec!["src_up1".to_owned()];
    row.death_spawn = Some(ron::from_str(
        r#"(unit: "src_unit_c", count: 1, delay_ticks: 0, search_range: 0.0,
            disabled_while_constructing: true)"#,
    )?);
    let (units, _) = shipped()?;
    let mut morph = units
        .iter()
        .find_map(|row| row.capabilities.morphs.first())
        .ok_or("a shipped morph")?
        .clone();
    morph.into = "src_lair".to_owned();
    morph.via = None;
    morph.requires_structures = vec!["src_tumor".to_owned()];
    morph.requires_upgrades = Vec::new();
    row.morphs = vec![morph];
    row.warp_train = Some(ron::from_str::<WarpTrainDef>(
        r#"(network: "net", ticks: 1.0, fast_level: 1, fast_rate: 1.0, vital_start: 0.1,
            products: [(unit: "src_unit_b", charge_ticks: 1.0)])"#,
    )?);
    row.larva = Some(ron::from_str::<LarvaSpecDef>(
        r#"(larva: "src_unit_d", natural_cap: 3, period_ticks: 1.0, limit: 3, release_ticks: 1.0,
            spawn_centre: (0.0, 0.0), spawn_offsets: [(0, 1)], spawn_range: 1.0,
            spawn_slop: 0.5)"#,
    )?);
    row.transport = Some(ron::from_str(
        r#"(cargo_space: 8, max_cargo_count: 8, max_cargo_size: 8, load_range: 1.0,
            max_unload_range: 1.0, unload_period_ticks: 1, cargo_death: true,
            smart_load: true, load_all_radius: None,
            passenger_types: ["src_unit_a"], passenger_factions: [], passenger_attributes: [],
            targeted_unload: false, garrison: None,
                hold: None, load_period_ticks: 0, initial_unload_delay_ticks: 0)"#,
    )?);
    Ok(row)
}

/// Every reference and weapon name a walk reports, as `(field, value)`.
#[derive(Default)]
struct Census {
    seen: Vec<(&'static str, String)>,
}

impl ReferenceVisitor for Census {
    fn archetype(&mut self, field: &'static str, slug: &mut String) -> VisitResult {
        self.seen.push((field, slug.clone()));
        Ok(())
    }

    fn archetype_id(&mut self, field: &'static str, id: &mut UnitTypeId) -> VisitResult {
        self.seen.push((field, format!("#{}", id.0)));
        Ok(())
    }

    fn upgrade(&mut self, field: &'static str, slug: &mut String) -> VisitResult {
        self.seen.push((field, slug.clone()));
        Ok(())
    }

    fn weapon_class(&mut self, field: &'static str, slug: &mut String) -> VisitResult {
        self.seen.push((field, slug.clone()));
        Ok(())
    }

    fn weapon_class_id(&mut self, field: &'static str, id: &mut WeaponClassId) -> VisitResult {
        self.seen.push((field, format!("class #{}", id.0)));
        Ok(())
    }

    fn armor_class(&mut self, field: &'static str, slug: &mut String) -> VisitResult {
        self.seen.push((field, slug.clone()));
        Ok(())
    }

    fn faction(&mut self, field: &'static str, slug: &mut String) -> VisitResult {
        self.seen.push((field, slug.clone()));
        Ok(())
    }

    fn weapon_name(&mut self, name: &mut String) -> VisitResult {
        self.seen.push(("weapon.name", name.clone()));
        Ok(())
    }
}

/// The census of `row`.
fn census<R: References + Clone>(
    row: &R,
) -> Result<Vec<(&'static str, String)>, FactionDerivationError> {
    let mut census = Census::default();
    row.clone().walk(&mut census)?;
    Ok(census.seen)
}

/// The census with every `src` name replaced by its `dst` name and every resolved source ID by
/// its target ID: what the derived row's census must be.
fn derived_census(source: &[(&'static str, String)]) -> Vec<(&'static str, String)> {
    let ids = [
        ("#10", "#30"),
        ("#11", "#31"),
        ("#12", "#32"),
        ("#13", "#33"),
    ];
    source
        .iter()
        .map(|(field, value)| {
            let mut value = value.replacen("src_", "dst_", 1);
            if *field == "weapon.name" {
                value = if value == "Claw" { "Talon" } else { "Barb" }.to_owned();
            }
            if let Some((_, to)) = ids.iter().find(|(from, _)| *from == value) {
                value = (*to).to_owned();
            }
            if value == "class #0" {
                value = "class #1".to_owned();
            }
            if value == "src" {
                value = "dst".to_owned();
            }
            (*field, value)
        })
        .collect()
}

/// The `Debug` text of `row` with its identity, presentation and census values blanked: its
/// mechanical projection, equal for a source row and its derived twin.
fn projection<R: References + Clone + std::fmt::Debug>(
    row: &R,
    identity: &[&str],
) -> Result<String, FactionDerivationError> {
    let mut text = format!("{row:?}");
    let mut values: Vec<String> = census(row)?.into_iter().map(|(_, value)| value).collect();
    values.extend(identity.iter().map(|value| (*value).to_owned()));
    values.sort_by_key(|value| std::cmp::Reverse(value.len()));
    for value in values {
        text = text.replace(&format!("{value:?}"), "\"_\"");
    }
    Ok(text)
}

/// U-D1: a derived unit equals its source field for field, but for the patched identity
/// fields, its references point at target slugs, and references to `other` are unchanged.
#[test]
fn a_derived_unit_is_its_source_under_a_new_identity() -> TestResult {
    let mut fixture = Fixture::new()?;
    let source = fixture.unit("src_unit_a")?.clone();
    fixture.derive(DERIVATION)?;
    let derived = fixture.unit("dst_unit_a")?.clone();
    assert_eq!(census(&derived)?, derived_census(&census(&source)?));
    assert_eq!(
        (
            derived.unit_type_id,
            derived.faction.as_str(),
            derived.display_name.as_str()
        ),
        (30, "dst", "Dst A")
    );
    assert_eq!(
        (derived.lore.as_str(), derived.sc2_analogue.as_str()),
        ("la", "aa")
    );
    assert_eq!(
        derived
            .veo_prompts
            .get(&AnimState::Idle)
            .map(String::as_str),
        Some("dst a")
    );
    assert!(!derived.showcase_hero && derived.showcase_order.is_none());
    let mut projected_source = source.clone();
    projected_source.unit_type_id = 0;
    let mut projected_derived = derived.clone();
    projected_derived.unit_type_id = 0;
    projected_derived.showcase_hero = source.showcase_hero;
    projected_derived.showcase_order = source.showcase_order;
    let source_identity = [
        "src_unit_a",
        "src",
        source.display_name.as_str(),
        source.lore.as_str(),
    ];
    let source_identity = [
        &source_identity[..],
        &[source.sc2_analogue.as_str(), "src_unit_a idle"],
    ]
    .concat();
    // The siege weapon's resolved IDs are the only references `Debug` shows unquoted.
    let derived_text = projection(
        &projected_derived,
        &["dst_unit_a", "dst", "Dst A", "la", "aa", "dst a"],
    )?
    .replace("WeaponClassId(1)", "WeaponClassId(0)")
    .replace("UnitTypeId(33)", "UnitTypeId(13)");
    assert_eq!(
        derived_text,
        projection(&projected_source, &source_identity)?
    );
    Ok(())
}

/// The control-spell fields of plan `2026-12-08-control-spells` hold no reference: a channelled
/// ability's channel (a range slop and flags) and a unit's innate statuses (`statuses.ron` keys
/// shared by every faction) reach the twin unchanged, and the walk records neither.
#[test]
fn channels_and_innate_statuses_are_inherited_unchanged() -> TestResult {
    let (units, _) = shipped()?;
    let channelled = units
        .iter()
        .flat_map(|row| &row.abilities)
        .find(|ability| ability.channel.is_some())
        .ok_or("a shipped channelled ability")?
        .clone();
    let innate = units
        .iter()
        .find_map(|row| row.capabilities.innate_statuses.first())
        .ok_or("a shipped innate status")?
        .clone();
    let mut fixture = Fixture::new()?;
    let source = fixture
        .units
        .iter_mut()
        .find(|row| row.slug == "src_unit_a")
        .ok_or("no unit src_unit_a")?;
    let census_before = census(source)?;
    source.abilities.push(channelled.clone());
    source.capabilities.innate_statuses = vec![innate.clone()];
    assert_eq!(census(source)?, census_before);
    fixture.derive(DERIVATION)?;
    let derived = fixture.unit("dst_unit_a")?;
    let ability = derived
        .abilities
        .iter()
        .find(|ability| ability.name == channelled.name)
        .ok_or("the twin's channelled ability")?;
    assert_eq!(ability.channel, channelled.channel);
    assert_eq!(ability.effect, channelled.effect);
    assert_eq!(derived.capabilities.innate_statuses, vec![innate]);
    Ok(())
}

/// U-D2: every nested reference kind is remapped, the resolved IDs of a siege weapon included,
/// and every third-faction reference is kept.
#[test]
fn every_reference_kind_is_remapped() -> TestResult {
    let mut fixture = Fixture::new()?;
    fixture.derive(DERIVATION)?;
    let unit = census(fixture.unit("dst_unit_a")?)?;
    let hall = census(fixture.structure("dst_hall")?)?;
    let upgrade = census(
        fixture
            .upgrades
            .iter()
            .find(|row| row.slug == "dst_up1")
            .ok_or("dst_up1")?,
    )?;
    let fields: BTreeSet<&str> = unit
        .iter()
        .chain(&hall)
        .chain(&upgrade)
        .map(|(f, _)| *f)
        .collect();
    for kind in [
        "morphs.into",
        "morphs.via",
        "morphs.requires_structures",
        "morphs.requires_upgrades",
        "requires_structures",
        "trains_units",
        "researches_upgrades",
        "armor_class",
        "weapon.weapon_class",
        "weapon.impact_spawn.unit",
        "creep_generation.requires_any_structure",
        "larva.larva",
        "death_spawn.unit",
        "researched_at",
        "effects.target_slug",
        "effects.weapon_class",
        "effects.armor_class",
        "transport.passenger_types",
        "transport.passenger_factions",
        "hangar.member",
        "abilities.effect.structure",
        "autocasts.source",
        "rally.slots.excludes",
        "warp_train.products.unit",
    ] {
        assert!(fields.contains(kind), "no {kind} reference in the fixture");
    }
    for (field, value) in unit.iter().chain(&hall).chain(&upgrade) {
        assert!(!value.starts_with("src_"), "{field} still names {value}");
    }
    let kept: BTreeSet<&str> = unit
        .iter()
        .chain(&hall)
        .chain(&upgrade)
        .map(|(_, value)| value.as_str())
        .filter(|value| value.starts_with("other_"))
        .collect();
    assert_eq!(
        kept,
        BTreeSet::from(["other_hall", "other_unit", "other_up"])
    );
    let factions: Vec<&str> = unit
        .iter()
        .filter(|(field, _)| *field == "transport.passenger_factions")
        .map(|(_, value)| value.as_str())
        .collect();
    assert_eq!(
        factions,
        ["dst", "other"],
        "the source faction maps, another is kept"
    );
    assert!(unit.contains(&("weapon.impact_spawn.unit", "#33".to_owned())));
    assert!(unit.contains(&("weapon.weapon_class", "class #1".to_owned())));
    Ok(())
}

/// U-D4: classes are remapped, and a class of another faction is kept.
#[test]
fn classes_are_remapped_and_other_factions_classes_kept() -> TestResult {
    let mut fixture = Fixture::new()?;
    fixture.derive(DERIVATION)?;
    let unit = fixture.unit("dst_unit_a")?;
    assert_eq!(unit.armor_class.as_deref(), Some("dst_a"));
    let weapon = unit.ground_weapon.as_ref().ok_or("weapon")?;
    assert_eq!(weapon.weapon_class.as_deref(), Some("dst_w"));
    let up2 = fixture
        .upgrades
        .iter()
        .find(|row| row.slug == "dst_up2")
        .ok_or("dst_up2")?;
    assert!(matches!(
        up2.effects.as_slice(),
        [UpgradeEffectDef::WeaponDamageLevel { weapon_class, .. }] if weapon_class == "other_w"
    ));
    let other = fixture.unit("other_unit")?;
    assert_eq!(other.armor_class.as_deref(), Some("other_a"));
    Ok(())
}

/// U-D6: derived rows follow the authored rows in ascending ID order, the authored rows are
/// unchanged, and an empty derivation list changes nothing.
#[test]
fn derived_rows_follow_the_authored_rows_in_id_order() -> TestResult {
    let mut fixture = Fixture::new()?;
    let before = format!(
        "{:?}{:?}{:?}",
        fixture.units, fixture.structures, fixture.upgrades
    );
    fixture.derive("(format_version: 1, derivations: [])")?;
    let after = format!(
        "{:?}{:?}{:?}",
        fixture.units, fixture.structures, fixture.upgrades
    );
    assert_eq!(before, after);
    let authored = (
        fixture.units.len(),
        fixture.structures.len(),
        fixture.upgrades.len(),
    );
    let authored_text = format!(
        "{:?}{:?}{:?}",
        fixture.units, fixture.structures, fixture.upgrades
    );
    fixture.derive(DERIVATION)?;
    let ids: Vec<u16> = fixture.units[authored.0..]
        .iter()
        .map(|r| r.unit_type_id)
        .collect();
    assert_eq!(ids, [30, 31, 32, 33]);
    let ids: Vec<u32> = fixture.structures[authored.1..]
        .iter()
        .map(|r| r.structure_type_id)
        .collect();
    assert_eq!(ids, [130, 131, 132]);
    let ids: Vec<u32> = fixture.upgrades[authored.2..]
        .iter()
        .map(|r| r.upgrade_id)
        .collect();
    assert_eq!(ids, [4, 5]);
    let kept = format!(
        "{:?}{:?}{:?}",
        &fixture.units[..authored.0],
        &fixture.structures[..authored.1],
        &fixture.upgrades[..authored.2]
    );
    assert_eq!(kept, authored_text);
    Ok(())
}

/// The derivation error of `text` on the fixture.
fn refusal(text: &str) -> Result<FactionDerivationError, Box<dyn std::error::Error>> {
    match Fixture::new()?.derive(text) {
        Err(SimCoreError::FactionDerivation(error)) => Ok(*error),
        other => Err(format!("expected a derivation error, got {other:?}").into()),
    }
}

/// [`DERIVATION`] with `from` replaced by `to`, which must occur.
fn edited(from: &str, to: &str) -> Result<String, String> {
    if !DERIVATION.contains(from) {
        return Err(format!("the derivation has no {from:?}"));
    }
    Ok(DERIVATION.replacen(from, to, 1))
}

/// U-D3: an unknown format version.
#[test]
fn a_new_format_version_is_refused() -> TestResult {
    let error = refusal(&edited("format_version: 1", "format_version: 2")?)?;
    assert_eq!(
        error,
        FactionDerivationError::FormatVersion {
            found: 2,
            expected: 1
        }
    );
    Ok(())
}

/// U-D3: an undeclared faction.
#[test]
fn an_unknown_faction_is_refused() -> TestResult {
    let error = refusal(&edited("faction: \"dst\"", "faction: \"nobody\"")?)?;
    assert_eq!(
        error,
        FactionDerivationError::UnknownFaction {
            faction: "nobody".to_owned()
        }
    );
    Ok(())
}

/// U-D3: a faction derived from itself.
#[test]
fn a_faction_derived_from_itself_is_refused() -> TestResult {
    let error = refusal(&edited(
        "from: \"src\",\n        weapon",
        "from: \"dst\",\n        weapon",
    )?)?;
    assert_eq!(
        error,
        FactionDerivationError::DerivedFromItself {
            faction: "dst".to_owned()
        }
    );
    Ok(())
}

/// U-D3: a faction derived twice, and a derived faction used as a source.
#[test]
fn a_faction_derived_twice_or_from_a_derived_source_is_refused() -> TestResult {
    let twice = r#"(format_version: 1, derivations: [
        (faction: "dst", from: "src", weapon_classes: {}, armor_classes: {}, units: [], structures: [], upgrades: []),
        (faction: "dst", from: "other", weapon_classes: {}, armor_classes: {}, units: [], structures: [], upgrades: []),
    ])"#;
    assert_eq!(
        refusal(twice)?,
        FactionDerivationError::DerivedTwice {
            faction: "dst".to_owned()
        }
    );
    let chained = r#"(format_version: 1, derivations: [
        (faction: "dst", from: "src", weapon_classes: {}, armor_classes: {}, units: [], structures: [], upgrades: []),
        (faction: "other", from: "dst", weapon_classes: {}, armor_classes: {}, units: [], structures: [], upgrades: []),
    ])"#;
    assert_eq!(
        refusal(chained)?,
        FactionDerivationError::SourceIsDerived {
            faction: "dst".to_owned()
        }
    );
    Ok(())
}

/// U-D3: a target faction with authored rows.
#[test]
fn a_target_with_authored_rows_is_refused() -> TestResult {
    let text = r#"(format_version: 1, derivations: [
        (faction: "other", from: "src", weapon_classes: {}, armor_classes: {}, units: [], structures: [], upgrades: []),
    ])"#;
    assert_eq!(
        refusal(text)?,
        FactionDerivationError::TargetHasAuthoredRows {
            faction: "other".to_owned(),
            slug: "other_unit".to_owned(),
        }
    );
    Ok(())
}

/// U-D3: a source row without an entry.
#[test]
fn an_unmapped_source_row_is_refused() -> TestResult {
    let error = refusal(&edited(
        r#"(from: "src_up2", slug: "dst_up2", upgrade_id: 5, display_name: "Dst Two"),"#,
        "",
    )?)?;
    assert_eq!(
        error,
        FactionDerivationError::UnmappedSourceRow {
            source_faction: "src".to_owned(),
            slug: "src_up2".to_owned(),
        }
    );
    Ok(())
}

/// U-D3: an entry naming no source row, a structure named as a unit, and a source mapped twice.
#[test]
fn an_unknown_or_repeated_source_row_is_refused() -> TestResult {
    let error = refusal(&edited("from: \"src_unit_d\"", "from: \"src_hall\"")?)?;
    assert_eq!(
        error,
        FactionDerivationError::UnknownSourceRow {
            slug: "dst_unit_d".to_owned(),
            from: "src_hall".to_owned(),
            kind: "unit",
        }
    );
    let error = refusal(&edited("from: \"src_unit_d\"", "from: \"src_unit_c\"")?)?;
    assert_eq!(
        error,
        FactionDerivationError::SourceMappedTwice {
            from: "src_unit_c".to_owned()
        }
    );
    Ok(())
}

/// U-D3: a target slug or ID already used, by an authored row or another entry.
#[test]
fn a_used_target_slug_or_id_is_refused() -> TestResult {
    let error = refusal(&edited("slug: \"dst_unit_d\"", "slug: \"Other_Unit\"")?)?;
    assert_eq!(
        error,
        FactionDerivationError::DuplicateTargetSlug {
            slug: "Other_Unit".to_owned()
        }
    );
    let error = refusal(&edited("unit_type_id: 33", "unit_type_id: 32")?)?;
    assert_eq!(
        error,
        FactionDerivationError::DuplicateTargetId {
            kind: "unit or structure",
            id: 32
        }
    );
    let error = refusal(&edited("structure_type_id: 132", "structure_type_id: 20")?)?;
    assert_eq!(
        error,
        FactionDerivationError::DuplicateTargetId {
            kind: "unit or structure",
            id: 20
        }
    );
    let error = refusal(&edited("upgrade_id: 5", "upgrade_id: 3")?)?;
    assert_eq!(
        error,
        FactionDerivationError::DuplicateTargetId {
            kind: "upgrade",
            id: 3
        }
    );
    Ok(())
}

/// U-D3: an unmapped source class, and classes of the wrong faction on either side.
#[test]
fn class_maps_must_be_total_and_faction_true() -> TestResult {
    let error = refusal(&edited(
        r#"armor_classes: {"src_a": "dst_a"}"#,
        "armor_classes: {}",
    )?)?;
    assert_eq!(
        error,
        FactionDerivationError::UnmappedClass {
            class: "src_a".to_owned()
        }
    );
    let error = refusal(&edited(r#"{"src_w": "dst_w"}"#, r#"{"src_w": "other_w"}"#)?)?;
    assert_eq!(
        error,
        FactionDerivationError::ClassOfWrongFaction {
            class: "other_w".to_owned(),
            faction: "dst".to_owned(),
        }
    );
    let error = refusal(&edited(r#"{"src_a": "dst_a"}"#, r#"{"other_a": "dst_a"}"#)?)?;
    assert_eq!(
        error,
        FactionDerivationError::ClassOfWrongFaction {
            class: "other_a".to_owned(),
            faction: "src".to_owned(),
        }
    );
    Ok(())
}

/// U-D5: a translation of no source weapon name, and a weapon name left untranslated.
#[test]
fn weapon_names_must_be_known_and_total() -> TestResult {
    let error = refusal(&edited(
        r#"sc2_analogue: "ad", weapon_names: {"Claw": "Talon"}"#,
        r#"sc2_analogue: "ad", weapon_names: {"Claw": "Talon", "Bite": "Fang"}"#,
    )?)?;
    assert_eq!(
        error,
        FactionDerivationError::UnknownDisplayText {
            row: "dst_unit_d".to_owned(),
            text: "Bite".to_owned(),
        }
    );
    let error = refusal(&edited(
        r#"{"Claw": "Talon", "Spike": "Barb"}"#,
        r#"{"Claw": "Talon"}"#,
    )?)?;
    assert_eq!(
        error,
        FactionDerivationError::UntranslatedDisplayText {
            row: "dst_unit_a".to_owned(),
            text: "Spike".to_owned(),
        }
    );
    Ok(())
}

/// U-D3: prompts for other states than the source's.
#[test]
fn prompts_must_cover_the_sources_states() -> TestResult {
    let error = refusal(&edited(
        r#"{Idle: "dst c"}"#,
        r#"{Idle: "dst c", Walk: "w"}"#,
    )?)?;
    assert_eq!(
        error,
        FactionDerivationError::PromptStatesDiffer {
            row: "dst_unit_c".to_owned()
        }
    );
    let error = refusal(&edited(r#"{"Idle": "dst lair"}"#, "{}")?)?;
    assert_eq!(
        error,
        FactionDerivationError::PromptStatesDiffer {
            row: "dst_lair".to_owned()
        }
    );
    Ok(())
}

/// U-D3: the leftover check refuses a source reference that survived remapping (here, a
/// source row walked without remapping).
#[test]
fn a_surviving_source_reference_is_refused() -> TestResult {
    let fixture = Fixture::new()?;
    let file = parse(DERIVATION)?;
    let rows = RawRows {
        units: &mut fixture.units.clone(),
        structures: &mut fixture.structures.clone(),
        upgrades: &mut fixture.upgrades.clone(),
    };
    let derivation = file.derivations.first().ok_or("one derivation")?;
    let map = DerivationMap::build(derivation, &fixture.factions, &rows)?;
    let mut row = fixture.unit("src_unit_a")?.clone();
    let error = row.walk(&mut LeftoverCheck {
        map: &map,
        row: "dst_unit_a",
    });
    assert_eq!(
        error,
        Err(FactionDerivationError::UnresolvedReference {
            row: "dst_unit_a".to_owned(),
            field: "weapon.weapon_class",
            slug: "src_w".to_owned(),
        })
    );
    Ok(())
}

/// The shipped derivation file parses, and applying it to the shipped rows succeeds.
#[test]
fn the_shipped_derivation_file_applies() -> TestResult {
    let file = parse(include_str!(
        "../../../../../assets/catalog/faction_derivations.ron"
    ))?;
    let (mut units, mut structures) = shipped()?;
    let mut upgrades =
        UpgradeCatalog::parse_file(include_str!("../../../../../assets/catalog/upgrades.ron"))?
            .upgrades;
    let factions = crate::test_support::shipped_factions();
    apply(
        &file,
        &factions,
        &mut RawRows {
            units: &mut units,
            structures: &mut structures,
            upgrades: &mut upgrades,
        },
    )?;
    Ok(())
}
