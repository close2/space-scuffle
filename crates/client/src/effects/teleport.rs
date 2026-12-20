//! The looks of a teleport: a flash where the unit left and one where it landed (plan
//! `2026-11-05-sc2-deviation-fixes` Amendment 32, N-32-2, B-317).
//!
//! # Responsibility
//! Owns [`lay_teleport`]: from one `CombatEventVisual::Teleport` the simulation published (a
//! Blink, a Shadow Stride, a jump), it spawns the vocabulary's `defaults.teleport.depart` look at
//! the event's `from` and its `arrive` look at its `to`, each bound to the unit's bubble radius
//! and height.
//!
//! # How it fits
//! `effects::systems::spawn_effects_from_events` calls it for every admitted teleport event, on
//! the frame the presentation reaches the event's tick. `BattleFog::reveals` admits a teleport
//! when either end may be shown; this module then judges each end on its own.
//!
//! # Invariants
//! - Without looks named in data, nothing is spawned.
//! - Each end is laid only where the viewer is shown it (`BattleFog::shows`), and nothing at all
//!   for a unit that was concealed when it moved and that the viewer does not detect
//!   (`BattleFog::detects`): a teleport never gives an undetected unit away.
//! - No unit, ability or look is named here (charter §3.3): the looks come from `effects.ron`.

use super::binding::BoundValues;
use super::catalog::schema::Binding;
use super::catalog::{EffectCatalog, EffectId};
use super::pool::EffectHandle;
use super::runtime::{EffectRuntime, SpawnRequest};
use crate::battle_pipeline::fog::BattleFog;
use bevy::prelude::*;
use sim_types::snapshot::CombatEventVisual;

/// The looks [`lay_teleport`] spawned: at the departure, then at the arrival.
pub type TeleportLooks = [Option<EffectHandle>; 2];

/// Lays the looks of a teleport `event` under `fog` (`None`: no fog kept, everything shown); see
/// [`lay_teleport_seen`]. Any other event lays nothing.
pub fn lay_teleport(
    event: &CombatEventVisual,
    fog: Option<&BattleFog>,
    catalog: &EffectCatalog,
    runtime: &mut EffectRuntime,
    now: f64,
) -> TeleportLooks {
    let CombatEventVisual::Teleport {
        entity,
        owner,
        concealment,
        ..
    } = event
    else {
        return [None, None];
    };
    let detected = fog.is_none_or(|fog| fog.detects(*owner, *entity, *concealment));
    lay_teleport_seen(
        event,
        |[x, y]| detected && fog.is_none_or(|fog| fog.shows(*owner, x, y)),
        catalog,
        runtime,
        now,
    )
}

/// [`lay_teleport`] with the fog's question given: whether the viewer is shown the unit at map
/// point `[x, y]` (`shown`, world units); tests ask it directly.
///
/// The departure look is laid at the event's `from` and the arrival look at its `to`, each only
/// when `shown` says so there, bound to `UnitRadius` (the event's radius) and `UnitHeight`
/// (twice it, the bubble's height, as a death binds it). Returns the laid looks.
pub fn lay_teleport_seen(
    event: &CombatEventVisual,
    shown: impl Fn([f32; 2]) -> bool,
    catalog: &EffectCatalog,
    runtime: &mut EffectRuntime,
    now: f64,
) -> TeleportLooks {
    let CombatEventVisual::Teleport {
        from, to, radius, ..
    } = event
    else {
        return [None, None];
    };
    let looks = catalog.defaults.teleport;
    let mut lay = |look: Option<EffectId>, point: [f32; 3]| {
        let effect = look.filter(|_| shown([point[0], point[1]]))?;
        let request = SpawnRequest {
            effect,
            anchor: Vec3::new(point[0], point[2], point[1]),
            bound: BoundValues::default()
                .with(Binding::UnitRadius, *radius)
                .with(Binding::UnitHeight, *radius * 2.0),
            line: None,
            delay: 0.0,
        };
        runtime.spawn(catalog, &request, now)
    };
    [lay(looks.depart, *from), lay(looks.arrive, *to)]
}

#[cfg(test)]
#[allow(clippy::expect_used, reason = "a failed test is a panic")]
mod tests {
    use super::*;
    use crate::battle_pipeline::commands::SessionGeneration;
    use crate::effects::catalog::schema::EventKind;
    use sim_types::{AbilitySource, Concealment, EntityId, PlayerId, PlayerView, VisibilityState};

    /// The shipped vocabulary.
    fn shipped() -> EffectCatalog {
        let root = crate::ResolvedAssetsRoot::resolve().expect("the assets root resolves");
        EffectCatalog::load(
            &root
                .as_path()
                .join(super::super::catalog::EFFECTS_CATALOG_PATH),
            root.as_path(),
        )
        .expect("the shipped vocabulary loads")
    }

    /// A teleport of player `owner`'s unit 4, concealed as `concealment`, from map `from` to
    /// map `to` (altitude 0.5 and 1.0), radius 0.625.
    fn teleport(
        owner: u8,
        concealment: Concealment,
        from: [f32; 2],
        to: [f32; 2],
    ) -> CombatEventVisual {
        CombatEventVisual::Teleport {
            from: [from[0], from[1], 0.5],
            to: [to[0], to[1], 1.0],
            radius: 0.625,
            entity: EntityId(4),
            owner: PlayerId(owner),
            concealment,
            source: AbilitySource::default(),
        }
    }

    /// The anchors of the live instances of `effect`.
    fn anchors_of(runtime: &EffectRuntime, effect: EffectId) -> Vec<Vec3> {
        runtime
            .pool()
            .iter()
            .filter(|(_, instance)| instance.effect == effect)
            .map(|(_, instance)| instance.anchor)
            .collect()
    }

    /// The shipped depart and arrive looks, both named.
    fn looks(catalog: &EffectCatalog) -> (EffectId, EffectId) {
        let looks = catalog.defaults.teleport;
        (
            looks.depart.expect("the vocabulary names a departure look"),
            looks.arrive.expect("the vocabulary names an arrival look"),
        )
    }

    #[test]
    fn the_shipped_teleport_looks_are_teleport_effects() {
        let catalog = shipped();
        let (depart, arrive) = looks(&catalog);
        for look in [depart, arrive] {
            let effect = catalog.effect(look).expect("resolves");
            assert_eq!(effect.event, EventKind::Teleport, "{}", effect.name);
            assert!(!effect.layers.is_empty(), "{} draws something", effect.name);
        }
    }

    #[test]
    fn a_teleport_lays_its_departure_where_it_left_and_its_arrival_where_it_landed() {
        let catalog = shipped();
        let (depart, arrive) = looks(&catalog);
        let mut runtime = EffectRuntime::new(&catalog);
        let event = teleport(1, Concealment::None, [3.0, 4.0], [9.0, 4.5]);
        let laid = lay_teleport_seen(&event, |_| true, &catalog, &mut runtime, 1.0);
        assert!(laid.iter().all(Option::is_some), "both ends are laid");
        assert_eq!(anchors_of(&runtime, depart), [Vec3::new(3.0, 0.5, 4.0)]);
        assert_eq!(anchors_of(&runtime, arrive), [Vec3::new(9.0, 1.0, 4.5)]);
        let bound = runtime
            .pool()
            .iter()
            .find(|(_, instance)| instance.effect == arrive)
            .map(|(_, instance)| instance.bound)
            .expect("the arrival is live");
        assert!((bound.get(Binding::UnitRadius) - 0.625).abs() < f32::EPSILON);
        assert!((bound.get(Binding::UnitHeight) - 1.25).abs() < f32::EPSILON);
        // No other event lays a teleport look.
        let impact = CombatEventVisual::SpellImpact {
            pos: [1.0, 1.0, 0.0],
            missile: 1,
            owner: PlayerId(1),
            source: AbilitySource::default(),
        };
        assert_eq!(
            lay_teleport_seen(&impact, |_| true, &catalog, &mut runtime, 1.0),
            [None, None]
        );
        // An end the viewer is not shown is not laid.
        let half = lay_teleport_seen(&event, |[x, _]| x < 6.0, &catalog, &mut runtime, 1.0);
        assert!(half[0].is_some() && half[1].is_none());
        assert_eq!(runtime.spawned_of(depart), 2);
        assert_eq!(runtime.spawned_of(arrive), 1);
    }

    /// Through a real [`BattleFog`] in which player 0 sees the columns left of x = 8: an enemy's
    /// end in sight is laid and its end out of sight is not; an undetected cloaked enemy's
    /// teleport lays nothing even in sight; the viewer's own is laid whole wherever it is.
    #[test]
    fn a_real_fog_lays_only_the_ends_the_viewer_is_shown_and_never_an_undetected_unit() {
        const SIDE: u32 = 24;
        let catalog = shipped();
        let (depart, arrive) = looks(&catalog);
        let view = PlayerView {
            viewer: PlayerId(0),
            map_width: SIDE,
            map_height: SIDE,
            visibility: (0..SIDE * SIDE)
                .map(|cell| {
                    if cell % SIDE < 8 {
                        VisibilityState::Visible
                    } else {
                        VisibilityState::Fogged
                    }
                })
                .collect(),
            ..PlayerView::default()
        };
        let mut fog = BattleFog::default();
        fog.refill(SessionGeneration::FIRST, &view, std::iter::empty());
        let mut runtime = EffectRuntime::new(&catalog);
        let into_fog = teleport(1, Concealment::None, [4.0, 12.0], [16.0, 12.0]);
        assert!(
            fog.reveals(&into_fog),
            "a teleport with an end in sight is delivered"
        );
        let laid = lay_teleport(&into_fog, Some(&fog), &catalog, &mut runtime, 1.0);
        assert!(
            laid[0].is_some() && laid[1].is_none(),
            "only the end in sight"
        );
        let unseen = teleport(1, Concealment::None, [12.0, 12.0], [16.0, 12.0]);
        assert!(
            !fog.reveals(&unseen),
            "a teleport wholly out of sight is not delivered"
        );
        let cloaked = teleport(1, Concealment::Cloaked, [2.0, 12.0], [6.0, 12.0]);
        assert_eq!(
            lay_teleport(&cloaked, Some(&fog), &catalog, &mut runtime, 1.0),
            [None, None],
            "an undetected cloaked enemy gives nothing away"
        );
        let own = teleport(0, Concealment::Cloaked, [12.0, 12.0], [16.0, 12.0]);
        let laid = lay_teleport(&own, Some(&fog), &catalog, &mut runtime, 1.0);
        assert!(laid.iter().all(Option::is_some), "the viewer's own, whole");
        assert_eq!(runtime.spawned_of(depart), 2);
        assert_eq!(runtime.spawned_of(arrive), 1);
    }
}
