//! Weapon specifications, firing geometry envelopes, and splash profiles.

use crate::enums::{AttributeFlags, WeaponVisualKind};
use crate::ids::WeaponClassId;
use crate::math::{SimAngle, SimScalar, SimVec2};
use serde::{Deserialize, Serialize};

/// One unit attribute a weapon can deal bonus damage against: an index of `StarCraft` II's
/// `CEffectDamage` `AttributeBonus` array, and one bit of [`AttributeFlags`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Attribute {
    /// [`AttributeFlags::LIGHT`].
    Light,
    /// [`AttributeFlags::ARMORED`].
    Armored,
    /// [`AttributeFlags::BIOLOGICAL`].
    Biological,
    /// [`AttributeFlags::MECHANICAL`].
    Mechanical,
    /// [`AttributeFlags::PSIONIC`].
    Psionic,
    /// [`AttributeFlags::MASSIVE`].
    Massive,
    /// [`AttributeFlags::STRUCTURE`].
    Structure,
    /// [`AttributeFlags::HEROIC`].
    Heroic,
}

impl Attribute {
    /// Every attribute, in declaration order, which is also the order of
    /// [`AttributeBonuses`]' entries and of their checksum encoding.
    pub const ALL: [Self; 8] = [
        Self::Light,
        Self::Armored,
        Self::Biological,
        Self::Mechanical,
        Self::Psionic,
        Self::Massive,
        Self::Structure,
        Self::Heroic,
    ];

    /// The attribute's bit in a unit's [`AttributeFlags`].
    #[must_use]
    pub const fn flag(self) -> AttributeFlags {
        match self {
            Self::Light => AttributeFlags::LIGHT,
            Self::Armored => AttributeFlags::ARMORED,
            Self::Biological => AttributeFlags::BIOLOGICAL,
            Self::Mechanical => AttributeFlags::MECHANICAL,
            Self::Psionic => AttributeFlags::PSIONIC,
            Self::Massive => AttributeFlags::MASSIVE,
            Self::Structure => AttributeFlags::STRUCTURE,
            Self::Heroic => AttributeFlags::HEROIC,
        }
    }

    /// Position of the attribute in [`Self::ALL`].
    const fn index(self) -> usize {
        self as usize
    }
}

/// Bonus damage per strike against each [`Attribute`], in damage points (`StarCraft` II's
/// `AttributeBonus`).
///
/// A weapon *has* a bonus against an attribute when it authors one, even of 0: per-level growth
/// and researched bonus damage then raise it (the game's `AttributeBonus Light 0`, which only
/// upgrades fill).
///
/// A strike adds the bonus of every attribute its target has, so a weapon with bonuses against
/// two attributes deals both to a target with both, as the game's damage effect does.
// PERFORMANCE RATIONALE:
// Why: A weapon spec is cloned whenever combat resolves a weapon (every armed unit, every tick),
// and a list of attribute–bonus pairs would allocate on each clone.
// What: A fixed array indexed by attribute, `Copy`, at most one value per attribute by
// construction.
// Trade-off: Eight optional scalars per weapon where most weapons use none or one, in exchange for no
// allocation and no duplicate-attribute state to guard against.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttributeBonuses([Option<SimScalar>; 8]);

impl AttributeBonuses {
    /// No bonus against any attribute.
    pub const NONE: Self = Self([None; 8]);

    /// The bonus against `attribute`, in damage points; 0 when the weapon has none.
    #[must_use]
    pub const fn get(&self, attribute: Attribute) -> SimScalar {
        match self.0[attribute.index()] {
            Some(bonus) => bonus,
            None => SimScalar::ZERO,
        }
    }

    /// These bonuses with the bonus against `attribute` set to `bonus`.
    #[must_use]
    pub const fn with(mut self, attribute: Attribute, bonus: SimScalar) -> Self {
        self.0[attribute.index()] = Some(bonus);
        self
    }

    /// Whether the weapon has a bonus against no attribute at all.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.iter().all(Option::is_none)
    }

    /// Every attribute with its bonus, in [`Attribute::ALL`] order, zeros included.
    pub fn entries(&self) -> impl Iterator<Item = (Attribute, SimScalar)> + '_ {
        Attribute::ALL
            .into_iter()
            .map(|attribute| (attribute, self.get(attribute)))
    }

    /// The bonuses that apply to a target with `attributes`, those of 0 included.
    pub fn against(&self, attributes: AttributeFlags) -> impl Iterator<Item = SimScalar> + '_ {
        Attribute::ALL
            .into_iter()
            .filter(move |attribute| attributes.contains(attribute.flag()))
            .filter_map(|attribute| self.0[attribute.index()])
    }
}

/// One zone of an area weapon: one entry of `StarCraft` II's `CEffectDamage` `AreaArray`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SplashZone {
    /// The zone's reach in world units, measured from the impact point to the struck unit's
    /// centre (`AreaArray` `Radius`).
    pub radius: SimScalar,
    /// The share of the strike's damage a unit in this zone takes, `0 < fraction <= 1`
    /// (`AreaArray` `Fraction`).
    pub fraction: SimScalar,
}

/// Where the search points of a [`SplashLine`] are laid out from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SplashLineOrigin {
    /// The attacker's position when it released the attack: the `SourcePoint` of the game's
    /// `CEffectCreatePersistent` (the Hellion's and the Lurker's lines).
    Attacker,
    /// The point the attack struck: the `TargetPoint` of the persistent (the Colossus' sweep).
    Target,
}

/// The direction in which a [`SplashLine`]'s offsets lie.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SplashLineAxis {
    /// Along the attack, from the attacker towards its target: the persistent's forward axis
    /// (its `PeriodicOffsetArray` `0,-d,0` entries; the game's forward is `-y`).
    Along,
    /// Across the attack, a quarter turn counter-clockwise from [`SplashLineAxis::Along`]:
    /// the persistent's `d,0,0` entries.
    Across,
}

/// A line of area searches: one search point per offset, each the centre of the splash's
/// zones. `StarCraft` II builds such a line from a `CEffectCreatePersistent` whose
/// `PeriodicOffsetArray` places one `CEffectEnumArea` per period (bug B-18).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SplashLine {
    /// Where the offsets are measured from.
    pub origin: SplashLineOrigin,
    /// The direction the offsets lie in.
    pub axis: SplashLineAxis,
    /// Signed distances in world units from the origin along the axis, one search point each,
    /// in the order the game's persistent visits them: the whole authored
    /// `PeriodicOffsetArray`, of which a line runs the first [`Self::count`] (plus researched
    /// searches; see [`Self::searched`]).
    pub offsets: Vec<SimScalar>,
    /// Ticks between successive searches, the persistent's `PeriodicPeriodArray` (bug B-85):
    /// the first search lands on the release tick and search `k` lands `k × period_ticks`
    /// ticks later. 0 lands every search on the release tick (the Hellion's flame; the
    /// Colossus' sweep by the owner's answer to Q0064).
    #[serde(default)]
    pub period_ticks: u16,
    /// How many of [`Self::offsets`] a line runs, from the first: 5.0.14's `PeriodCount`, which
    /// research may raise (Seismic Spines, plan `2026-12-10-weapon-and-ability-range-upgrades`
    /// D-6, B-353). `None`, the default, runs them all. Catalog data, not hashed.
    #[serde(default)]
    pub count: Option<u16>,
}

impl SplashLine {
    /// The offsets a line runs when its attacker's owner has researched `extra` more searches:
    /// the first `count + extra` of [`Self::offsets`], or all of them when [`Self::count`] is
    /// `None` or the sum reaches past the authored array (catalog validation keeps every
    /// researched sum within it).
    #[must_use]
    pub fn searched(&self, extra: u16) -> &[SimScalar] {
        let runs = self.count.map_or(self.offsets.len(), |count| {
            usize::from(count.saturating_add(extra))
        });
        self.offsets.get(..runs).unwrap_or(&self.offsets)
    }
}

/// A frontal arc: one search centred on the impact point, like a circle, that reaches only the
/// sector of [`SplashArc::half_angle`] either side of the attack's direction. `StarCraft` II's
/// `AreaArray` `Arc` on a damage effect whose `SearchFlags` `OffsetAreaByAngle` turns the arc to
/// the effect's facing, the launch-to-impact direction (`DU_WEAP`, `core` EffectData:129). The
/// Ultralisk's `KaiserBladesDamage` cleave (`swarm` EffectData:2272–2281, bug B-19).
///
/// A zone reaches a unit whose disc meets the zone's sector: the distance a zone is compared
/// with is the least distance from the search point to a point of the unit's disc inside the
/// arc's wedge (see [`SplashSpec::reach_distance`]), the arc's form of the edge rule of the
/// owner's answer to Q0063.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SplashArc {
    /// Half the arc's width, a binary angle either side of the attack's direction, `0 <
    /// half_angle <= 90°` (`AreaArray` `Arc` ÷ 2; an arc of 180° is a half disc in front of the
    /// search point).
    pub half_angle: SimAngle,
}

/// The shape of a weapon's area.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SplashShape {
    /// One search centred on the impact point: what a damage effect's own `AreaArray` does
    /// when no persistent places searches elsewhere, so this is the engine default.
    #[default]
    Circle,
    /// A line of searches (see [`SplashLine`]).
    Line(SplashLine),
    /// One search centred on the impact point, reaching only a sector in front of it along the
    /// attack (see [`SplashArc`]).
    Arc(SplashArc),
}

/// Where a weapon's area is centred: `StarCraft` II's `ImpactLocation` of its damage effect.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SplashImpact {
    /// On the struck target (the engine default, `TargetUnitOrPoint`, `core` EffectData:66): the
    /// target is struck directly and the area spares it.
    #[default]
    Target,
    /// On the attacker at release (`CasterUnit`, the Baneling's bursts, `liberty`
    /// EffectData:1759): no direct strike; the target is struck by the area like any other unit
    /// in it.
    Attacker,
}

/// Which cliff levels a weapon's area reaches: `StarCraft` II's `SearchFlags` `SameCliff`.
///
/// A position's levels are read from the map under it (`sim_map::GameMap::cliff_span_at`): a
/// ramp counts as both of its landings (owner answer Q0099 1(c), plan
/// `2026-11-24-owner-answers-cliff-and-vision` D-1), and an area on the air plane and a unit in
/// the air ignore cliff levels (Q0099 2(b), that plan's D-2). The level is read at the search
/// point (Q0099 3(a)).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SplashCliff {
    /// Only units on the cliff level of the search point that reaches them (`SameCliff 1`, the
    /// default of every `CEffectDamage`, `core` EffectData:67).
    #[default]
    Same,
    /// Units on every level (`SameCliff 0`; a `CEffectEnumArea` search, which does not set it).
    Any,
}

/// Area damage: a list of zones with their own radii and fractions, searched around one point
/// (a circle) or around each point of a line, read per weapon from the catalog.
///
/// What this models of `StarCraft` II, and what it does not: the zones and fractions are the
/// weapon's `AreaArray` (bug B-16 fixed), and a line weapon's search points are its
/// persistent's offsets (bug B-18). A circle is searched around the struck target or, by
/// [`SplashSpec::impact`], around the attacker (bug B-83), and it opens only below a target
/// radius when [`SplashSpec::target_radius_below`] says so (bug B-84). A unit found by several
/// searches of one strike takes that strike once, at the fraction of the nearest search point:
/// the game's damage effects check `noMarkers` against the attack's marker. A zone reaches a
/// unit whose edge lies within it, and a target-centred circle with `offset_by_unit_radius` is
/// centred on the target's edge facing the attacker (owner answer to Q0063, bug B-17 fixed). A
/// line's searches land together, where the game spaces some of them in time (bug B-85). An arc
/// reaches the units whose disc meets its sector in front of the search point (bug B-19). An area keeps to the cliff level of each search point unless
/// [`SplashSpec::cliff`] says it reaches every level, and an attacker-centred area may strike
/// its target directly across a cliff ([`SplashSpec::strike_target_on_other_level`], bug B-170
/// fixed). See the `DESIGN.md` bug register.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent authored facts of one area (friendly fire, edge offset, other-level strike, weapon-range validator), each read by a different rule"
)]
pub struct SplashSpec {
    /// The zones, radii strictly increasing; a unit takes the fraction of the innermost zone
    /// that reaches it, and nothing beyond the last.
    pub zones: Vec<SplashZone>,
    /// Where the zones are searched: around the impact point, or around each point of a line.
    #[serde(default)]
    pub shape: SplashShape,
    /// If true, splash affects allied units as well.
    #[serde(default)]
    pub friendly_fire: bool,
    /// Whether the area is centred on the struck target's edge facing the attacker instead of
    /// its centre: `StarCraft` II's `SearchFlags` `OffsetByUnitRadius`, which every weapon damage
    /// effect inherits from `DU_WEAP` (`core` EffectData:128) and the four weapons patch 1.1.0
    /// moved to "the center of the target" clear (owner answer to Q0063). A line ignores it: its
    /// searches are `CEffectEnumArea` effects, which do not set the flag.
    #[serde(default)]
    pub offset_by_unit_radius: bool,
    /// Where the area is centred: on the struck target (the default) or on the attacker's
    /// position at release. An attacker-centred area is a circle, not offset by a radius, on an
    /// instant weapon, and it is the only damage of its shot (plan `2026-11-23-splash-centres`
    /// D-1).
    #[serde(default)]
    pub impact: SplashImpact,
    /// The area opens only when the struck target's collision radius, in world units, is below
    /// this; a target of this radius or more takes the strike alone. `StarCraft` II's
    /// `CEffectSwitch` between a splashing and a non-splashing damage effect on
    /// `TargetRadiusSmall`/`TargetRadiusLarge` (`liberty` ValidatorData:824–833). A hit on a
    /// point has radius zero, so it always opens. `None`: the area always opens.
    #[serde(default)]
    pub target_radius_below: Option<SimScalar>,
    /// Which cliff levels the area reaches: with [`SplashCliff::Same`] (the default) a unit is
    /// struck only from a search point on its own level, at that point's fraction; the primary
    /// target, struck directly, is struck on any level (plan `2026-11-23-splash-cliff-levels`
    /// D-1).
    #[serde(default)]
    pub cliff: SplashCliff,
    /// When the target stands on another cliff level than the attacker, the target takes this
    /// area's strike directly, at the first zone's fraction, once. `StarCraft` II's
    /// `BanelingVolatileBurstDirectFallbackSet` (`voidmulti` EffectData:2327–2358) on
    /// `CliffLevelNotEqual` (ValidatorData:894–898). Meaningful only for an attacker-centred area
    /// that keeps to its level, which validation requires (D-3).
    #[serde(default)]
    pub strike_target_on_other_level: bool,
    /// Whether a search strikes only units within the attacker's effective range of the firing
    /// weapon: 5.0.14's `CValidatorUnitInWeaponRange` (`WeaponInRange`) on the search effect,
    /// as on the Lurker's `LurkerMPSearch` (`voidmulti` EffectData:820-823; plan
    /// `2026-12-10-weapon-and-ability-range-upgrades` D-7, B-354). A unit is within range when
    /// its centre lies at most the range plus both collision radii from the attacker's centre;
    /// with no live attacker the search strikes nothing. `false`, the default, checks nothing.
    /// Catalog data, not hashed.
    #[serde(default)]
    pub requires_weapon_range: bool,
}

impl SplashSpec {
    /// The fraction of the strike a unit `distance` world units from the impact point takes:
    /// the innermost zone whose radius reaches it (a zone includes its edge), or `None` beyond
    /// the last zone.
    #[must_use]
    pub fn fraction_at(&self, distance: SimScalar) -> Option<SimScalar> {
        self.zones
            .iter()
            .find(|zone| distance <= zone.radius)
            .map(|zone| zone.fraction)
    }

    /// The largest radius of any zone in world units, zero for a splash with no zone: no unit
    /// farther than this from the impact point is struck.
    #[must_use]
    pub fn reach(&self) -> SimScalar {
        self.zones
            .iter()
            .map(|zone| zone.radius)
            .max()
            .unwrap_or(SimScalar::ZERO)
    }

    /// The distance in world units that this splash's zones are compared with for a unit of
    /// collision radius `radius` centred at `centre`, searched from `point` by an attack along
    /// the unit vector `direction`; `None` when the shape does not reach the unit at any radius.
    ///
    /// For a circle or a line: the distance from `point` to the unit's edge, never below zero
    /// (owner answer to Q0063). For an arc: the least distance from `point` to a point of the
    /// unit's disc inside the arc's wedge, `None` when the disc lies wholly outside the wedge;
    /// a unit whose centre lies inside the wedge is at its edge distance, as for a circle. A
    /// zero `direction` (an attacker gone with its attack at its own position) gives the arc no
    /// facing, and it reaches as a circle.
    #[must_use]
    pub fn reach_distance(
        &self,
        point: SimVec2,
        direction: SimVec2,
        centre: SimVec2,
        radius: SimScalar,
    ) -> Option<SimScalar> {
        let offset = centre - point;
        let distance = offset.length();
        let edge = (distance - radius).max(SimScalar::ZERO);
        let SplashShape::Arc(arc) = &self.shape else {
            return Some(edge);
        };
        if edge == SimScalar::ZERO || direction == SimVec2::ZERO {
            // The disc covers the search point, the wedge's apex, or the arc has no facing.
            return Some(edge);
        }
        if offset.dot(direction) >= distance * arc.half_angle.cos() {
            return Some(edge);
        }
        // The centre lies outside the wedge, so the disc point nearest the apex is too (it has
        // the centre's bearing). On the disc's circle the distance to the apex grows away from
        // that bearing, so the nearest point of disc and wedge lies on a boundary ray.
        let along_ray = |ray: SimVec2| {
            let along = offset.dot(ray);
            let across = offset.cross_2d(ray).abs();
            if across > radius {
                return None;
            }
            // `across <= radius`, so the square is not negative and the root exists.
            let half_chord = (radius * radius - across * across)
                .max(SimScalar::ZERO)
                .sqrt()
                .unwrap_or(SimScalar::ZERO);
            (along + half_chord >= SimScalar::ZERO)
                .then(|| (along - half_chord).max(SimScalar::ZERO))
        };
        let left = along_ray(direction.rotate_by(arc.half_angle));
        let right = along_ray(direction.rotate_by(-arc.half_angle));
        match (left, right) {
            (Some(left), Some(right)) => Some(left.min(right)),
            (left, right) => left.or(right),
        }
    }

    /// Writes the centres of this splash's searches into `points`, replacing its contents.
    ///
    /// `attacker` is where the attacker released the attack, `impact` where it struck, and
    /// `direction` the unit vector of the attack from attacker to target, all in world units.
    /// A circle or an arc searches once, at `impact`; a line once per offset it runs with
    /// `extra` researched searches ([`SplashLine::searched`]).
    pub fn search_points(
        &self,
        (attacker, impact, direction): (SimVec2, SimVec2, SimVec2),
        extra: u16,
        points: &mut Vec<SimVec2>,
    ) {
        points.clear();
        match self.line_frame(attacker, impact, direction) {
            None => points.push(impact),
            Some((line, origin, axis)) => {
                points.extend(
                    line.searched(extra)
                        .iter()
                        .map(|&offset| origin + axis * offset),
                );
            }
        }
    }

    /// For a line splash, the line with the point its offsets are measured from and the unit
    /// axis they lie along, for an attack as [`Self::search_points`] takes it; `None` for a
    /// circle.
    #[must_use]
    pub fn line_frame(
        &self,
        attacker: SimVec2,
        impact: SimVec2,
        direction: SimVec2,
    ) -> Option<(&SplashLine, SimVec2, SimVec2)> {
        let SplashShape::Line(line) = &self.shape else {
            return None;
        };
        let origin = match line.origin {
            SplashLineOrigin::Attacker => attacker,
            SplashLineOrigin::Target => impact,
        };
        let axis = match line.axis {
            SplashLineAxis::Along => direction,
            SplashLineAxis::Across => SimVec2::new(-direction.y, direction.x),
        };
        Some((line, origin, axis))
    }
}

/// Behavior of an in-flight homing projectile when its intended target entity becomes unavailable
/// (e.g. loaded into a transport, cloaked without detection, expired hallucination, or destroyed).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProjectileTargetLossBehavior {
    /// `PointFallback 0` (e.g. `StarCraft` II's `NeuralParasiteLaunchMissile`, `liberty`
    /// EffectData:1013): once the target fails the weapon's filters, the missile is removed
    /// without landing, so neither its strike nor its area lands anywhere.
    Fizzle,
    /// 5.0.14's `PointFallback` (`core` EffectData:97), the default of every attack missile:
    /// once the target fails the weapon's filters (it dies, is loaded, turns invulnerable, or
    /// cloaks or burrows undetected), the missile flies on to the last point it tracked, in
    /// world units, and lands there; its strike reaches no unit, its area strikes around the
    /// point. Permanent: a target that becomes available again is not re-acquired (plan
    /// `2026-11-23-vision-and-detection` D-1).
    #[default]
    ImpactLastKnownPosition,
    /// Seeking missile behavior (SC1 Valkyrie / SC2 Mirage / Glaive-style retargeting):
    /// when the current target becomes unavailable in flight, scans spatial neighborhood within
    /// `search_radius` around `proj.current_pos` for the nearest available enemy matching
    /// `weapon_spec.target_flags` and dynamically re-locks `proj.target_id = Some(new_id)`.
    /// If no valid new target is found within `search_radius`, falls back to `Fizzle`.
    RetargetNearest {
        /// Radius around current projectile position to search for a new valid target.
        search_radius: SimScalar,
    },
}

/// Default in-flight missile lifetime timeout in ticks (125 ticks = 5.0 seconds at 25 Hz).
pub const DEFAULT_PROJECTILE_LIFETIME_TICKS: u16 = 5 * crate::TICKS_PER_SECOND;

/// Returns the default projectile flight timeout in simulation ticks (125 ticks = 5.0s at 25 Hz).
#[must_use]
pub const fn default_projectile_lifetime_ticks() -> u16 {
    DEFAULT_PROJECTILE_LIFETIME_TICKS
}

/// What a turret does while its weapon has no target: `StarCraft` II's `CTurret` `Idle` with its
/// `YawIdleRate` (plan `2026-11-05-sc2-deviation-fixes` WP10, B-30). The `SC2Mapster` editor
/// reference (Data/Turrets) defines each value; rates are binary angles per tick. A turret's
/// default position is the hull's facing: no modelled turret sets a `YawStart` with an `Idle`
/// that returns to it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum TurretIdle {
    /// "Stays at its current angle" (`Hold`), in the world frame; every hull weapon.
    #[default]
    Hold,
    /// "Resets to default position" (`Reset`): turns towards the hull's facing by at most `rate`
    /// per tick.
    Reset {
        /// Greatest turn per tick.
        rate: SimAngle,
    },
    /// "Resets to default position if the unit is moving" (`ResetIfMoving`): as `Reset`, on a
    /// tick the unit moved.
    ResetIfMoving {
        /// Greatest turn per tick.
        rate: SimAngle,
    },
    /// "Follows the movement of the unit" (`FollowMovement`): on a tick the unit moved, turns
    /// towards the hull's facing, which follows its movement, by at most `rate` per tick.
    FollowMovement {
        /// Greatest turn per tick.
        rate: SimAngle,
    },
    /// "Rotates continuously" (`Spin`): adds `step` every tick; a step above `DEG_180` is a
    /// clockwise turn (a negative `YawIdleRate`).
    Spin {
        /// Turn per tick, counter-clockwise.
        step: SimAngle,
    },
}

/// Definition of weapon capabilities, firing geometry, and timing envelopes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent authored facts of one weapon (turret, turret lock, turret tracking, attack-order options, channel, suicide, melee), each read by a different rule"
)]
pub struct WeaponSpec {
    /// Descriptive name of the weapon system.
    pub name: String,
    /// Where the weapon is authored on its archetype: its slot and the mode whose override it
    /// is (plan `2026-12-10-weapon-and-ability-range-upgrades` D-2). Set by the unit catalog
    /// when it registers the archetype, so every copy the combat phase steps still knows which
    /// weapon it is; an upgrade that names one weapon (`UpgradeEffect::ModifyWeapon`) matches
    /// it. Catalog data, never authored and not hashed; the default is the archetype's own
    /// [`crate::presentation::WeaponSlot::Primary`].
    #[serde(skip)]
    pub key: crate::presentation::WeaponKey,
    /// Visual style rendered for this weapon attack.
    pub visual_kind: WeaponVisualKind,
    /// Target classification mask (Ground, Air, or Both).
    pub target_flags: AttributeFlags,
    /// Attributes of a target this weapon strikes when ordered but never acquires by itself:
    /// 5.0.14's `AcquireFilters` exclusions beyond its `TargetFilters` (the Baneling's
    /// `VolatileBurst` excludes `Structure`, `liberty` WeaponData:466, :474). Always a subset of
    /// [`Self::target_flags`]; empty, the default, for every weapon whose acquisition admits all it
    /// can strike. An archetype's `AcquireExcluded` autocast lifts it while the unit's switch is on
    /// (plan `2026-12-07-autocast-toggle` A1, D-A1, D-A2).
    #[serde(
        default = "AttributeFlags::empty",
        skip_serializing_if = "AttributeFlags::is_empty"
    )]
    pub acquire_excludes: AttributeFlags,
    /// Minimum firing range (e.g. Siege Tank siege mode min range).
    pub min_range: SimScalar,
    /// Maximum engagement range in world units.
    pub max_range: SimScalar,
    /// `RangeSlop`: how far, in world units, the target may stand beyond the weapon's engagement
    /// band at the release and the swing still discharges (5.0.14 `CWeapon` `RangeSlop`, 1 by
    /// default, `core` WeaponData:13); at least zero. Read only by the release check (plan
    /// `2026-12-13-sc2-ability-mode-and-slop-gaps` D-9, Q0218 U-45).
    pub range_slop: SimScalar,
    /// Engaged arc: the greatest aim error, a half angle in binary units, at which the weapon
    /// keeps firing at the target it is engaged with (`StarCraft` II `Arc` ÷ 2 + `ArcSlop`).
    /// `SimAngle::DEG_180` fires in every direction.
    pub firing_arc: SimAngle,
    /// Acquisition arc: the greatest aim error, a half angle in binary units, at which the
    /// weapon starts on a target it is not engaged with (`StarCraft` II `Arc` ÷ 2). Never wider
    /// than `firing_arc`.
    pub acquire_arc: SimAngle,
    /// Whether weapon rotates independently on a turret mount.
    pub has_turret: bool,
    /// Turret angular rotation speed per tick.
    pub turret_turn_rate: SimAngle,
    /// What the turret does while the weapon has no target; `TurretIdle::Hold` for a hull
    /// weapon.
    pub turret_idle: TurretIdle,
    /// Whether the weapon's unit may move while it attacks (`StarCraft` II's `AllowedMovement`):
    /// a wind-up holds its unit when this is [`AllowedMovement::Stopped`], lets it glide to a stop
    /// when [`AllowedMovement::Slowing`], and leaves it to its order when
    /// [`AllowedMovement::Moving`]; a `Stopped` weapon starts only once its unit is at rest; a
    /// weapon that fires outside an attack order does so while its unit's order walks it only
    /// when it is `Moving` (plan `2026-11-23-turret-wind-up` D-2, D-6; plan
    /// `2026-12-03-slowing-and-no-deceleration` D-5, D-6). Independent of the mount.
    #[serde(default)]
    pub allowed_movement: AllowedMovement,
    /// Whether the weapon stops its unit without deceleration when the unit attacks with it:
    /// `StarCraft` II's `LegacyOptions NoDeceleration`, `false` by default (the unit then
    /// decelerates at its archetype's `deceleration`). Set in 5.0.14 on the SCV's, Probe's and
    /// Drone's weapons (`voidmulti` WeaponData:103, :195, :218), the Mutalisk's (`liberty`
    /// WeaponData:400) and the Baneling's (`liberty` WeaponData:473). Read by the movement phase
    /// when a unit stops to attack inside its weapon's band and while its wind-up runs, and by the
    /// fire gate of [`AllowedMovement::Stopped`] (plan `2026-12-03-slowing-and-no-deceleration`
    /// D-3 to D-6). Independent of the mount and of [`Self::allowed_movement`].
    #[serde(default)]
    pub stops_without_deceleration: bool,
    /// Whether the weapon fires when its unit is in no attack order: the inverse of `StarCraft`
    /// II's `Options OnlyFireWhileInAttackOrder`, which every weapon sets by default (`core`
    /// WeaponData:20), so `false` is the engine default. Such a weapon works against the target
    /// acquisition tracks for it under its unit's other orders (plan `2026-11-23-turret-wind-up`
    /// D-2, D-4).
    #[serde(default)]
    pub fires_outside_attack_order: bool,
    /// Whether the weapon may work against a target other than its unit's attack order's: the
    /// inverse of `StarCraft` II's `Options OnlyFireAtAttackOrderTarget`, which every weapon sets
    /// by default (`core` WeaponData:21), so `false` is the engine default. Inside an attack order
    /// whose target it cannot work against this tick (out of its engagement band, or failing the
    /// weapon filter), such a weapon works against the enemy acquisition chose for it
    /// (`Entity::weapon_target`), while its unit is not walking or the weapon is
    /// [`AllowedMovement::Moving`]; the order's target keeps priority whenever it can be worked
    /// (plan `2026-11-24-fire-rules` D-1, D-4).
    #[serde(default)]
    pub fires_at_other_targets: bool,
    /// Whether the weapon's turret holds still while the weapon fires: `StarCraft` II's
    /// `LegacyOptions LockTurretWhileFiring` (only the Hellion's `InfernalFlameThrower` sets it,
    /// `liberty` WeaponData:590), `false` by default. The turret does not turn from the start of a
    /// swing to the end of its backswing; a new swing that starts out of the backswing ends the
    /// lock. Meaningful only with `has_turret`, which catalog validation requires (plan
    /// `2026-11-24-fire-rules` D-1, D-2).
    #[serde(default)]
    pub locks_turret_while_firing: bool,
    /// Whether the weapon's turret also aims, under any order, at the best enemy this weapon
    /// reaches from where its unit stands, whenever the weapon itself leaves the turret free (no
    /// target, or a target it cannot work this tick); nothing is fired, drawn or charged.
    /// `StarCraft` II 5.0.14 gets this from either of two sources, whose observable is the same:
    /// a hidden second weapon on the same turret, the unsieged Siege Tank's `90mmCannonsFake`
    /// (`Options Hidden 1`, both attack-order options cleared, a `CEffectDamage` without amount;
    /// `balancemulti` WeaponData:7–20, UnitData:1473), whose range, filters and turret equal the
    /// host weapon's; or the weapon itself, when its attack-order options are cleared while its
    /// movement gate blocks its fire as its unit walks, the Immortal's `PhaseDisruptors` and the
    /// Colossus' `ThermalLances` (`voidmulti` WeaponData:205–207, :256–257): their turrets aim at
    /// the nearest enemy in reach while the unit walks and fire once it stops. `false` by
    /// default. Meaningful only with `has_turret`, which catalog validation requires (plan
    /// `2026-11-26-turret-tracking-weapon` D-1, D-7, Amendment 2 D-A1).
    #[serde(default)]
    pub turret_tracks_any_enemy: bool,
    /// Base damage applied per hit.
    pub base_damage: SimScalar,
    /// Bonus damage per strike against each attribute the target has (`AttributeBonus`).
    pub attribute_bonuses: AttributeBonuses,
    /// Number of distinct damage strikes applied per attack cycle (e.g. Zealot = 2).
    pub attacks_count: u8,
    /// Ticks from the release to the first strike of an attack: the first entry of the
    /// `PeriodicPeriodArray` of the weapon's `CEffectCreatePersistent` in `StarCraft` II, which
    /// comes before the first period as well as between periods (the Liberator's
    /// `LiberatorMissileBurstPersistent`, 0.05 Normal s, 1 tick). 0, the engine default, lands
    /// the first strike on the release tick. A delayed first strike is validated when it falls
    /// due, as every later strike is (plan `2026-11-23-strike-delays` D-2).
    pub first_strike_delay_ticks: u16,
    /// Ticks between consecutive strikes of one attack: the later entries of the
    /// `PeriodicPeriodArray` of the weapon's `CEffectCreatePersistent` in `StarCraft` II. Strike
    /// `k` (from 0) lands `first_strike_delay_ticks + k × strike_interval_ticks` ticks after the
    /// release. 0 lands every strike together; a single-strike weapon authors 0.
    pub strike_interval_ticks: u16,
    /// The gaps between consecutive strikes of one attack when they are not equal: `StarCraft`
    /// II's `PeriodicPeriodArray` after its first entry (the Thor's Explosive Payload, 0.125,
    /// 0.25, 0.125 Normal s → 2, 4, 2 ticks). `None`, the default, spaces the strikes evenly by
    /// [`Self::strike_interval_ticks`]. When set, catalog validation requires
    /// `strike_interval_ticks` 0 and exactly `attacks_count − 1` gaps, each at least 1 tick; read
    /// it through [`Self::interval_after`] (plan `2026-12-09-permanent-cloak-and-thor-modes` D-3,
    /// closing plan `2026-11-23-strike-delays` F-2).
    #[serde(default)]
    pub uneven_strike_intervals: Option<StrikeIntervals>,
    /// Greatest centre-to-centre distance, in world units, between attacker and target at which
    /// a strike that lands after the release tick still lands (a `CValidatorLocationCompareRange`
    /// on the strike's effect in `StarCraft` II, such as the Zealot's 2.1). `None`: no distance
    /// condition.
    pub followup_max_distance: Option<SimScalar>,
    /// Whether the burst effect is channeled (`StarCraft` II `CEffectCreatePersistent` flag
    /// `Channeled`): an explicit order that replaces the attacker's orders between two strikes
    /// ends the burst, and its later strikes are lost (Q0058). Meaningful only on a weapon whose
    /// strikes land on separate ticks.
    pub channeled: bool,
    /// Total ticks between consecutive attack cycles (attack period).
    pub period_ticks: u16,
    /// Wind-up delay in ticks before damage is committed (`DamagePoint`).
    pub damage_point_ticks: u16,
    /// Post-shot follow-through animation ticks (can be cancelled by Move).
    pub backswing_ticks: u16,
    /// Least random delay added to each attack's cycle, in ticks; may be negative
    /// (`StarCraft` II `RandomDelayMin`). Each attack draws its delay uniformly from
    /// `random_delay_min..=random_delay_max` with the world's seeded generator.
    pub random_delay_min: SimScalar,
    /// Greatest random delay added to each attack's cycle, in ticks, at least
    /// `random_delay_min` (`StarCraft` II `RandomDelayMax`). Equal bounds add a fixed delay
    /// without a draw.
    pub random_delay_max: SimScalar,
    /// Area-of-effect splash specifications, if applicable.
    pub splash: Option<SplashSpec>,
    /// The missile's speed, world units per tick: its constant speed, or with
    /// [`Self::missile_movers`] its top speed, the greatest `max_speed` of their phases
    /// (validated; plan `2026-11-27-weapon-delivery` D-5). `None`: an instant weapon (hitscan,
    /// beam or melee), which launches no missile.
    pub projectile_speed: Option<SimScalar>,
    /// Weapon class whose `WeaponDamageLevel` upgrades scale this weapon, resolved from its
    /// slug in `assets/catalog/factions.ron`; `None` for a weapon no upgrade scales.
    #[serde(default)]
    pub weapon_class: Option<WeaponClassId>,
    /// Damage increase per upgrade level.
    #[serde(default)]
    pub upgrade_bonus_per_level: SimScalar,
    /// Increase per upgrade level of every attribute bonus that applies to a strike: each
    /// bonus that applies gains this much per level (`StarCraft` II upgrades each
    /// `AttributeBonus` entry of a damage effect, for example `liberty` UpgradeData:679).
    #[serde(default)]
    pub bonus_upgrade_per_level: SimScalar,
    /// Behavior when the target entity becomes unavailable mid-flight.
    #[serde(default)]
    pub target_loss_behavior: ProjectileTargetLossBehavior,
    /// Maximum in-flight lifetime in ticks before missile or seeking mine fuels out and expires (default: 125 = 5.0s at 25 Hz).
    #[serde(default = "default_projectile_lifetime_ticks")]
    pub max_projectile_lifetime_ticks: u16,
    /// If true, firing this weapon causes the attacking unit to detonate and destroy itself (e.g. Baneling).
    #[serde(default)]
    pub suicide_on_attack: bool,
    /// The strike dealt to a structure instead of this weapon's own, if any. `None`, the engine
    /// default, strikes structures like any unit.
    #[serde(default)]
    pub structure_strike: Option<StructureStrike>,
    /// Whether this is a melee weapon (`StarCraft` II `WeaponData` `Options Melee`). Only
    /// reductions of ranged weapons read it: of their range (`RangedWeaponRange`, plan
    /// `2026-11-10-spellcaster-mechanics` D-14) and of their damage
    /// (`StatusSpec::ranged_weapon_damage_delta`).
    #[serde(default)]
    pub melee: bool,
    /// What the weapon's damage shows of its attacker to the player it strikes (plan
    /// `2026-11-23-vision-and-detection` D-4). Omitted, the engine default: a snapshot.
    #[serde(default)]
    pub attack_visibility: AttackVisibility,
    /// What the weapon's missile re-checks about its target in flight (plan
    /// `2026-11-24-weapon-validation` D-1). Omitted, the engine default: both checks. Read only
    /// for a weapon with a `projectile_speed`; catalog validation refuses a non-default value on
    /// an instant weapon.
    #[serde(default)]
    pub missile_validation: MissileValidation,
    /// What the weapon's missile release shows of its attacker to the player whose unit it is
    /// aimed at: `StarCraft` II's `CEffectLaunchMissile` `Visibility` (plan
    /// `2026-11-27-launch-and-spell-visibility` D-1). Omitted, the engine default: a snapshot
    /// (`core` EffectData:102), which no 5.0.14 weapon launch overrides. Read only for a weapon
    /// with a `projectile_speed`; catalog validation refuses a non-default value on an instant
    /// weapon.
    #[serde(default)]
    pub launch_visibility: AttackVisibility,
    /// The movers the weapon's missile may fly: `StarCraft` II's `CEffectLaunchMissile` `Movers`
    /// array, tried in order at the release (plan `2026-11-27-weapon-delivery` D-2). Empty, the
    /// default: the missile flies at the constant `projectile_speed`. Read only for a weapon
    /// with a `projectile_speed`; catalog validation refuses a list on an instant weapon, and
    /// requires the last mover to admit any distance.
    #[serde(default)]
    pub missile_movers: Vec<MissileMover>,
    /// The launch channel this weapon starts instead of striking (`StarCraft` II's
    /// `CEffectCreatePersistent` of `CEffectUseMagazine`; plan `2026-11-28-carrier-interceptors`
    /// D-4). `None`, the default, for every weapon that strikes. A launch weapon deals no damage:
    /// its release spends its unit's hangar, one docked member per try.
    #[serde(default)]
    pub magazine_launch: Option<MagazineLaunch>,
    /// Units this weapon's missile creates where its flight finishes, whether or not its strike
    /// landed (`StarCraft` II's `FinishEffect` of a `CEffectCreateUnit`; plan
    /// `2026-11-28-broodlings` D-4). `None`, the default, for every weapon that creates nothing.
    /// Read only for a weapon with a `projectile_speed`; catalog validation refuses it on an
    /// instant weapon.
    #[serde(default)]
    pub impact_spawn: Option<ImpactSpawn>,
    /// The strafe its unit flies while it attacks with this weapon: `StarCraft` II's
    /// `CWeaponStrafe` (plan `2026-12-03-movement-work-on-solver` D-S1, B-229). `None`, the
    /// default, for every weapon whose unit stands in range to fire. Catalog validation allows it
    /// only on a weapon of an air unit.
    #[serde(default)]
    pub strafe: Option<StrafeSpec>,
    /// The chain of further missiles this weapon's missile starts where it lands: `StarCraft`
    /// II's `CEffectEnumArea` of one unit run by the missile's impact set, launching the next
    /// missile of the chain (the Mutalisk's `GlaiveWurm`; plan `2026-11-05-sc2-deviation-fixes`
    /// `WP8d`, B-20). `None`, the default, for every weapon whose missile ends where it lands.
    /// Catalog validation allows it only on a missile weapon with a constant speed and no area,
    /// impact spawn or launch channel.
    #[serde(default)]
    pub bounce: Option<BounceSpec>,
}

impl WeaponSpec {
    /// Whether every strike of one attack lands on the same tick: a single strike, or a weapon
    /// that authors neither an even interval ([`Self::strike_interval_ticks`] 0) nor uneven gaps
    /// ([`Self::uneven_strike_intervals`]). A delayed first strike
    /// ([`Self::first_strike_delay_ticks`]) does not change it: the volley lands together, later.
    #[must_use]
    pub const fn strikes_land_together(&self) -> bool {
        self.attacks_count < 2
            || (self.strike_interval_ticks == 0 && self.uneven_strike_intervals.is_none())
    }

    /// Ticks from strike `landed` (the 1-based count of strikes of this attack already landed
    /// or lost) to the next one: the uneven gap `landed − 1` when the weapon authors gaps, else
    /// the even [`Self::strike_interval_ticks`] (plan `2026-12-09-permanent-cloak-and-thor-modes`
    /// D-3). The index follows from the hashed pending-strike count, so the pending burst keeps
    /// no index of its own. A count outside the authored gaps (only a weapon that changed under
    /// a running burst) reads the nearest authored gap.
    #[must_use]
    pub fn interval_after(&self, landed: u8) -> u16 {
        self.uneven_strike_intervals
            .map_or(self.strike_interval_ticks, |gaps| gaps.after(landed))
    }
}

/// The greatest number of gaps an uneven burst may author: one less than the greatest
/// `attacks_count` of any 5.0.14 burst the roster models (the Carrier analogue's salvo of 8).
pub const MAX_UNEVEN_STRIKE_GAPS: usize = 7;

/// The gaps between a burst's strikes when they are not equal: `StarCraft` II's
/// `PeriodicPeriodArray` after its first entry (the Thor's Explosive Payload 0.125, 0.25, 0.125
/// Normal s → 2, 4, 2 ticks). Gap `i` (from 0) is the ticks between strike `i + 1` and strike
/// `i + 2`; there are 1 to [`MAX_UNEVEN_STRIKE_GAPS`] gaps (plan
/// `2026-12-09-permanent-cloak-and-thor-modes` D-3).
// PERFORMANCE RATIONALE:
// Why: every `WeaponSpec` is cloned into each projectile and pending shot and hashed there; a
//      `Vec` would allocate per shot and per clone in the hottest combat path.
// What: a fixed inline array of ticks with an explicit length; entries past the length are 0.
// Trade-off: a hard cap of 7 gaps, enforced by catalog validation with a field refusal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct StrikeIntervals {
    /// Count of authored gaps, 1 to [`MAX_UNEVEN_STRIKE_GAPS`].
    len: u8,
    /// The gaps in ticks; entries at `len` and beyond are 0.
    ticks: [u16; MAX_UNEVEN_STRIKE_GAPS],
}

impl StrikeIntervals {
    /// The gaps `gaps`, in ticks and in order; `None` for an empty list or one longer than
    /// [`MAX_UNEVEN_STRIKE_GAPS`]. Gaps of 0 are kept: catalog validation refuses them.
    #[must_use]
    pub fn from_ticks(gaps: &[u16]) -> Option<Self> {
        if gaps.is_empty() || gaps.len() > MAX_UNEVEN_STRIKE_GAPS {
            return None;
        }
        let mut ticks = [0; MAX_UNEVEN_STRIKE_GAPS];
        ticks[..gaps.len()].copy_from_slice(gaps);
        let len = u8::try_from(gaps.len()).ok()?;
        Some(Self { len, ticks })
    }

    /// The authored gaps in ticks, in order.
    #[must_use]
    pub fn gaps(&self) -> &[u16] {
        self.ticks
            .get(..usize::from(self.len))
            .unwrap_or(&self.ticks)
    }

    /// Ticks from the first strike to the last: the sum of the gaps.
    #[must_use]
    pub fn span(&self) -> u32 {
        self.gaps().iter().map(|&gap| u32::from(gap)).sum()
    }

    /// The gap after strike `landed` (1-based): gap `landed − 1`, clamped to the authored gaps.
    #[must_use]
    pub fn after(&self, landed: u8) -> u16 {
        let gaps = self.gaps();
        let index = usize::from(landed.saturating_sub(1)).min(gaps.len().saturating_sub(1));
        gaps.get(index).copied().unwrap_or(0)
    }
}

/// Most bounces one chain may make, which bounds the units a chain remembers (plan
/// `2026-11-05-sc2-deviation-fixes` `WP8d`). The 5.0.14 glaive makes two.
pub const MAX_BOUNCE_STEPS: usize = 8;

/// A weapon missile's bounce chain (plan `2026-11-05-sc2-deviation-fixes` `WP8d`, B-20): the
/// Mutalisk's `GlaiveWurmS1` and `GlaiveWurmS2` sets (`liberty` EffectData:2189–2226), each a
/// damage effect on the struck unit and a `CEffectEnumArea` of `MaxCount 1` that launches the
/// next missile.
///
/// Where a missile of the chain lands, on its target or, its target lost, on the point it flew
/// to, it searches `search_radius` world units around that point for one enemy the weapon's
/// filters admit (seen, targetable, its attributes in the weapon's target flags, on any plane
/// and any cliff level), never one the chain was already aimed at (`ExcludeArray Target` and
/// `Outer`), reaching a unit whose edge lies within the radius (owner answer Q0063). The nearest
/// by that edge distance, then the lowest `EntityId`, is chosen (the data leave the order of an
/// unsorted search unstated; plan Amendment 29 D-8d-1). The next missile leaves the landing point
/// at once, flies the weapon's `projectile_speed` and strikes once with its step's damage. The
/// chain ends after the last step or when the search finds nothing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BounceSpec {
    /// Radius of each bounce's search around the landing point, world units (`AreaArray
    /// Radius`), in `(0, 16]`.
    pub search_radius: SimScalar,
    /// The bounces in order, 1 to [`MAX_BOUNCE_STEPS`]: step `k` (from 0) is the missile
    /// launched by the `k + 1`-th landing of the chain.
    pub steps: Vec<BounceStep>,
}

/// One bounce of a chain: its own damage effect (`GlaiveWurmU2`, `GlaiveWurmU3`), which takes
/// the struck unit's armour like any strike and carries no attribute bonus, unit stat bonus or
/// weapon-hit effect of the weapon's own strike.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct BounceStep {
    /// Damage of the bounce's one strike before armour and upgrades (`Amount`), at least 0.
    pub damage: SimScalar,
    /// Damage the bounce gains per level of the weapon's class (`UpgradeData`
    /// `Effect,<damage>,Amount`), at least 0.
    pub upgrade_per_level: SimScalar,
}

/// How a strafing weapon's unit flies its passes (plan `2026-12-03-movement-work-on-solver`
/// D-S1, D-S2): `StarCraft` II's `CWeaponStrafe` loiter radii (`core` WeaponData:40-44, the
/// defaults 4 and 2 that the Interceptor's `InterceptorBeam` keeps). Both are world units
/// measured edge to edge, as weapon ranges are.
///
/// A pass flies at the target until the edge separation falls to `loiter_inner_radius`, then
/// on through it to a point `loiter_radius` beyond it (edge to edge, along the approach), and
/// turns back. Catalog validation keeps `0 < loiter_inner_radius <= loiter_radius`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct StrafeSpec {
    /// How far beyond the target, edge to edge in world units, a pass flies before it turns
    /// back (`LoiterRadius`).
    pub loiter_radius: SimScalar,
    /// The edge separation, world units, at which an approaching pass fixes its exit point and
    /// flies on through the target (`LoiterInnerRadius`; plan Amendment 1 item 1 records the
    /// minor deviation from the editor's turn-start reading).
    pub loiter_inner_radius: SimScalar,
}

/// What a weapon's finishing missile creates (plan `2026-11-28-broodlings` D-4): `StarCraft` II's
/// `CEffectCreateUnit` (`SpawnUnit`, `SpawnCount`, `SpawnRange`), the timed life its spawn effect
/// applies and the order its `CEffectIssueOrder` gives. The catalog resolves the authored unit
/// slug to its id once at load.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImpactSpawn {
    /// The archetype created.
    pub unit: crate::ids::UnitTypeId,
    /// Units created per strike the missile carries, at least 1 (`SpawnCount`).
    pub per_strike: u8,
    /// World units around the finish point searched for a place valid for the created unit's
    /// movement layer (`SpawnRange`); 0 searches the finish point alone.
    pub search_range: SimScalar,
    /// The timed life each created unit gets; `None` for a unit that lives until killed.
    pub timed_life: Option<TimedLifeSpec>,
    /// The first order each created unit gets.
    pub order: SpawnOrder,
}

/// The first order of a unit a finishing missile creates (plan `2026-11-28-broodlings` D-4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SpawnOrder {
    /// Attack the missile's target if it still lives and the created unit may attack it, else
    /// attack-move to the finish point (`StarCraft` II's `attack` on `TargetUnitOrPoint`).
    AttackTargetOrPoint,
}

/// How a created unit's clock is set (plan `2026-11-28-broodlings` D-5): `StarCraft` II's
/// `TimedLife` behaviours, whose expiry kills with no damage source and no kill credit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimedLifeSpec {
    /// Ticks of life (`Duration`).
    pub ticks: u16,
    /// Up to this many ticks added, drawn uniformly from 0 to it inclusive from the world's
    /// seeded generator (`DurationRandomMax`); 0 draws nothing.
    pub random_extra_ticks: u16,
}

/// How a launch weapon's release spends its unit's hangar (plan `2026-11-28-carrier-interceptors`
/// D-4): `StarCraft` II's channelled persistent that runs the hangar's `CEffectUseMagazine` a
/// number of times (`PeriodCount`, `PeriodicPeriodArray`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MagazineLaunch {
    /// Launch tries per release (`PeriodCount`), at least 1. A try with no docked member
    /// launches nothing but is spent.
    pub tries: u8,
    /// Ticks between tries (`PeriodicPeriodArray`), at least 1; the first try is on the release
    /// tick.
    pub interval_ticks: u16,
}

/// One entry of a missile launch's `Movers` array (`StarCraft` II `CEffectLaunchMissile`): the
/// speed phases a missile flies when the distance at its release is at most `up_to_range`
/// (plan `2026-11-27-weapon-delivery` D-2). A missile chooses its mover once, at the release.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MissileMover {
    /// Greatest edge-to-edge distance, world units, between attacker and target at the release
    /// for which this mover is chosen (`IfRangeLTE`, inclusive): the centre distance less both
    /// collision radii, as the weapon's range check measures it. `None` admits any distance and
    /// is allowed only on the last mover.
    pub up_to_range: Option<SimScalar>,
    /// The mover's `MotionPhases`, flown in order; at least one.
    pub phases: Vec<MissilePhase>,
}

/// One `MotionPhases` entry of a missile mover: its speed profile (plan
/// `2026-11-27-weapon-delivery` D-2, D-3) and its path's shape in the plane (plan
/// `2026-11-27-missile-throws-and-escorts` D-1): a `Throw` phase flies a straight line fixed at
/// the release ([`Self::throw`]); a `Guidance` phase homes on the target, at once or turning at
/// most [`Self::turn_rate`] per tick. Heights and gravity stay out of the 2D flight.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MissilePhase {
    /// Speed the phase starts at, world units per tick (`Speed`); `None` carries the speed the
    /// missile has when the phase starts (zero on the first phase).
    pub speed: Option<SimScalar>,
    /// Change of speed per tick, world units per tick squared (`Acceleration`); not negative.
    pub acceleration: SimScalar,
    /// Greatest speed in the phase, world units per tick (`MaxSpeed`); positive. A speed
    /// carried in above it drops to it on the phase's first tick.
    pub max_speed: SimScalar,
    /// Where the phase ends and the next begins (`Outro`, plan `2026-11-28-missile-movers-b52`
    /// D-2): `None` on the last phase and only there.
    pub ends: Option<PhaseEnd>,
    /// The straight line this phase flies instead of homing (`StarCraft` II's `Throw` driver;
    /// plan `2026-11-27-missile-throws-and-escorts` D-1). `None`, the default, is guidance.
    /// Catalog validation gives a throw phase a `Flown` end and never makes it the last phase.
    #[serde(default)]
    pub throw: Option<ThrowSpec>,
    /// Greatest turn of a guidance phase's heading per tick, a binary angle (`YawPitchRoll`,
    /// degrees per Normal second times 0.056, converted); `None`, the default, re-aims at the
    /// target every tick. Catalog validation refuses it on a throw phase and keeps it below
    /// 180° per tick.
    #[serde(default)]
    pub turn_rate: Option<SimAngle>,
}

/// A throw's direction in the release's frame, whose forward is the bearing from the launch
/// point to the target at the release (plan `2026-11-27-missile-throws-and-escorts` D-1, D-2),
/// resolved once at catalog load in fixed point from `StarCraft` II's `ThrowVector` (local
/// axes: −y forward, +z up) and its `ThrowBandYaw` / `ThrowBandPitch`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThrowSpec {
    /// Yaw from forward, a binary angle, counter-clockwise positive (`atan2(x, −y)` of
    /// `ThrowVector`).
    pub yaw: SimAngle,
    /// Horizontal share of the path flown, the cosine of the vector's elevation, in (0, 1]: a
    /// tick that covers `step` of path moves the missile `step × horizontal` in the plane.
    pub horizontal: SimScalar,
    /// A yaw drawn per missile in place of [`Self::yaw`]: a magnitude between the band's bounds
    /// on a side drawn at random (`ThrowBandYaw`). `None` without a band.
    pub yaw_band: Option<AngleBand>,
    /// An elevation drawn per missile in place of the vector's, up or down
    /// (`ThrowBandPitch`); its cosine replaces [`Self::horizontal`]. `None` without a band.
    pub pitch_band: Option<AngleBand>,
    /// The vertical share of the path, the sine of the vector's elevation; presentation only,
    /// never read by the flight.
    pub rise: SimScalar,
    /// The phase's `Gravity`, world units per tick squared; presentation only, never read by
    /// the flight.
    pub gravity: SimScalar,
}

impl ThrowSpec {
    /// Whether the throw draws its direction per missile (a yaw or a pitch band).
    #[must_use]
    pub const fn is_banded(&self) -> bool {
        self.yaw_band.is_some() || self.pitch_band.is_some()
    }
}

/// An angle band (plan `2026-11-27-missile-throws-and-escorts` D-1): magnitudes from `inner` to
/// `outer` inclusive, binary angles, on either side of the core axis.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct AngleBand {
    /// Smallest magnitude, a binary angle above zero.
    pub inner: SimAngle,
    /// Largest magnitude, a binary angle at least `inner` and at most 90°.
    pub outer: SimAngle,
}

/// The end of a missile phase: `StarCraft` II's `Outro`, whose sign picks the reference point
/// ("source-relative outros are positive and target-relative outros are negative"; plan
/// `2026-11-28-missile-movers-b52` D-2). Its value is positive, in world units.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PhaseEnd {
    /// The phase ends once the missile has flown this path since its release, world units (a
    /// positive `Outro`; the midpoint of its blend, plan `2026-11-27-weapon-delivery` D-3).
    Flown(SimScalar),
    /// The phase ends once the missile's remaining path to its impact is at most this many world
    /// units (a negative `Outro`, its magnitude). The remaining path is the centre distance to the
    /// aim point less the target's radius, the quantity the impact test reads.
    Remaining(SimScalar),
}

/// What a weapon's missile re-checks about its target in flight: `StarCraft` II's
/// `CEffectLaunchMissile` flags (`core` EffectData:95–109). A check that fails makes the
/// missile lose its target, and `target_loss_behavior` decides what it does then.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MissileValidation {
    /// `ValidateWeapon` (:101): the target must keep passing the weapon's filters (alive,
    /// unloaded, vulnerable, seen and, if concealed, detected). `false`: only its existence
    /// is followed, and the filters are checked at impact instead.
    pub weapon: bool,
    /// `ValidateTeleport` (:100): a target that teleports after the launch is lost.
    pub teleport: bool,
}

impl Default for MissileValidation {
    /// The engine default of every `CEffectLaunchMissile`: both checks on.
    fn default() -> Self {
        Self {
            weapon: true,
            teleport: true,
        }
    }
}

/// What an effect shows of its caster to the player it is aimed at or strikes: `StarCraft` II's
/// `Visibility` of `CEffectDamage` (`core` EffectData:62) and of `CEffectLaunchMissile` (`core`
/// EffectData:102), both `Snapshot` by default. A weapon carries one for its damage
/// ([`WeaponSpec::attack_visibility`]) and one for its missile's release
/// ([`WeaponSpec::launch_visibility`]); a spell's damage and missile nodes carry their own (plan
/// `2026-11-27-launch-and-spell-visibility` D-1). The caster is the attacker or the spell's
/// casting unit.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum AttackVisibility {
    /// A snapshot in fog and on the minimap, never a target (the engine default). The player
    /// struck or aimed at keeps a still image of the caster where it acted from, never a target,
    /// until it sees that spot or the caster (plan `2026-11-24-attacker-snapshot` D-2), and at
    /// most `units.ron`'s `attack_snapshot_cap_ticks` after the strike, launch or spell damage
    /// that made it (plan Amendment 1). The minimap half waits for a minimap (B-204).
    #[default]
    Snapshot,
    /// The caster becomes visible, and so targetable, to the owner of each unit struck or aimed
    /// at for `reveal_ticks` (`AttackReveal`, `core` BehaviorData:237–240, 3 Normal s).
    Visible {
        /// How long one effect reveals the caster, in whole ticks.
        reveal_ticks: u16,
    },
    /// Nothing is shown.
    Hidden,
}

/// Whether a weapon's unit may move while it attacks: `StarCraft` II's `CWeapon`
/// `AllowedMovement` (plan `2026-11-23-turret-wind-up` D-1).
///
/// No `CWeapon` default names a value, so a weapon that names none has the engine's default, a
/// unit that stands to fire. Whether the weapon sits on a turret plays no part: the mount says
/// how a weapon aims, this says whether its unit may be moving when it fires.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum AllowedMovement {
    /// The unit stands to fire (no `AllowedMovement`, the engine default): its swing starts only
    /// once its own motion has come to rest, and its wind-up holds it (D-5, D-6 of plan
    /// `2026-12-03-slowing-and-no-deceleration`).
    #[default]
    Stopped,
    /// The unit may still be decelerating when it fires (`Slowing`): its swing may start while
    /// it glides to a stop, and its wind-up lets the glide go on at its deceleration, though its
    /// order does not walk it (plan `2026-12-03-slowing-and-no-deceleration` D-5, D-6).
    Slowing,
    /// The unit fires while it moves (`Moving`): its wind-up does not hold it.
    Moving,
}

/// The strike a weapon deals to a structure in place of its usual one.
///
/// `StarCraft` II gives some weapons a separate damage effect whose search filter requires
/// `Structure`, while the usual effect excludes it: the Baneling's `VolatileBurstU2` (80, +5 a
/// level, `ArmorReduction` 0; `liberty` EffectData:1058-1063, UpgradeData:505) beside
/// `VolatileBurstU` (bug B-82). A structure struck by such a weapon takes this damage, with no
/// attribute bonus, instead of the weapon's base damage and bonuses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct StructureStrike {
    /// Damage per strike to a structure, in hit points.
    pub damage: SimScalar,
    /// Damage added per level of the weapon's damage upgrade, in hit points.
    pub upgrade_per_level: SimScalar,
    /// If true, neither life nor shield armour reduces it (`ArmorReduction` 0).
    pub ignores_armor: bool,
}

#[cfg(test)]
mod tests {
    use super::{
        Attribute, AttributeBonuses, AttributeFlags, SimAngle, SimScalar, SimVec2, SplashArc,
        SplashCliff, SplashImpact, SplashLine, SplashLineAxis, SplashLineOrigin, SplashShape,
        SplashSpec, SplashZone,
    };

    /// A one-zone splash of radius 2 shaped `shape`.
    fn shaped(shape: SplashShape) -> SplashSpec {
        SplashSpec {
            requires_weapon_range: false,
            zones: vec![SplashZone {
                radius: SimScalar::from_i32(2),
                fraction: SimScalar::ONE,
            }],
            shape,
            friendly_fire: false,
            offset_by_unit_radius: false,
            impact: SplashImpact::Target,
            target_radius_below: None,
            cliff: SplashCliff::Same,
            strike_target_on_other_level: false,
        }
    }

    /// An arc of `degrees` in all (`AreaArray` `Arc`).
    fn arc(degrees: i32) -> SplashSpec {
        shaped(SplashShape::Arc(SplashArc {
            half_angle: SimAngle::from_degrees(degrees / 2),
        }))
    }

    fn sv(x: f64, y: f64) -> SimVec2 {
        SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(y))
    }

    /// `actual` lies within 2⁻²⁰ world units of `expected`.
    fn near(actual: Option<SimScalar>, expected: f32) -> bool {
        actual.is_some_and(|value| (value.to_f32() - expected).abs() < 1.0e-5)
    }

    #[test]
    fn b19_a_circle_and_a_line_reach_by_the_edge_distance() {
        let east = sv(1.0, 0.0);
        let radius = SimScalar::HALF;
        for splash in [
            shaped(SplashShape::Circle),
            shaped(SplashShape::Line(SplashLine {
                count: None,
                origin: SplashLineOrigin::Target,
                axis: SplashLineAxis::Along,
                offsets: vec![SimScalar::ZERO],
                period_ticks: 0,
            })),
        ] {
            // Behind, beside and ahead alike: the edge distance, never below zero.
            assert!(near(
                splash.reach_distance(SimVec2::ZERO, east, sv(-3.0, 0.0), radius),
                2.5
            ));
            assert!(near(
                splash.reach_distance(SimVec2::ZERO, east, sv(0.0, 2.0), radius),
                1.5
            ));
            assert_eq!(
                splash.reach_distance(SimVec2::ZERO, east, sv(0.25, 0.0), radius),
                Some(SimScalar::ZERO)
            );
        }
    }

    #[test]
    fn b19_an_arc_reaches_a_centre_inside_its_wedge_by_the_edge_distance() {
        let east = sv(1.0, 0.0);
        let radius = SimScalar::HALF;
        let half_disc = arc(180);
        assert!(near(
            half_disc.reach_distance(SimVec2::ZERO, east, sv(2.0, 0.0), radius),
            1.5
        ));
        // 60° off the facing lies inside 180° and outside 45°.
        let (cos, sin) = (0.5, 3.0_f64.sqrt() / 2.0);
        let bearing = sv(2.0 * cos, 2.0 * sin);
        assert!(near(
            half_disc.reach_distance(SimVec2::ZERO, east, bearing, radius),
            1.5
        ));
        assert_ne!(
            arc(45).reach_distance(SimVec2::ZERO, east, bearing, radius),
            Some(SimScalar::from_num(1.5))
        );
        // A disc over the apex is at distance zero from any side.
        assert_eq!(
            arc(45).reach_distance(SimVec2::ZERO, east, sv(-0.25, 0.0), radius),
            Some(SimScalar::ZERO)
        );
    }

    #[test]
    fn b19_an_arc_reaches_a_disc_outside_its_wedge_where_the_disc_meets_a_boundary_ray() {
        let east = sv(1.0, 0.0);
        let radius = SimScalar::HALF;
        let half_disc = arc(180);
        // Centre 0.3 behind the diameter, 1.5 to the side: the disc meets the +y ray in a chord
        // whose near end lies 1.5 − √(0.25 − 0.09) = 1.1 from the apex.
        assert!(near(
            half_disc.reach_distance(SimVec2::ZERO, east, sv(-0.3, 1.5), radius),
            1.1
        ));
        assert!(near(
            half_disc.reach_distance(SimVec2::ZERO, east, sv(-0.3, -1.5), radius),
            1.1
        ));
        // Wholly behind the diameter: no point of the disc lies in the half plane ahead.
        assert_eq!(
            half_disc.reach_distance(SimVec2::ZERO, east, sv(-0.6, 1.0), radius),
            None
        );
        assert_eq!(
            half_disc.reach_distance(SimVec2::ZERO, east, sv(-3.0, 0.0), radius),
            None
        );
        // A 90° arc: the ray at +45°; a centre at bearing 90°, 2 out, lies √2 from the ray,
        // farther than its radius.
        assert_eq!(
            arc(90).reach_distance(SimVec2::ZERO, east, sv(0.0, 2.0), radius),
            None
        );
        // The same arc turned to face north reaches it by its edge.
        assert!(near(
            arc(90).reach_distance(SimVec2::ZERO, sv(0.0, 1.0), sv(0.0, 2.0), radius),
            1.5
        ));
    }

    #[test]
    fn b19_an_arc_without_a_facing_reaches_as_a_circle() {
        let radius = SimScalar::HALF;
        assert!(near(
            arc(90).reach_distance(SimVec2::ZERO, SimVec2::ZERO, sv(-2.0, 0.0), radius),
            1.5
        ));
    }

    #[test]
    fn b19_an_arc_searches_once_at_the_impact() {
        let mut points = Vec::new();
        arc(180).search_points((sv(0.0, 0.0), sv(3.0, 0.0), sv(1.0, 0.0)), 0, &mut points);
        assert_eq!(points, vec![sv(3.0, 0.0)]);
        assert!(arc(180)
            .line_frame(sv(0.0, 0.0), sv(3.0, 0.0), sv(1.0, 0.0))
            .is_none());
    }

    #[test]
    fn every_attribute_has_its_own_flag_in_declaration_order() {
        let mut seen = AttributeFlags::empty();
        for (position, attribute) in Attribute::ALL.into_iter().enumerate() {
            assert_eq!(attribute.index(), position, "{attribute:?}");
            assert!(
                !seen.intersects(attribute.flag()),
                "{attribute:?} repeats a flag"
            );
            seen |= attribute.flag();
        }
        assert_eq!(seen, AttributeFlags::all());
    }

    #[test]
    fn bonuses_apply_once_per_attribute_the_target_has() {
        let six = SimScalar::from_i32(6);
        let ten = SimScalar::from_i32(10);
        let bonuses = AttributeBonuses::NONE
            .with(Attribute::Massive, six)
            .with(Attribute::Armored, ten);
        assert_eq!(bonuses.get(Attribute::Massive), six);
        assert_eq!(bonuses.get(Attribute::Light), SimScalar::ZERO);
        let sum = |flags| bonuses.against(flags).fold(SimScalar::ZERO, |a, b| a + b);
        assert_eq!(sum(AttributeFlags::MASSIVE), six);
        assert_eq!(
            sum(AttributeFlags::ARMORED | AttributeFlags::MASSIVE),
            six + ten
        );
        assert_eq!(sum(AttributeFlags::LIGHT), SimScalar::ZERO);
        assert_eq!(
            AttributeBonuses::NONE
                .against(AttributeFlags::all())
                .count(),
            0
        );
    }

    #[test]
    fn splash_fraction_is_the_innermost_reaching_zones() {
        let zone = |radius: i32, quarters: i32| SplashZone {
            radius: SimScalar::from_i32(radius),
            fraction: SimScalar::from_i32(quarters) / SimScalar::from_i32(4),
        };
        let splash = SplashSpec {
            requires_weapon_range: false,
            zones: vec![zone(1, 4), zone(3, 1)],
            shape: SplashShape::Circle,
            friendly_fire: false,
            offset_by_unit_radius: false,
            impact: SplashImpact::Target,
            target_radius_below: None,
            cliff: SplashCliff::Same,
            strike_target_on_other_level: false,
        };
        assert_eq!(splash.fraction_at(SimScalar::ZERO), Some(SimScalar::ONE));
        assert_eq!(splash.fraction_at(SimScalar::ONE), Some(SimScalar::ONE));
        assert_eq!(
            splash.fraction_at(SimScalar::from_i32(2)),
            Some(SimScalar::from_i32(1) / SimScalar::from_i32(4))
        );
        assert_eq!(splash.fraction_at(SimScalar::from_i32(4)), None);
        assert_eq!(splash.reach(), SimScalar::from_i32(3));
        let empty = SplashSpec {
            requires_weapon_range: false,
            zones: Vec::new(),
            shape: SplashShape::Circle,
            friendly_fire: false,
            offset_by_unit_radius: false,
            impact: SplashImpact::Target,
            target_radius_below: None,
            cliff: SplashCliff::Same,
            strike_target_on_other_level: false,
        };
        assert_eq!(empty.fraction_at(SimScalar::ZERO), None);
        assert_eq!(empty.reach(), SimScalar::ZERO);
    }

    #[test]
    fn b18_search_points_follow_the_shape() {
        let v = |x: i32, y: i32| SimVec2::new(SimScalar::from_i32(x), SimScalar::from_i32(y));
        let line = |origin, axis| SplashSpec {
            requires_weapon_range: false,
            zones: vec![SplashZone {
                radius: SimScalar::HALF,
                fraction: SimScalar::ONE,
            }],
            shape: SplashShape::Line(SplashLine {
                count: None,
                origin,
                axis,
                offsets: vec![SimScalar::from_i32(-1), SimScalar::from_i32(2)],
                period_ticks: 0,
            }),
            friendly_fire: false,
            offset_by_unit_radius: false,
            impact: SplashImpact::Target,
            target_radius_below: None,
            cliff: SplashCliff::Same,
            strike_target_on_other_level: false,
        };
        let (attacker, impact, east) = (v(0, 0), v(5, 0), v(1, 0));
        let mut points = vec![v(9, 9)];
        let circle = SplashSpec {
            shape: SplashShape::Circle,
            ..line(SplashLineOrigin::Target, SplashLineAxis::Along)
        };
        circle.search_points((attacker, impact, east), 0, &mut points);
        assert_eq!(points, vec![impact]);
        line(SplashLineOrigin::Attacker, SplashLineAxis::Along).search_points(
            (attacker, impact, east),
            0,
            &mut points,
        );
        assert_eq!(points, vec![v(-1, 0), v(2, 0)]);
        line(SplashLineOrigin::Target, SplashLineAxis::Across).search_points(
            (attacker, impact, east),
            0,
            &mut points,
        );
        assert_eq!(points, vec![v(5, -1), v(5, 2)]);
    }

    /// Plan `2026-11-23-splash-centres` D-1, D-3: a splash written without the two fields is
    /// centred on its target and always opens, the engine defaults.
    #[test]
    fn a_splash_defaults_to_its_target_and_no_condition() -> Result<(), ron::error::SpannedError> {
        assert_eq!(SplashImpact::default(), SplashImpact::Target);
        let splash: SplashSpec = ron::from_str("(zones: [])")?;
        assert_eq!(splash.impact, SplashImpact::Target);
        assert_eq!(splash.target_radius_below, None);
        Ok(())
    }

    /// Plan `2026-11-23-splash-cliff-levels` D-1, D-3: a splash written without the two cliff
    /// fields keeps to its search point's level (`SameCliff 1`, the default of every
    /// `CEffectDamage`) and strikes no target across a cliff.
    #[test]
    fn a_splash_defaults_to_its_level_and_no_other_level_strike(
    ) -> Result<(), ron::error::SpannedError> {
        assert_eq!(SplashCliff::default(), SplashCliff::Same);
        let splash: SplashSpec = ron::from_str("(zones: [])")?;
        assert_eq!(splash.cliff, SplashCliff::Same);
        assert!(!splash.strike_target_on_other_level);
        let splash: SplashSpec =
            ron::from_str("(zones: [], cliff: Any, strike_target_on_other_level: true)")?;
        assert_eq!(splash.cliff, SplashCliff::Any);
        assert!(splash.strike_target_on_other_level);
        Ok(())
    }

    /// Plan `2026-11-23-vision-and-detection` D-4: an omitted attack visibility reads as the
    /// engine default, a snapshot; the visible case carries its reveal in whole ticks.
    #[test]
    fn attack_visibility_defaults_to_a_snapshot_and_reads_its_cases(
    ) -> Result<(), ron::error::SpannedError> {
        use super::AttackVisibility;
        assert_eq!(AttackVisibility::default(), AttackVisibility::Snapshot);
        let visible: AttackVisibility = ron::from_str("Visible(reveal_ticks: 54)")?;
        assert_eq!(visible, AttackVisibility::Visible { reveal_ticks: 54 });
        let hidden: AttackVisibility = ron::from_str("Hidden")?;
        assert_eq!(hidden, AttackVisibility::Hidden);
        Ok(())
    }
    /// Plan `2026-11-24-weapon-validation` D-1: an omitted missile validation reads as the engine
    /// default, both checks on (`CEffectLaunchMissile`, `core` EffectData:100–101); an authored
    /// row reads each flag as written.
    #[test]
    fn missile_validation_defaults_to_both_checks_and_reads_both_cases(
    ) -> Result<(), ron::error::SpannedError> {
        use super::MissileValidation;
        let both = MissileValidation {
            weapon: true,
            teleport: true,
        };
        assert_eq!(MissileValidation::default(), both);
        let at_impact: MissileValidation = ron::from_str("(weapon: false, teleport: true)")?;
        assert_eq!(
            at_impact,
            MissileValidation {
                weapon: false,
                teleport: true,
            }
        );
        let follows_teleports: MissileValidation =
            ron::from_str("(weapon: true, teleport: false)")?;
        assert_eq!(
            follows_teleports,
            MissileValidation {
                weapon: true,
                teleport: false,
            }
        );
        Ok(())
    }

    /// A missile weapon with every field set, for the RON round trips below.
    fn missile_weapon() -> super::WeaponSpec {
        use super::{
            AllowedMovement, AttackVisibility, MissileValidation, ProjectileTargetLossBehavior,
            TurretIdle, WeaponSpec,
        };
        use super::{SimAngle, WeaponVisualKind};
        WeaponSpec {
            key: crate::presentation::WeaponKey::default(),
            name: "scratch missile".to_owned(),
            visual_kind: WeaponVisualKind::Projectile,
            target_flags: AttributeFlags::all(),
            acquire_excludes: AttributeFlags::STRUCTURE,
            min_range: SimScalar::ZERO,
            max_range: SimScalar::from_i32(6),
            range_slop: SimScalar::ONE,
            firing_arc: SimAngle::PI,
            acquire_arc: SimAngle::ZERO,
            has_turret: false,
            turret_turn_rate: SimAngle::ZERO,
            turret_idle: TurretIdle::Hold,
            allowed_movement: AllowedMovement::default(),
            stops_without_deceleration: false,
            fires_outside_attack_order: false,
            fires_at_other_targets: false,
            locks_turret_while_firing: false,
            turret_tracks_any_enemy: false,
            base_damage: SimScalar::from_i32(10),
            attribute_bonuses: AttributeBonuses::NONE,
            attacks_count: 1,
            first_strike_delay_ticks: 0,
            strike_interval_ticks: 0,
            uneven_strike_intervals: None,
            followup_max_distance: None,
            channeled: false,
            period_ticks: 25,
            damage_point_ticks: 3,
            backswing_ticks: 9,
            random_delay_min: SimScalar::ZERO,
            random_delay_max: SimScalar::ZERO,
            splash: None,
            projectile_speed: Some(SimScalar::ONE),
            weapon_class: None,
            upgrade_bonus_per_level: SimScalar::ZERO,
            bonus_upgrade_per_level: SimScalar::ZERO,
            target_loss_behavior: ProjectileTargetLossBehavior::Fizzle,
            max_projectile_lifetime_ticks: 125,
            suicide_on_attack: false,
            structure_strike: None,
            melee: false,
            attack_visibility: AttackVisibility::Snapshot,
            missile_validation: MissileValidation::default(),
            launch_visibility: AttackVisibility::Snapshot,
            missile_movers: Vec::new(),
            magazine_launch: None,
            impact_spawn: None,
            strafe: None,
            bounce: None,
        }
    }

    /// Plan `2026-11-28-carrier-interceptors` D-4: a weapon that leaves its magazine launch out
    /// strikes (`None`); an authored launch reads its tries and interval.
    #[test]
    fn magazine_launch_defaults_to_none_and_reads_its_fields(
    ) -> Result<(), Box<dyn std::error::Error>> {
        use super::{MagazineLaunch, WeaponSpec};
        let text = ron::to_string(&missile_weapon())?;
        let field = "magazine_launch:None";
        assert!(text.contains(field), "premise: the field is written");
        let omitted: WeaponSpec = ron::from_str(&text.replace(&format!(",{field}"), ""))?;
        assert_eq!(omitted.magazine_launch, None);
        let read: WeaponSpec = ron::from_str(
            &text.replace(field, "magazine_launch:Some((tries:8,interval_ticks:7))"),
        )?;
        assert_eq!(
            read.magazine_launch,
            Some(MagazineLaunch {
                tries: 8,
                interval_ticks: 7
            })
        );
        Ok(())
    }

    /// Plan `2026-11-28-broodlings` D-4, D-5: a weapon that leaves its impact spawn out creates
    /// nothing (`None`); an authored spawn reads its unit, count, search range, timed life and
    /// order.
    #[test]
    fn impact_spawn_defaults_to_none_and_reads_its_fields() -> Result<(), Box<dyn std::error::Error>>
    {
        use super::{ImpactSpawn, SpawnOrder, TimedLifeSpec, WeaponSpec};
        use crate::ids::UnitTypeId;
        let text = ron::to_string(&missile_weapon())?;
        let field = "impact_spawn:None";
        assert!(text.contains(field), "premise: the field is written");
        let omitted: WeaponSpec = ron::from_str(&text.replace(&format!(",{field}"), ""))?;
        assert_eq!(omitted.impact_spawn, None);
        let spawn = ImpactSpawn {
            unit: UnitTypeId(48),
            per_strike: 1,
            search_range: SimScalar::from_i32(5),
            timed_life: Some(TimedLifeSpec {
                ticks: 89,
                random_extra_ticks: 5,
            }),
            order: SpawnOrder::AttackTargetOrPoint,
        };
        let authored = format!("impact_spawn:Some({})", ron::to_string(&spawn)?);
        let read: WeaponSpec = ron::from_str(&text.replace(field, &authored))?;
        assert_eq!(read.impact_spawn, Some(spawn));
        Ok(())
    }

    /// Plan `2026-12-03-movement-work-on-solver` D-S1: a weapon that leaves its strafe out
    /// stands in range to fire (`None`); an authored strafe reads both loiter radii.
    #[test]
    fn strafe_defaults_to_none_and_reads_its_radii() -> Result<(), Box<dyn std::error::Error>> {
        use super::{StrafeSpec, WeaponSpec};
        let text = ron::to_string(&missile_weapon())?;
        let field = "strafe:None";
        assert!(text.contains(field), "premise: the field is written");
        let omitted: WeaponSpec = ron::from_str(&text.replace(&format!(",{field}"), ""))?;
        assert_eq!(omitted.strafe, None);
        let read: WeaponSpec = ron::from_str(&text.replace(
            field,
            "strafe:Some((loiter_radius:4.0,loiter_inner_radius:2.0))",
        ))?;
        assert_eq!(
            read.strafe,
            Some(StrafeSpec {
                loiter_radius: SimScalar::from_i32(4),
                loiter_inner_radius: SimScalar::from_i32(2),
            })
        );
        Ok(())
    }

    /// Plan `2026-11-27-launch-and-spell-visibility` D-1: a weapon that leaves its launch
    /// visibility out reads the engine default of `CEffectLaunchMissile`, a snapshot (`core`
    /// EffectData:102); an authored value reads as written.
    #[test]
    fn launch_visibility_defaults_to_a_snapshot_and_reads_its_cases(
    ) -> Result<(), Box<dyn std::error::Error>> {
        use super::{AttackVisibility, WeaponSpec};
        let text = ron::to_string(&missile_weapon())?;
        let field = "launch_visibility:Snapshot";
        assert!(text.contains(field), "premise: the field is written");
        let omitted: WeaponSpec = ron::from_str(&text.replace(&format!(",{field}"), ""))?;
        assert_eq!(omitted.launch_visibility, AttackVisibility::Snapshot);
        for (written, expected) in [
            ("launch_visibility:Hidden", AttackVisibility::Hidden),
            (
                "launch_visibility:Visible(reveal_ticks:54)",
                AttackVisibility::Visible { reveal_ticks: 54 },
            ),
        ] {
            let read: WeaponSpec = ron::from_str(&text.replace(field, written))?;
            assert_eq!(read.launch_visibility, expected, "{written}");
        }
        Ok(())
    }

    /// Plan `2026-11-27-weapon-delivery` D-2: a weapon that leaves its missile movers out
    /// flies its constant `projectile_speed` (an empty list); authored movers read in order,
    /// each with its range bound (`None` admits any distance) and its phases, a phase's
    /// omitted start speed and end read as `None`. Plan `2026-11-28-missile-movers-b52` D-2: a
    /// phase's end reads in both forms, `Flown(x)` and `Remaining(x)`.
    #[test]
    fn missile_movers_default_to_none_and_read_bands_and_phases(
    ) -> Result<(), Box<dyn std::error::Error>> {
        use super::{MissileMover, MissilePhase, PhaseEnd, WeaponSpec};
        let text = ron::to_string(&missile_weapon())?;
        let field = "missile_movers:[]";
        assert!(text.contains(field), "premise: the field is written");
        let omitted: WeaponSpec = ron::from_str(&text.replace(&format!(",{field}"), ""))?;
        assert_eq!(omitted.missile_movers, Vec::new());
        let scalar = |raw: i64| format!("\"q32.32:v1:{raw}\"");
        let one = SimScalar::ONE.raw();
        let half = SimScalar::HALF.raw();
        let written = format!(
            "missile_movers:[(up_to_range:Some({two}),phases:[(speed:Some({half}),\
             acceleration:{zero},max_speed:{half},ends:Some(Flown({one}))),\
             (speed:None,acceleration:{half},max_speed:{two},ends:Some(Remaining({half}))),\
             (speed:None,acceleration:{zero},max_speed:{two},ends:None)]),\
             (up_to_range:None,phases:[(speed:None,acceleration:{half},max_speed:{two},\
             ends:None)])]",
            two = scalar(2 * one),
            half = scalar(half),
            zero = scalar(0),
            one = scalar(one),
        );
        let read: WeaponSpec = ron::from_str(&text.replace(field, &written))?;
        assert_eq!(
            read.missile_movers,
            vec![
                MissileMover {
                    up_to_range: Some(SimScalar::from_i32(2)),
                    phases: vec![
                        MissilePhase {
                            speed: Some(SimScalar::HALF),
                            acceleration: SimScalar::ZERO,
                            max_speed: SimScalar::HALF,
                            ends: Some(PhaseEnd::Flown(SimScalar::ONE)),
                            throw: None,
                            turn_rate: None,
                        },
                        MissilePhase {
                            speed: None,
                            acceleration: SimScalar::HALF,
                            max_speed: SimScalar::from_i32(2),
                            ends: Some(PhaseEnd::Remaining(SimScalar::HALF)),
                            throw: None,
                            turn_rate: None,
                        },
                        MissilePhase {
                            speed: None,
                            acceleration: SimScalar::ZERO,
                            max_speed: SimScalar::from_i32(2),
                            ends: None,
                            throw: None,
                            turn_rate: None,
                        },
                    ],
                },
                MissileMover {
                    up_to_range: None,
                    phases: vec![MissilePhase {
                        speed: None,
                        acceleration: SimScalar::HALF,
                        max_speed: SimScalar::from_i32(2),
                        ends: None,
                        throw: None,
                        turn_rate: None,
                    }],
                },
            ]
        );
        Ok(())
    }

    /// Plan `2026-11-27-missile-throws-and-escorts` D-1, T-10: a phase that leaves its throw and
    /// turn rate out reads `None` for both (every phase written before the plan reads as
    /// guidance that re-aims every tick); an authored throw reads its yaw, horizontal share,
    /// bands, rise and gravity, and a turn rate its binary angle, and both round-trip.
    #[test]
    fn a_phase_reads_its_throw_and_turn_rate_and_defaults_to_neither(
    ) -> Result<(), Box<dyn std::error::Error>> {
        use super::{AngleBand, MissilePhase, PhaseEnd, ThrowSpec};
        let scalar = |raw: i64| format!("\"q32.32:v1:{raw}\"");
        let one = SimScalar::ONE.raw();
        let written = format!(
            "(speed:Some({one}),acceleration:{zero},max_speed:{one},ends:Some(Flown({one})))",
            one = scalar(one),
            zero = scalar(0),
        );
        let omitted: MissilePhase = ron::from_str(&written)?;
        assert_eq!((omitted.throw, omitted.turn_rate), (None, None));
        let thrown = MissilePhase {
            throw: Some(ThrowSpec {
                yaw: SimAngle::from_raw(7_000),
                horizontal: SimScalar::HALF,
                yaw_band: Some(AngleBand {
                    inner: SimAngle::from_raw(100),
                    outer: SimAngle::from_raw(200),
                }),
                pitch_band: None,
                rise: SimScalar::from_raw(3),
                gravity: SimScalar::from_raw(5),
            }),
            ..omitted
        };
        let read: MissilePhase = ron::from_str(&ron::to_string(&thrown)?)?;
        assert_eq!(read, thrown);
        assert!(thrown.throw.is_some_and(|t| t.is_banded()));
        let turned = MissilePhase {
            ends: None::<PhaseEnd>,
            turn_rate: Some(SimAngle::from_raw(3_663)),
            ..omitted
        };
        let read: MissilePhase = ron::from_str(&ron::to_string(&turned)?)?;
        assert_eq!(read, turned);
        Ok(())
    }

    /// Plan `2026-12-09-permanent-cloak-and-thor-modes` D-3: an uneven burst reads its gaps in
    /// order, clamps past its last gap, and reports its span; a weapon without gaps reads its even
    /// interval; the strikes land together only with neither.
    #[test]
    fn uneven_gaps_are_read_in_order_and_even_weapons_keep_their_interval() {
        use super::{StrikeIntervals, MAX_UNEVEN_STRIKE_GAPS};
        let gaps = StrikeIntervals::from_ticks(&[2, 4, 2]);
        assert_eq!(gaps.map(|g| g.gaps().to_vec()), Some(vec![2, 4, 2]));
        assert_eq!(gaps.map(|g| g.span()), Some(8));
        let mut weapon = missile_weapon();
        weapon.attacks_count = 4;
        assert!(weapon.strikes_land_together(), "no interval and no gaps");
        weapon.strike_interval_ticks = 5;
        assert_eq!(weapon.interval_after(1), 5, "the even interval");
        assert!(!weapon.strikes_land_together());
        weapon.strike_interval_ticks = 0;
        weapon.uneven_strike_intervals = gaps;
        assert!(!weapon.strikes_land_together());
        let read: Vec<u16> = (1..=4)
            .map(|landed| weapon.interval_after(landed))
            .collect();
        assert_eq!(
            read,
            vec![2, 4, 2, 2],
            "gap i after strike i + 1; past the end, the last"
        );
        assert_eq!(
            weapon.interval_after(0),
            2,
            "a count of 0 reads the first gap"
        );
        weapon.attacks_count = 1;
        assert!(
            weapon.strikes_land_together(),
            "a single strike lands at once"
        );
        assert_eq!(StrikeIntervals::from_ticks(&[]), None);
        assert!(StrikeIntervals::from_ticks(&[1; MAX_UNEVEN_STRIKE_GAPS]).is_some());
        assert_eq!(
            StrikeIntervals::from_ticks(&[1; MAX_UNEVEN_STRIKE_GAPS + 1]),
            None
        );
    }

    /// The gaps survive a RON round trip, and a weapon written without them reads `None`.
    #[test]
    fn uneven_gaps_round_trip_and_default_to_none() -> Result<(), Box<dyn std::error::Error>> {
        use super::StrikeIntervals;
        let mut weapon = missile_weapon();
        weapon.attacks_count = 4;
        weapon.uneven_strike_intervals = StrikeIntervals::from_ticks(&[2, 4, 2]);
        let read: super::WeaponSpec = ron::from_str(&ron::to_string(&weapon)?)?;
        assert_eq!(read, weapon);
        let plain = ron::to_string(&missile_weapon())?.replace("uneven_strike_intervals:None,", "");
        assert!(!plain.contains("uneven_strike_intervals"), "{plain}");
        let read: super::WeaponSpec = ron::from_str(&plain)?;
        assert_eq!(read.uneven_strike_intervals, None);
        Ok(())
    }

    /// Plan `2026-12-10-weapon-and-ability-range-upgrades` D-6: a counted line runs its first
    /// `count + extra` offsets, all of them past the array or without a count.
    #[test]
    fn a_counted_line_runs_its_count_plus_researched_searches() {
        use super::{SplashLine, SplashLineAxis, SplashLineOrigin};
        let offsets: Vec<SimScalar> = (1..=12).map(SimScalar::from_i32).collect();
        let mut line = SplashLine {
            origin: SplashLineOrigin::Attacker,
            axis: SplashLineAxis::Along,
            offsets: offsets.clone(),
            period_ticks: 2,
            count: Some(9),
        };
        assert_eq!(line.searched(0), &offsets[..9]);
        assert_eq!(line.searched(2), &offsets[..11]);
        assert_eq!(line.searched(9), &offsets[..], "past the array: all");
        line.count = None;
        assert_eq!(line.searched(2), &offsets[..], "no count: all");
    }
}
