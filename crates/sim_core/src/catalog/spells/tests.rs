//! Unit tests of the spell catalog: one per [`CatalogError`] variant of plan D-15 and D-17, on
//! minimal scratch RON, plus deterministic flattening and the facts of the four planned trees.

#![allow(clippy::expect_used, clippy::too_many_lines)]

use super::*;
use crate::test_support::shipped_catalogs;
use sim_types::{AbilityEffectSpec, AbilityTargetKind, OriginPlacement};

/// The flattened catalog of `statuses` and `effects` (bodies of the two lists).
fn load(statuses: &str, effects: &str) -> Result<SpellCatalog, SimCoreError> {
    SpellCatalog::from_ron_strs(
        &format!("(statuses: [{statuses}])"),
        &format!("(effects: [{effects}])"),
    )
}

fn error(statuses: &str, effects: &str) -> CatalogError {
    match load(statuses, effects) {
        Err(SimCoreError::SpellCatalog(error)) => Some(error),
        _ => None,
    }
    .expect("invariant: the scratch catalog breaks a spell catalog rule")
}

const DOT: &str = r#"(name: "dot", duration_ticks: 11.9, period_ticks: Some(10.2),
    initial_effect: Some("hit"), periodic_effect: Some("hit"))"#;
const HIT: &str = r#"(name: "hit", node: Damage((amount: 10.0)))"#;

/// A chain of `depth` sets ending in a damage node, rooted at `name`.
fn chain(name: &str, depth: usize) -> String {
    let mut node = "Damage((amount: 1.0))".to_owned();
    for _ in 1..depth {
        node = format!("Set((children: [{node}]))");
    }
    format!(r#"(name: "{name}", node: {node})"#)
}

#[test]
fn the_shipped_files_load_with_the_four_spells() {
    let catalogs = shipped_catalogs();
    let spells = catalogs.units.spells();
    let root = spells
        .effect_id("psionic_storm")
        .expect("invariant: the shipped storm tree");
    let facts = spells.facts(root).expect("invariant: facts of every node");
    assert_eq!(facts.area_radius, Some(SimScalar::from_num(1.5)));
    assert_eq!(facts.targeting_radius, Some(SimScalar::from_num(1.5)));
    // Persistent, search, apply status, then the status's initial damage (plan D-17).
    assert_eq!(facts.sync_depth, 4);
    let abduct = spells
        .effect_id("abduct")
        .and_then(|root| spells.facts(root))
        .expect("invariant: the shipped Abduct tree");
    assert!(abduct.needs_origin, "Abduct lands at its origin (plan D-6)");
    assert_eq!(abduct.targeting_radius, None);
    let fungal = spells
        .effect_id("fungal_growth")
        .and_then(|root| spells.facts(root))
        .expect("invariant: the shipped Fungal Growth tree");
    // The ring shows the impact's search; a missile's impact is no area (plan D-19).
    assert_eq!(fungal.targeting_radius, Some(SimScalar::from_num(2.25)));
    assert_eq!(fungal.area_radius, None);
    assert!(!fungal.needs_origin);
    let cloud = spells
        .effect_id("blinding_cloud")
        .and_then(|root| spells.facts(root))
        .expect("invariant: the shipped Blinding Cloud tree");
    assert_eq!(cloud.area_radius, Some(SimScalar::from_num(2)));
    assert_eq!(cloud.targeting_radius, Some(SimScalar::from_num(2)));
    assert!(!cloud.needs_origin);
    let shroud = spells
        .effect_id("microbial_shroud")
        .and_then(|root| spells.facts(root))
        .expect("invariant: the shipped Microbial Shroud tree");
    assert_eq!(shroud.area_radius, Some(SimScalar::from_num(3.5)));
    assert_eq!(shroud.targeting_radius, Some(SimScalar::from_num(3.5)));
    assert!(!shroud.needs_origin);
    let aura = spells
        .effect_id("guardian_shield")
        .and_then(|root| spells.facts(root))
        .expect("invariant: the shipped Guardian Shield tree");
    assert_eq!(
        aura.area_radius,
        Some(SimScalar::from_num(4.5)),
        "an aura on a unit is an area too"
    );
    assert!(!aura.reaches_tether);
    assert_eq!(
        spells.status_count(),
        22,
        "psionic_storm, abducted, abduct_mark, fungal_growth, fungal_growth_slow, \
         blinding_cloud, blinding_cloud_structure, concussive_shells_slow, \
         shadow_stride_attack_delay, lunge, graviton_lift, graviton_beam, graviton_caster, \
         neural_parasite, frenzy, microbial_shroud, the Fold Jump's fold_charge, fold_out, \
         fold_transit and fold_in, guardian_shield and time_surge"
    );
}

#[test]
fn unknown_effect_and_status_keys_are_named_with_their_referrer() {
    assert_eq!(
        error(
            "",
            r#"(name: "a", node: Set((children: [Use("missing")])))"#
        ),
        CatalogError::UnknownEffect {
            name: "missing".into(),
            referenced_by: "a".into()
        }
    );
    assert_eq!(
        error("", r#"(name: "a", node: ApplyStatus((status: "nope")))"#),
        CatalogError::UnknownStatus {
            name: "nope".into(),
            referenced_by: "a".into()
        }
    );
    assert_eq!(
        error(
            "",
            r#"(name: "a", node: Search((radius: 1.0, filter: (without_statuses: ["nope"]),
                child: Damage((amount: 1.0)))))"#
        ),
        CatalogError::UnknownStatus {
            name: "nope".into(),
            referenced_by: "a".into()
        }
    );
    assert_eq!(
        error(
            r#"(name: "s", duration_ticks: 5.0, initial_effect: Some("gone"))"#,
            ""
        ),
        CatalogError::UnknownEffect {
            name: "gone".into(),
            referenced_by: "s".into()
        }
    );
    assert_eq!(
        error("", r#"(name: "alias", node: Use("gone"))"#),
        CatalogError::UnknownEffect {
            name: "gone".into(),
            referenced_by: "alias".into()
        }
    );
}

#[test]
fn duplicate_names_are_refused() {
    assert_eq!(
        error("", &format!("{HIT}, {HIT}")),
        CatalogError::DuplicateEffect { name: "hit".into() }
    );
    let status = r#"(name: "s", duration_ticks: 1.0)"#;
    assert_eq!(
        error(&format!("{status}, {status}"), ""),
        CatalogError::DuplicateStatus { name: "s".into() }
    );
}

#[test]
fn cycles_through_use_aliases_and_statuses_are_refused() {
    let through_use = error(
        "",
        r#"(name: "a", node: Set((children: [Use("b")]))),
           (name: "b", node: Set((children: [Use("a")])))"#,
    );
    assert!(
        matches!(&through_use, CatalogError::EffectCycle { path } if path.first() == path.last()),
        "{through_use:?}"
    );
    let aliases = error(
        "",
        r#"(name: "a", node: Use("b")), (name: "b", node: Use("a"))"#,
    );
    assert!(
        matches!(aliases, CatalogError::EffectCycle { .. }),
        "{aliases:?}"
    );
    let through_status = error(
        r#"(name: "s", duration_ticks: 5.0, period_ticks: Some(2.0), periodic_effect: Some("again"))"#,
        r#"(name: "again", node: ApplyStatus((status: "s")))"#,
    );
    assert_eq!(
        through_status,
        CatalogError::EffectCycle {
            path: vec!["again".into(), "again".into()]
        }
    );
}

#[test]
fn depth_nine_is_refused_and_eight_accepted() {
    load("", &chain("deep", MAX_EFFECT_DEPTH)).expect("invariant: depth 8 is allowed");
    assert_eq!(
        error("", &chain("deep", MAX_EFFECT_DEPTH + 1)),
        CatalogError::EffectTreeTooDeep {
            root: "deep".into(),
            depth: MAX_EFFECT_DEPTH + 1
        }
    );
}

#[test]
fn a_status_initial_effect_counts_toward_depth_and_a_periodic_one_does_not() {
    let status_initial = r#"(name: "s", duration_ticks: 5.0, initial_effect: Some("deep"))"#;
    let tree = format!(
        r#"{}, (name: "root", node: Set((children: [ApplyStatus((status: "s"))])))"#,
        chain("deep", MAX_EFFECT_DEPTH - 1)
    );
    assert_eq!(
        error(status_initial, &tree),
        CatalogError::EffectTreeTooDeep {
            root: "root".into(),
            depth: MAX_EFFECT_DEPTH + 1
        }
    );
    let status_periodic = r#"(name: "s", duration_ticks: 5.0, period_ticks: Some(1.0), periodic_effect: Some("deep"))"#;
    load(status_periodic, &tree).expect("invariant: a periodic effect starts its own walk");
}

#[test]
fn set_width_is_bounded() {
    assert_eq!(
        error("", r#"(name: "a", node: Set((children: [])))"#),
        CatalogError::EmptySet { effect: "a".into() }
    );
    let nine = ["Damage((amount: 1.0))"; MAX_SET_CHILDREN + 1].join(", ");
    assert_eq!(
        error(
            "",
            &format!(r#"(name: "a", node: Set((children: [{nine}])))"#)
        ),
        CatalogError::SetTooWide {
            effect: "a".into(),
            len: MAX_SET_CHILDREN + 1
        }
    );
}

#[test]
fn a_root_reaching_sixty_five_nodes_is_too_large() {
    // Eight sets of eight leaves under one set: 1 + 8 + 64 = 73 distinct nodes.
    let leaves = ["Damage((amount: 1.0))"; 8].join(", ");
    let sets = vec![format!("Set((children: [{leaves}]))"); 8].join(", ");
    let tree = format!(r#"(name: "big", node: Set((children: [{sets}])))"#);
    assert_eq!(
        error("", &tree),
        CatalogError::EffectTreeTooLarge {
            root: "big".into(),
            nodes: 73
        }
    );
}

#[test]
fn the_arena_is_bounded() {
    // 4097 named single nodes exceed the arena.
    let effects: Vec<String> = (0..=MAX_EFFECT_NODES)
        .map(|i| format!(r#"(name: "n{i:05}", node: Damage((amount: 1.0)))"#))
        .collect();
    assert_eq!(
        error("", &effects.join(", ")),
        CatalogError::TooManyEffectNodes
    );
}

#[test]
fn a_search_under_a_search_is_nested() {
    let tree = r#"(name: "outer", node: Search((radius: 1.0,
        child: Set((children: [Search((radius: 1.0, child: Damage((amount: 1.0))))])))))"#;
    assert_eq!(
        error("", tree),
        CatalogError::NestedSearch {
            outer: "outer".into(),
            inner: "outer/2".into()
        }
    );
    // A search behind a missile's impact starts a new walk and is allowed.
    load(
        "",
        r#"(name: "ok", node: Search((radius: 1.0, child: LaunchMissile((to: TargetUnit,
            speed: Some(1.0), impact: Search((radius: 1.0, child: Damage((amount: 1.0)))))))))"#,
    )
    .expect("invariant: a missile impact is its own walk");
}

#[test]
fn value_bounds_are_typed() {
    let search = |radius: &str, count: &str| {
        format!(
            r#"(name: "s", node: Search((radius: {radius}, max_count: {count},
                child: Damage((amount: 1.0)))))"#
        )
    };
    for (radius, count) in [
        ("0.0", "None"),
        ("16.5", "None"),
        ("1.0", "Some(0)"),
        ("1.0", "Some(257)"),
    ] {
        assert!(matches!(
            error("", &search(radius, count)),
            CatalogError::InvalidSearch { .. }
        ));
    }
    load("", &search("16.0", "Some(256)")).expect("invariant: bounds are inclusive");
    let persistent = |period: &str, count: u16| {
        format!(
            r#"(name: "p", node: Persistent((anchor: TargetPoint, periodic: Some(Damage((amount: 1.0))),
                period_ticks: {period}, count: {count}, require: None)))"#
        )
    };
    for (period, count) in [("0.5", 3), ("2.0", 0), ("2.0", 1025)] {
        assert!(
            matches!(
                error("", &persistent(period, count)),
                CatalogError::InvalidPeriod { .. }
            ),
            "{period} {count}"
        );
    }
    assert_eq!(
        error(
            "",
            r#"(name: "p", node: Persistent((anchor: TargetPoint)))"#
        ),
        CatalogError::EmptyPersistent { effect: "p".into() }
    );
    assert!(matches!(
        error(
            r#"(name: "s", duration_ticks: 5.0, period_ticks: Some(0.9), periodic_effect: Some("hit"))"#,
            HIT
        ),
        CatalogError::InvalidPeriod { .. }
    ));
    assert!(matches!(
        error(
            r#"(name: "s", duration_ticks: 5.0, period_ticks: Some(2.0))"#,
            ""
        ),
        CatalogError::InvalidPeriod { .. }
    ));
    for speed in ["0.009", "16.5"] {
        assert_eq!(
            error(
                "",
                &format!(
                    r#"(name: "m", node: LaunchMissile((to: TargetPoint, speed: Some({speed}),
                    impact: Search((radius: 1.0, child: Damage((amount: 1.0)))))))"#
                )
            ),
            CatalogError::InvalidMissileSpeed { effect: "m".into() }
        );
    }
    for flight in [0, 251] {
        assert_eq!(
            error(
                "",
                &format!(r#"(name: "d", node: Displace((flight_ticks: {flight})))"#)
            ),
            CatalogError::InvalidDisplacement { effect: "d".into() }
        );
    }
    assert_eq!(
        error("", r#"(name: "d", node: Damage((amount: -1.0)))"#),
        CatalogError::NegativeDamage { effect: "d".into() }
    );
    assert_eq!(
        error(
            "",
            r#"(name: "d", node: Damage((amount: 1.0, attribute_bonus: [(Armored, -2.0)])))"#
        ),
        CatalogError::NegativeDamage { effect: "d".into() }
    );
    for vitals in ["()", "(life: Some((change_fraction: 1.5)))"] {
        assert!(matches!(
            error("", &format!(r#"(name: "v", node: ModifyVitals({vitals}))"#)),
            CatalogError::InvalidVitalChange { .. }
        ));
    }
    for status in [
        r#"(name: "s", duration_ticks: 0.0)"#,
        r#"(name: "s", duration_ticks: 1.0, move_speed_factor: -0.5)"#,
        r#"(name: "s", duration_ticks: 1.0, range_floor: -1.0)"#,
        r#"(name: "s", duration_ticks: 1.0, air_weapon_damage_factor: -0.5)"#,
    ] {
        assert!(matches!(
            error(status, ""),
            CatalogError::InvalidStatus { .. }
        ));
    }
}

#[test]
fn a_unit_node_reached_with_a_point_is_a_mismatch() {
    // A point-anchored persistent hands a point to its damage child.
    let tree = r#"(name: "p", node: Persistent((anchor: TargetPoint,
        initial: Some(Damage((amount: 1.0))))))"#;
    let catalog = load("", tree).expect("invariant: valid until an ability roots it");
    let root = catalog.effect_id("p").expect("invariant: named");
    assert_eq!(
        catalog.check_ability_root(root, false, false, "caster/Spell"),
        Err(CatalogError::EffectTargetMismatch {
            effect: "p/1".into(),
            reached_from: "p".into()
        })
    );
    // A missile to a point gives its impact a point.
    let missile = r#"(name: "m", node: LaunchMissile((to: TargetPoint, speed: Some(1.0),
        impact: Damage((amount: 1.0)))))"#;
    let catalog = load("", missile).expect("invariant: valid until rooted");
    let root = catalog.effect_id("m").expect("invariant: named");
    assert!(matches!(
        catalog.check_ability_root(root, true, false, "caster/Spell"),
        Err(CatalogError::EffectTargetMismatch { .. })
    ));
    // The ability itself is the source of a point at the root.
    let hit = load("", HIT).expect("invariant: valid");
    assert_eq!(
        hit.check_ability_root(EffectId(0), false, false, "caster/Spell"),
        Err(CatalogError::EffectTargetMismatch {
            effect: "hit".into(),
            reached_from: "caster/Spell".into()
        })
    );
    // A status's effects always run on a unit; a point-only node there is fine, and a status
    // effect that needs a unit passes.
    load(DOT, HIT).expect("invariant: status effects run on the bearer");
}

#[test]
fn a_displacement_needs_an_origin_placing_ability() {
    let tree = r#"(name: "pull", node: Displace((flight_ticks: 18)))"#;
    let catalog = load("", tree).expect("invariant: valid");
    let root = catalog.effect_id("pull").expect("invariant: named");
    assert_eq!(
        catalog.check_ability_root(root, true, false, "viper/Abduct"),
        Err(CatalogError::DisplaceWithoutOrigin {
            effect: "pull".into(),
            ability: "viper/Abduct".into()
        })
    );
    catalog
        .check_ability_root(root, true, true, "viper/Abduct")
        .expect("invariant: with an origin the tree is valid");
    // Through a status's periodic effect.
    let via_status = load(
        r#"(name: "s", duration_ticks: 5.0, period_ticks: Some(1.0), periodic_effect: Some("pull"))"#,
        &format!(r#"{tree}, (name: "apply", node: ApplyStatus((status: "s")))"#),
    )
    .expect("invariant: valid");
    let apply = via_status.effect_id("apply").expect("invariant: named");
    assert!(matches!(
        via_status.check_ability_root(apply, true, false, "x/y"),
        Err(CatalogError::DisplaceWithoutOrigin { .. })
    ));
}

#[test]
fn an_effect_ability_must_target_a_point_or_a_unit() {
    let mut units = shipped_catalogs().units;
    // The shipped spells' casters name shipped effects, and the shipped barrier a shipped
    // status, that the scratch tables lack.
    let ids: Vec<_> = units.archetypes().map(|a| a.unit_type_id).collect();
    for id in ids {
        let archetype = units.get_mut(id).expect("invariant: listed");
        if let Some(barrier) = archetype.capabilities.barrier.as_mut() {
            barrier.disabled_by_statuses.clear();
        }
        archetype.capabilities.innate_statuses.clear();
        archetype.abilities.retain(|ability| {
            !matches!(
                ability.effect,
                AbilityEffectSpec::Effect(_)
                    | AbilityEffectSpec::BlinkTeleport {
                        after_effect: Some(_),
                        ..
                    }
            )
        });
    }
    let spells = load("", HIT).expect("invariant: valid");
    let id = units
        .archetypes()
        .find(|a| !a.abilities.is_empty())
        .map(|a| a.unit_type_id)
        .expect("invariant: the shipped catalog has an ability");
    let archetype = units.get_mut(id).expect("invariant: listed");
    let slug = archetype.slug.clone();
    let ability = &mut archetype.abilities[0];
    let name = ability.name.clone();
    ability.effect = AbilityEffectSpec::Effect("hit".into());
    ability.target_kind = AbilityTargetKind::ToggleMode;
    ability.leave_name = None;
    assert_eq!(
        units.set_spell_catalog(spells.clone()),
        Err(SimCoreError::SpellCatalog(
            CatalogError::EffectAbilityNeedsTarget {
                ability: format!("{slug}/{name}")
            }
        ))
    );
    let ability = &mut units.get_mut(id).expect("listed").abilities[0];
    ability.target_kind = AbilityTargetKind::TargetEntity;
    units
        .set_spell_catalog(spells.clone())
        .expect("invariant: a unit-targeted damage root is valid");
    let ability = &mut units.get_mut(id).expect("listed").abilities[0];
    ability.effect = AbilityEffectSpec::Effect("absent".into());
    assert!(matches!(
        units.set_spell_catalog(spells.clone()),
        Err(SimCoreError::SpellCatalog(
            CatalogError::UnknownEffect { .. }
        ))
    ));
    let ability = &mut units.get_mut(id).expect("listed").abilities[0];
    ability.effect = AbilityEffectSpec::Effect("hit".into());
    ability.target_filter = Some(sim_types::TargetFilter {
        without_statuses: vec!["absent".into()],
        ..sim_types::TargetFilter::default()
    });
    ability.origin = Some(OriginPlacement {
        forward_offset: SimScalar::ZERO,
        search_range: SimScalar::ONE,
    });
    assert!(matches!(
        units.set_spell_catalog(spells),
        Err(SimCoreError::SpellCatalog(
            CatalogError::UnknownStatus { .. }
        ))
    ));
}

/// The four planned spells of plan §5.2, as scratch data.
const PLAN_STATUSES: &str = r#"
    (name: "psionic_storm", duration_ticks: 11.901786, period_ticks: Some(10.196429),
        initial_effect: Some("psionic_storm_damage_initial"), periodic_effect: Some("psionic_storm_damage")),
    (name: "abducted", duration_ticks: 35.714286, stun: true, reveal: true,
        suppress_collision: true, suppress_boarding: true),
    (name: "fungal_growth", duration_ticks: 71.428571, period_ticks: Some(4.464286),
        periodic_effect: Some("fungal_growth_damage"), reveal: true),
    (name: "fungal_growth_slow", duration_ticks: 71.428571, move_speed_factor: 0.25,
        suppress_boarding: true, suppress_blink: true),
    (name: "blinding_cloud", duration_ticks: 11.160714, ranged_weapon_range_delta: -20.0),
    (name: "blinding_cloud_structure", duration_ticks: 11.160714, weapon_range_delta: -20.0,
        suppress_detection: true),
"#;

const PLAN_EFFECTS: &str = r#"
    (name: "psionic_storm", node: Persistent((anchor: TargetPoint,
        initial: Some(Use("psionic_storm_search")), periodic: Some(Use("psionic_storm_search")),
        period_ticks: 10.2, count: 6))),
    (name: "psionic_storm_search", node: Search((radius: 1.5,
        filter: (alliance: Any, planes: [Ground, Air], structures: Exclude),
        child: ApplyStatus((status: "psionic_storm"))))),
    (name: "psionic_storm_damage_initial", node: Damage((amount: 10.0, responses: (acquire: true, flee: true)))),
    (name: "psionic_storm_damage", node: Damage((amount: 10.0))),
    (name: "abduct", node: LaunchMissile((to: TargetUnit, speed: Some(1.05), view: Tether,
        impact: Set((children: [
            CancelOrders((force_unburrow: true)),
            ApplyStatus((status: "abducted")),
            Persistent((anchor: TargetUnit, periodic: Some(Displace((to: Origin, flight_ticks: 18,
                tether: true, on_land: Some(RemoveStatus((status: "abducted")))))),
                period_ticks: 1.785714, count: 1)),
        ]))))),
    (name: "fungal_growth", node: LaunchMissile((to: TargetPoint, speed: Some(0.672), view: Projectile,
        impact: Search((radius: 2.25, filter: (alliance: Enemy, planes: [Ground, Air], structures: Exclude),
            child: Set((children: [
                ApplyStatus((status: "fungal_growth")),
                ApplyStatus((status: "fungal_growth_slow")),
                Damage((amount: 0.0, responses: (acquire: true, flee: true))),
            ]))))))),
    (name: "fungal_growth_damage", node: Damage((amount: 1.5625))),
    (name: "blinding_cloud", node: Persistent((anchor: TargetPoint,
        initial: Some(Use("blinding_cloud_search")), periodic: Some(Use("blinding_cloud_search")),
        period_ticks: 8.928571, count: 15))),
    (name: "blinding_cloud_search", node: Search((radius: 2.0,
        filter: (alliance: AnyButSelf, planes: [Ground], structures: Include),
        child: Set((children: [
            ApplyStatus((status: "blinding_cloud", require: Some((structures: Exclude)))),
            ApplyStatus((status: "blinding_cloud_structure", require: Some((structures: Only)))),
        ]))))),
"#;

#[test]
fn the_four_planned_trees_load_with_their_facts() {
    let catalog = load(PLAN_STATUSES, PLAN_EFFECTS).expect("invariant: plan §5.2 is valid");
    let facts = |name: &str| {
        catalog
            .facts(catalog.effect_id(name).expect("invariant: named"))
            .expect("invariant: in the arena")
    };
    let scalar = |text: &str| ron::from_str::<SimScalar>(text).expect("invariant: a number");
    let storm = facts("psionic_storm");
    assert_eq!(
        storm.sync_depth, 4,
        "Persistent → Search → ApplyStatus → Damage"
    );
    assert_eq!(storm.area_radius, Some(scalar("1.5")));
    assert_eq!(storm.targeting_radius, Some(scalar("1.5")));
    assert!(!storm.needs_origin);
    let fungal = facts("fungal_growth");
    assert_eq!(fungal.sync_depth, 1, "the impact is its own walk");
    assert_eq!(fungal.area_radius, None);
    assert_eq!(fungal.targeting_radius, Some(scalar("2.25")));
    let cloud = facts("blinding_cloud");
    assert_eq!(cloud.area_radius, Some(scalar("2.0")));
    assert_eq!(cloud.targeting_radius, Some(scalar("2.0")));
    let abduct = facts("abduct");
    assert!(abduct.needs_origin);
    assert_eq!(abduct.targeting_radius, None);
    for (name, unit) in [
        ("psionic_storm", false),
        ("fungal_growth", false),
        ("blinding_cloud", false),
        ("abduct", true),
    ] {
        let root = catalog.effect_id(name).expect("invariant: named");
        catalog
            .check_ability_root(root, unit, name == "abduct", name)
            .expect("invariant: the plan's roots reach every node with the right kind");
    }
    // Abduct's delay persistent presents the tether while it waits.
    let delay = (0..catalog.node_count())
        .map(|i| EffectId(u16::try_from(i).expect("small")))
        .find(|id| {
            matches!(
                catalog.node(*id).map(|n| n.kind),
                Some(EffectNode::Persistent {
                    anchor: EffectAnchor::TargetUnit,
                    ..
                })
            )
        })
        .expect("invariant: Abduct has a unit-anchored persistent");
    assert!(catalog.facts(delay).is_some_and(|f| f.reaches_tether));
}

#[test]
fn ids_follow_names_whatever_the_file_order() {
    let forward = load(PLAN_STATUSES, PLAN_EFFECTS).expect("invariant: valid");
    let mut entries: Vec<&str> = PLAN_EFFECTS.split("\n    (name:").collect();
    let head = entries.remove(0);
    entries.reverse();
    let reversed_effects = format!("{head}\n    (name:{}", entries.join("\n    (name:"));
    let mut statuses: Vec<&str> = PLAN_STATUSES.split("\n    (name:").collect();
    let status_head = statuses.remove(0);
    statuses.reverse();
    let reversed_statuses = format!("{status_head}\n    (name:{}", statuses.join("\n    (name:"));
    let reversed = load(&reversed_statuses, &reversed_effects).expect("invariant: valid");
    assert_eq!(forward, reversed);
    assert_eq!(forward.effect_id("abduct"), Some(EffectId(0)), "name order");
    assert_eq!(forward.status_id("abducted"), Some(StatusId(0)));
    assert_eq!(
        forward.label(EffectId(9)),
        Some("abduct/1"),
        "inline after named"
    );
}

#[test]
fn a_named_alias_resolves_to_its_target_and_takes_no_id() {
    let catalog = load("", &format!(r#"{HIT}, (name: "alias", node: Use("hit"))"#))
        .expect("invariant: valid");
    assert_eq!(catalog.effect_id("alias"), catalog.effect_id("hit"));
    assert_eq!(catalog.node_count(), 1);
}

/// V-17 (plan `2026-11-27-launch-and-spell-visibility` D-1): a spell damage or missile that leaves
/// its visibility out resolves to a snapshot, an authored value resolves as written, and a visible
/// one that reveals its caster for no tick is refused naming the node and the field.
#[test]
fn spell_visibility_resolves_and_a_zero_reveal_is_refused() {
    let missile = |visibility: &str| {
        format!(
            r#"(name: "m", node: LaunchMissile((to: TargetUnit, speed: Some(1.0),
                impact: Damage((amount: 1.0)){visibility})))"#
        )
    };
    let damage =
        |visibility: &str| format!(r#"(name: "d", node: Damage((amount: 1.0{visibility})))"#);
    for (written, expected) in [
        ("", AttackVisibility::Snapshot),
        (", visibility: Hidden", AttackVisibility::Hidden),
        (
            ", visibility: Visible(reveal_ticks: 54)",
            AttackVisibility::Visible { reveal_ticks: 54 },
        ),
    ] {
        let catalog = load("", &format!("{}, {}", missile(written), damage(written)))
            .expect("invariant: valid trees");
        let kind = |name| {
            catalog
                .effect_id(name)
                .and_then(|id| catalog.node(id))
                .map(|node| node.kind)
        };
        assert!(
            matches!(kind("m"), Some(EffectNode::LaunchMissile { visibility, .. }) if visibility == expected),
            "missile {written:?}"
        );
        assert!(
            matches!(kind("d"), Some(EffectNode::Damage { visibility, .. }) if visibility == expected),
            "damage {written:?}"
        );
    }
    let zero = ", visibility: Visible(reveal_ticks: 0)";
    assert_eq!(
        error("", &missile(zero)),
        CatalogError::ZeroReveal {
            effect: "m".into(),
            field: "visibility",
        }
    );
    assert_eq!(
        error("", &damage(zero)),
        CatalogError::ZeroReveal {
            effect: "d".into(),
            field: "visibility",
        }
    );
}

/// Plan `2026-12-09-bunker-garrison` D-8: an `EnumPassengers` flattens with its validator's
/// garrison rule and its child; one reached under another's child in the same walk is refused,
/// so one passenger buffer suffices; and it needs a unit target (the carrier).
#[test]
fn a_passenger_enumeration_is_flattened_and_never_nested() {
    let catalog = load(
        DOT,
        &format!(
            r#"{HIT}, (name: "e", node: EnumPassengers((require: Some((garrison: Only)),
            child: ApplyStatus((status: "dot")))))"#
        ),
    )
    .expect("invariant: a valid enumeration");
    let root = catalog.effect_id("e").expect("invariant: named");
    let node = catalog.node(root).expect("invariant: in the arena");
    let child = match node.kind {
        EffectNode::EnumPassengers { child } => Some(child),
        _ => None,
    }
    .expect("invariant: the node is an enumeration");
    assert_eq!(
        node.require.map(|filter| filter.garrison),
        Some(GarrisonRule::Only)
    );
    assert!(matches!(
        catalog.node(child).map(|child| child.kind),
        Some(EffectNode::ApplyStatus { .. })
    ));
    assert_eq!(
        catalog.check_ability_root(root, false, false, "caster/Spell"),
        Err(CatalogError::EffectTargetMismatch {
            effect: "e".into(),
            reached_from: "caster/Spell".into()
        })
    );
    let nested = r#"(name: "outer", node: EnumPassengers((child: Set((children: [
        EnumPassengers((child: Damage((amount: 1.0)))) ])))))"#;
    assert_eq!(
        error("", nested),
        CatalogError::NestedEnumPassengers {
            outer: "outer".into(),
            inner: "outer/2".into()
        }
    );
    // An enumeration behind a missile's impact starts a new walk and is allowed.
    load(
        "",
        r#"(name: "ok", node: EnumPassengers((child: LaunchMissile((to: TargetUnit,
            speed: Some(1.0), impact: EnumPassengers((child: Damage((amount: 1.0)))))))))"#,
    )
    .expect("invariant: a missile impact is its own walk");
}

/// Plan `2026-12-08-control-spells` D-0, D-2: a channel only on a `TargetEntity` effect tree
/// with exactly one channelled persistent and a non-negative slop; no channelled node, missile
/// or status reached by an ability without one.
#[test]
fn channels_are_checked_against_their_trees() {
    let spells = load(
        r#"(name: "held", duration_ticks: 10.0, channelled: true)"#,
        r#"(name: "beam", node: Persistent((anchor: TargetUnit, channelled: true,
              periodic: Some(Damage((amount: 1.0))), period_ticks: 2.0, count: 3))),
           (name: "two", node: Set((children: [Use("beam"), Use("beam")]))),
           (name: "missile", node: LaunchMissile((to: TargetUnit, speed: Some(1.0), channelled: true,
              impact: Use("beam")))),
           (name: "bare_missile", node: LaunchMissile((to: TargetUnit, speed: Some(1.0),
              channelled: true, impact: Damage((amount: 1.0))))),
           (name: "hold", node: ApplyStatus((status: "held", unit: Caster))),
           (name: "plain", node: Damage((amount: 1.0)))"#,
    )
    .expect("invariant: valid tables");
    let facts = |name: &str| {
        spells
            .effect_id(name)
            .and_then(|id| spells.facts(id))
            .expect("named")
    };
    assert_eq!(facts("beam").channelled_persistents, 1);
    assert_eq!(facts("two").channelled_persistents, 2);
    assert_eq!(facts("missile").channelled_persistents, 1);
    assert!(facts("bare_missile").reaches_channelled && facts("hold").reaches_channelled);
    assert!(!facts("plain").reaches_channelled);
    let spec = sim_types::ChannelSpec {
        range_slop: SimScalar::from_num(4),
        cancelable: true,
        uninterruptible: true,
        requires_target_visible: false,
        re_executable: false,
    };
    let ability = |effect: &str, kind, channel| AbilitySpec {
        name: "Channel".into(),
        target_kind: kind,
        energy_cost: SimScalar::ZERO,
        cooldown_ticks: 0,
        cast_range: SimScalar::from_num(4),
        effect: AbilityEffectSpec::Effect(effect.into()),
        leave_name: None,
        cast_backswing_ticks: 0,
        single_caster: true,
        target_filter: None,
        origin: None,
        usage: sim_types::AbilityUsage::default(),
        stops_without_deceleration: false,
        casts_while_moving: false,
        facing_arc_deg: SimScalar::from_i32(360),
        transient: false,
        channel,
        prep_ticks: 0,
        range_slop: SimScalar::ZERO,
        uninterruptible: false,
        silences_weapons: false,
        finish_ticks: 0,
    };
    let check =
        |effect, kind, channel| check_ability(&spells, "unit", &ability(effect, kind, channel));
    let entity = AbilityTargetKind::TargetEntity;
    assert_eq!(check("beam", entity, Some(spec)), Ok(()));
    assert_eq!(check("missile", entity, Some(spec)), Ok(()));
    assert_eq!(check("plain", entity, None), Ok(()));
    let refused = |result: Result<(), CatalogError>| {
        matches!(result, Err(CatalogError::InvalidChannel { .. }))
    };
    assert!(refused(check(
        "beam",
        AbilityTargetKind::InstantSelf,
        Some(spec)
    )));
    assert!(
        refused(check("two", entity, Some(spec))),
        "two channelled persistents"
    );
    assert!(
        refused(check("bare_missile", entity, Some(spec))),
        "none at all"
    );
    assert!(refused(check("plain", entity, Some(spec))), "none at all");
    assert!(
        refused(check("beam", entity, None)),
        "a channelled tree without a channel"
    );
    assert!(
        refused(check("hold", entity, None)),
        "a channelled status without a channel"
    );
    let negative = sim_types::ChannelSpec {
        range_slop: -SimScalar::ONE,
        ..spec
    };
    assert!(refused(check("beam", entity, Some(negative))));
}

/// Plan `2026-12-08-control-spells` D-5, D-6: the shipped Graviton Beam tree holds one channelled
/// persistent, applies one plane-setting status and suppresses its caster's attack.
#[test]
fn the_graviton_tree_lifts_once_and_disables_its_caster() {
    let catalogs = shipped_catalogs();
    let spells = catalogs.units.spells();
    let facts = spells
        .effect_id("graviton_beam")
        .and_then(|root| spells.facts(root))
        .expect("invariant: the shipped Graviton Beam tree");
    assert_eq!(facts.channelled_persistents, 1);
    assert_eq!(facts.plane_statuses, 1);
    assert!(facts.suppresses_caster_attack);
    let lift = spells
        .status_id("graviton_lift")
        .and_then(|id| spells.status(id))
        .expect("invariant: the shipped lift");
    assert_eq!(lift.spec.plane, Some(sim_types::TargetPlane::Air));
}

/// Plan `2026-12-08-control-spells` D-5, D-6: an archetype is refused when an ability's tree
/// applies two plane-setting statuses, when a two-weapon caster's tree suppresses its own
/// attack, or when its barrier names a status the catalog lacks.
#[test]
fn an_archetype_breaking_a_status_use_rule_is_refused() {
    let catalogs = shipped_catalogs();
    let shipped = catalogs.units.spells();
    let caster = catalogs
        .units
        .archetypes()
        .find(|a| {
            a.abilities.iter().any(|ability| match &ability.effect {
                AbilityEffectSpec::Effect(key) => shipped
                    .effect_id(key)
                    .and_then(|root| shipped.facts(root))
                    .is_some_and(|facts| facts.suppresses_caster_attack),
                _ => false,
            })
        })
        .expect("invariant: the shipped catalog has a caster that suppresses its attack")
        .clone();
    check_archetype(shipped, &caster).expect("invariant: the shipped caster is valid");
    let mut armed = caster.clone();
    armed.ground_weapon.clone_from(&armed.air_weapon);
    assert!(matches!(
        check_archetype(shipped, &armed),
        Err(CatalogError::InvalidStatusUse { .. })
    ));

    let scratch = load(
        r#"(name: "up", duration_ticks: 5.0, plane: Some(Air)),
           (name: "down", duration_ticks: 5.0, plane: Some(Ground))"#,
        r#"(name: "two", node: Set((children: [ApplyStatus((status: "up")),
               ApplyStatus((status: "down"))]))),
           (name: "one", node: ApplyStatus((status: "up")))"#,
    )
    .expect("invariant: valid");
    let mut twice = caster.clone();
    twice.abilities.truncate(1);
    twice.abilities[0].effect = AbilityEffectSpec::Effect("one".into());
    twice.abilities[0].channel = None;
    check_archetype(&scratch, &twice).expect("invariant: one plane status is allowed");
    twice.abilities[0].effect = AbilityEffectSpec::Effect("two".into());
    assert!(matches!(
        check_archetype(&scratch, &twice),
        Err(CatalogError::InvalidStatusUse { .. })
    ));

    let mut barrier = catalogs
        .units
        .archetypes()
        .find(|a| a.capabilities.barrier.is_some())
        .expect("invariant: the shipped catalog has a barrier")
        .clone();
    check_archetype(shipped, &barrier).expect("invariant: the shipped barrier is valid");
    if let Some(spec) = barrier.capabilities.barrier.as_mut() {
        spec.disabled_by_statuses.push("absent".into());
    }
    assert!(matches!(
        check_archetype(shipped, &barrier),
        Err(CatalogError::UnknownStatus { .. })
    ));
}

/// Plan `2026-12-08-control-spells` D-6: a lift needs a positive height and positive times.
#[test]
fn a_lift_needs_positive_values() {
    for lift in [
        "(height: 0.0, rise_ticks: 1.0, fall_ticks: 1.0)",
        "(height: 1.0, rise_ticks: 0.0, fall_ticks: 1.0)",
        "(height: 1.0, rise_ticks: 1.0, fall_ticks: -1.0)",
    ] {
        assert!(matches!(
            error(
                &format!(r#"(name: "s", duration_ticks: 5.0, lift: Some({lift}))"#),
                ""
            ),
            CatalogError::InvalidStatus { .. }
        ));
    }
    load(
        r#"(name: "s", duration_ticks: 5.0,
            lift: Some((height: 3.75, rise_ticks: 17.857143, fall_ticks: 4.464286)))"#,
        "",
    )
    .expect("invariant: a positive lift is valid");
}

/// Plan `2026-12-08-control-spells` D-7, D-9: a control transfer must be channelled; an innate
/// status is a bare mark that no effect applies or removes; a channelled persistent may time a
/// channel with no periodic effect, any other count needs one.
#[test]
fn control_and_innate_statuses_follow_their_load_rules() {
    assert!(matches!(
        error(
            r#"(name: "c", duration_ticks: 5.0, transfers_control: true)"#,
            ""
        ),
        CatalogError::InvalidStatus { .. }
    ));
    load(
        r#"(name: "c", duration_ticks: 5.0, channelled: true, transfers_control: true)"#,
        "",
    )
    .expect("invariant: a channelled transfer is valid");
    for marked in [
        r#"(name: "f", duration_ticks: 1.0, innate_only: true, stun: true)"#,
        r#"(name: "f", duration_ticks: 1.0, innate_only: true, presentation: [Stunned])"#,
        r#"(name: "f", duration_ticks: 1.0, innate_only: true, channelled: true)"#,
    ] {
        assert!(matches!(
            error(marked, ""),
            CatalogError::InvalidStatus { .. }
        ));
    }
    let mark = r#"(name: "f", duration_ticks: 1.0, innate_only: true)"#;
    load(mark, "").expect("invariant: a bare innate mark is valid");
    for node in [
        r#"(name: "a", node: ApplyStatus((status: "f")))"#,
        r#"(name: "a", node: RemoveStatus((status: "f")))"#,
    ] {
        assert!(matches!(
            error(mark, node),
            CatalogError::InvalidInnateStatus { .. }
        ));
    }
    let timer = |channelled: bool| {
        format!(
            r#"(name: "t", node: Persistent((anchor: TargetUnit, channelled: {channelled},
                initial: Some(ApplyStatus((status: "c"))), period_ticks: 2.0, count: 3)))"#
        )
    };
    let status = r#"(name: "c", duration_ticks: 5.0)"#;
    load(status, &timer(true)).expect("invariant: a channel timer is valid");
    assert!(matches!(
        error(status, &timer(false)),
        CatalogError::InvalidPeriod { .. }
    ));
}

/// Plan `2026-12-08-control-spells` D-2, D-9: a filter names at most `MAX_FILTER_STATUSES`
/// statuses, and an archetype's innate statuses are `innate_only` ones of the catalog.
#[test]
fn filters_and_innate_lists_are_checked_at_load() {
    let five = r#"["a", "a", "a", "a", "a"]"#;
    assert!(matches!(
        error(
            r#"(name: "a", duration_ticks: 1.0)"#,
            &format!(
                r#"(name: "s", node: Search((radius: 1.0, filter: (without_statuses: {five}),
                    child: ApplyStatus((status: "a")))))"#
            )
        ),
        CatalogError::TooManyFilterStatuses { .. }
    ));
    let catalogs = shipped_catalogs();
    let shipped = catalogs.units.spells();
    let mut innate = catalogs
        .units
        .archetypes()
        .find(|a| !a.capabilities.innate_statuses.is_empty())
        .expect("invariant: the shipped catalog has an innate status")
        .clone();
    check_archetype(shipped, &innate).expect("invariant: the shipped innate status is valid");
    innate.capabilities.innate_statuses = vec!["graviton_beam".into()];
    assert!(matches!(
        check_archetype(shipped, &innate),
        Err(CatalogError::InvalidInnateStatus { .. })
    ));
    innate.capabilities.innate_statuses = vec!["absent".into()];
    assert!(matches!(
        check_archetype(shipped, &innate),
        Err(CatalogError::InvalidInnateStatus { .. })
    ));
    let mut ability = catalogs
        .units
        .archetypes()
        .flat_map(|a| a.abilities.iter())
        .find(|ability| ability.target_filter.is_some())
        .expect("invariant: a shipped ability with a filter")
        .clone();
    if let Some(filter) = ability.target_filter.as_mut() {
        filter.without_statuses = vec!["frenzy".into(); MAX_FILTER_STATUSES + 1];
    }
    assert!(matches!(
        check_ability(shipped, "x", &ability),
        Err(CatalogError::TooManyFilterStatuses { .. })
    ));
}

/// A barrier needs a point, a lifetime and bounded numbers; it may then stand with no effect.
#[test]
fn a_barrier_out_of_bounds_is_refused() {
    let barrier = |anchor: &str, count: u16, radius: &str, push: &str| {
        format!(
            r#"(name: "b", node: Persistent((anchor: {anchor}, period_ticks: 100.0, count: {count},
                barrier: Some((radius: {radius}, push_per_tick: {push}, broken_by: [Massive])))))"#
        )
    };
    let good = load("", &barrier("TargetPoint", 1, "16.0", "1.0")).expect("inclusive bounds");
    let facts = good.effect_id("b").and_then(|root| good.facts(root));
    assert_eq!(
        facts.and_then(|facts| facts.area_radius),
        Some(SimScalar::from_i32(16))
    );
    for (anchor, count, radius, push) in [
        ("TargetUnit", 1, "1.5", "0.25"),
        ("TargetPoint", 0, "1.5", "0.25"),
        ("TargetPoint", 1, "0.0", "0.25"),
        ("TargetPoint", 1, "16.5", "0.25"),
        ("TargetPoint", 1, "1.5", "0.0"),
        ("TargetPoint", 1, "1.5", "1.5"),
    ] {
        assert!(
            matches!(
                error("", &barrier(anchor, count, radius, push)),
                CatalogError::InvalidBarrier { .. }
            ),
            "{anchor} {count} {radius} {push}"
        );
    }
}

/// A reveal needs a point, a lifetime and a radius vision can cast; it may stand with no effect.
#[test]
fn a_reveal_out_of_bounds_is_refused() {
    let reveal = |anchor: &str, count: u16, radius: &str| {
        format!(
            r#"(name: "r", node: Persistent((anchor: {anchor}, period_ticks: 100.0, count: {count},
                reveal: Some((radius: {radius})))))"#
        )
    };
    let good = load("", &reveal("TargetPoint", 1, "32.0")).expect("inclusive bounds");
    let facts = good.effect_id("r").and_then(|root| good.facts(root));
    let radius = Some(SimScalar::from_i32(32));
    assert_eq!(facts.and_then(|facts| facts.area_radius), radius);
    assert_eq!(facts.and_then(|facts| facts.targeting_radius), radius);
    for (anchor, count, radius) in [
        ("TargetUnit", 1, "13.0"),
        ("TargetPoint", 0, "13.0"),
        ("TargetPoint", 1, "0.0"),
        ("TargetPoint", 1, "32.5"),
    ] {
        assert!(
            matches!(
                error("", &reveal(anchor, count, radius)),
                CatalogError::InvalidReveal { .. }
            ),
            "{anchor} {count} {radius}"
        );
    }
}
