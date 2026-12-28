//! Private canonical encoders shared by partial and world checksums.
//!
//! Fixed-width little-endian primitives, length-prefixed collections and explicit
//! enum tags keep the byte stream independent of platform layouts and serde formats.
//! Exhaustive struct destructuring makes field additions require checksum review.

use crate::creep::{CreepField, CreepPhase, CreepSourceState, CreepWorld, RecessionPatch};
use crate::effects::{
    ActiveMissile, ActivePersistent, ActiveStatus, Displacement, EffectWorld, PersistentAnchor,
};
use crate::entity::{
    ActiveBuff, ActiveProjectile, BarrierState, Entity, LastSeen, MovementMemory, PendingLine,
    PendingStrikes, StrikeMagazineState, ThrowDraw, UnloadHere, WeaponPhase,
};
use crate::entity::{Cargo, UnitTask};
use crate::hangar::{DockedMember, HangarLink, HangarState, LaunchChannel};
use crate::larva::{LarvaLink, LarvaState, QueuedInject};
use crate::match_state::MatchState;
use crate::movement::cleanroom::memory::{
    AssignedPlace, CleanroomMemory, CleanroomMode, CommitSide, Episode, GiveWay, Progress,
    Standing, TrapBackoff, TravelGoal, YieldWait,
};
use crate::movement::cliff_jump::{CliffJump, CliffJumpPhase};
use crate::movement::groups::{RouteGroup, RouteGroupId, RouteGroupKind};
use crate::production::construction::{Construction, ConsumedBuilder, Raising};
use crate::production::{MorphProgress, ProductionItem, ProductionJob, WarpCharge, WarpProgress};
use crate::world::channels::{ChannelEnd, SpellChannel};
use crate::world::death_spawns::PendingDeathSpawn;
use crate::world::healing::HealingState;
use crate::world::merge::MergeState;
use crate::world::mode_zone::ZoneMarks;
use crate::world::prep::{AbilityFinish, AbilityPrep, CastHolds};
use crate::world::PlayerResources;
use sim_map::{
    CellFlags, CliffLevel, MapCell, PlacedFootprint, PlacedResource, PlacedStructure, RampDir,
    ResourceKind, ResourceNode, TerrainKind, Watchtower,
};
use sim_types::{AbilitySource, EffectContext, EffectId, EffectTarget, StatusId};
use sim_types::{
    AllowedMovement, AngleBand, AnimState, ArmorClassId, AttackOrigin, AttackVisibility,
    AttributeBonuses, AttributeFlags, BounceSpec, BounceStep, EntityId, FollowKind, FootprintShape,
    ImpactSpawn, MagazineLaunch, MatchResult, MissileMover, MissilePhase, MissileValidation,
    MoverType, PerPlayer, PhaseEnd, PlayerId, PlayerUpgradeState, ProjectileTargetLossBehavior,
    RallyRoute, RallyTarget, ResourceNodeId, SimAngle, SimScalar, SimVec2, SpawnOrder, SplashCliff,
    SplashImpact, SplashLine, SplashLineAxis, SplashLineOrigin, SplashShape, SplashSpec,
    SplashZone, StrafeSpec, StrikeIntervals, StructureStrike, Supply, ThrowSpec, Tick,
    TimedLifeSpec, TurretIdle, UnitOrder, UnitStatDeltas, UnitTypeId, VisibilityState,
    WeaponClassId, WeaponSpec, WeaponVisualKind,
};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use xxhash_rust::xxh64::Xxh64;

/// Bytes gathered before the hasher sees them.
const ENCODER_BUFFER_BYTES: usize = 4096;

// PERFORMANCE RATIONALE:
// Why: A world digest is millions of one- and two-byte fields, and each hasher update call costs
// far more than the bytes it carries. On a 256x256 map this dominated the whole tick.
// What: Gather fields in a stack buffer and hand the hasher whole blocks.
// Trade-off: A copy per field. xxHash is a stream, so the digest is byte-for-byte unchanged.
pub(super) struct Encoder {
    hasher: Xxh64,
    buffer: [u8; ENCODER_BUFFER_BYTES],
    filled: usize,
}

impl Encoder {
    pub(super) fn new(domain: &str) -> Self {
        let mut encoder = Self {
            hasher: Xxh64::new(0),
            buffer: [0; ENCODER_BUFFER_BYTES],
            filled: 0,
        };
        domain.encode(&mut encoder);
        super::CHECKSUM_SCHEMA_VERSION.encode(&mut encoder);
        encoder
    }

    pub(super) fn length(&mut self, length: usize) {
        (length as u64).encode(self);
    }

    fn write(&mut self, bytes: &[u8]) {
        if bytes.len() > ENCODER_BUFFER_BYTES - self.filled {
            self.hasher.update(&self.buffer[..self.filled]);
            self.filled = 0;
            if bytes.len() > ENCODER_BUFFER_BYTES {
                self.hasher.update(bytes);
                return;
            }
        }
        self.buffer[self.filled..self.filled + bytes.len()].copy_from_slice(bytes);
        self.filled += bytes.len();
    }

    // PERFORMANCE RATIONALE:
    // Why: The map, fog and clearance grids are hundreds of thousands of one- and two-byte values
    // per digest, and one buffer check and one copy per value took a quarter of a tick.
    // What: Check the space once per run of values of one width and fill the run in one loop,
    // which the compiler can vectorise.
    // Trade-off: A second way to write a value, `Canonical::encode_run`, which must give the
    // bytes of one `encode` after the other (tested).
    fn write_run<T, const WIDTH: usize>(
        &mut self,
        values: &[T],
        bytes: impl Fn(&T) -> [u8; WIDTH],
    ) {
        for run in values.chunks(ENCODER_BUFFER_BYTES / WIDTH) {
            let size = run.len() * WIDTH;
            if size > ENCODER_BUFFER_BYTES - self.filled {
                self.hasher.update(&self.buffer[..self.filled]);
                self.filled = 0;
            }
            let room = &mut self.buffer[self.filled..self.filled + size];
            for (slot, value) in room.as_chunks_mut::<WIDTH>().0.iter_mut().zip(run) {
                *slot = bytes(value);
            }
            self.filled += size;
        }
    }

    /// Encodes two grids of one length cell by cell: the first grid's value, then the second's.
    pub(super) fn paired_grids(&mut self, first: &[u8], second: &[u8]) {
        const RUN: usize = 512;
        for (first, second) in first.chunks(RUN).zip(second.chunks(RUN)) {
            let mut pairs = [[0_u8; 2]; RUN];
            for (pair, (&a, &b)) in pairs.iter_mut().zip(first.iter().zip(second)) {
                *pair = [a, b];
            }
            self.write_run(&pairs[..first.len().min(second.len())], |pair| *pair);
        }
    }

    pub(super) fn finish(mut self) -> u64 {
        self.hasher.update(&self.buffer[..self.filled]);
        self.hasher.digest()
    }
}

pub(super) trait Canonical {
    fn encode(&self, encoder: &mut Encoder);

    /// Encodes `values` one after the other, without their count. An override only does the same
    /// faster: the bytes are those of [`Self::encode`] on each value.
    fn encode_run(values: &[Self], encoder: &mut Encoder)
    where
        Self: Sized,
    {
        for value in values {
            value.encode(encoder);
        }
    }
}

macro_rules! integers {
    ($($ty:ty),+ $(,)?) => {$ (
        impl Canonical for $ty {
            fn encode(&self, encoder: &mut Encoder) {
                encoder.write(&self.to_le_bytes());
            }

            fn encode_run(values: &[Self], encoder: &mut Encoder) {
                encoder.write_run(values, |value| value.to_le_bytes());
            }
        }
    )+};
}
integers!(u8, u16, u32, u64, u128, i8, i16, i32, i64);

impl Canonical for bool {
    fn encode(&self, encoder: &mut Encoder) {
        u8::from(*self).encode(encoder);
    }

    fn encode_run(values: &[Self], encoder: &mut Encoder) {
        encoder.write_run(values, |value| [u8::from(*value)]);
    }
}

impl Canonical for str {
    fn encode(&self, encoder: &mut Encoder) {
        encoder.length(self.len());
        encoder.write(self.as_bytes());
    }
}

impl Canonical for String {
    fn encode(&self, encoder: &mut Encoder) {
        self.as_str().encode(encoder);
    }
}

/// A box encodes as the value it holds: boxing a field changes no checksum.
impl<T: Canonical> Canonical for Box<T> {
    fn encode(&self, encoder: &mut Encoder) {
        (**self).encode(encoder);
    }
}

impl<T: Canonical> Canonical for Option<T> {
    fn encode(&self, encoder: &mut Encoder) {
        match self {
            None => 0_u8.encode(encoder),
            Some(value) => {
                1_u8.encode(encoder);
                value.encode(encoder);
            }
        }
    }
}

fn sequence<'a, T: Canonical + 'a>(
    values: impl ExactSizeIterator<Item = &'a T>,
    encoder: &mut Encoder,
) {
    encoder.length(values.len());
    for value in values {
        value.encode(encoder);
    }
}

impl<T: Canonical> Canonical for [T] {
    fn encode(&self, encoder: &mut Encoder) {
        encoder.length(self.len());
        T::encode_run(self, encoder);
    }
}

impl<T: Canonical, const N: usize> Canonical for [T; N] {
    fn encode(&self, encoder: &mut Encoder) {
        self.as_slice().encode(encoder);
    }
}

impl<T: Canonical> Canonical for Vec<T> {
    fn encode(&self, encoder: &mut Encoder) {
        self.as_slice().encode(encoder);
    }
}

impl<T: Canonical> Canonical for VecDeque<T> {
    fn encode(&self, encoder: &mut Encoder) {
        sequence(self.iter(), encoder);
    }
}

impl<T: Canonical> Canonical for BTreeSet<T> {
    fn encode(&self, encoder: &mut Encoder) {
        sequence(self.iter(), encoder);
    }
}

impl<K: Canonical, V: Canonical> Canonical for BTreeMap<K, V> {
    fn encode(&self, encoder: &mut Encoder) {
        encoder.length(self.len());
        for (key, value) in self {
            key.encode(encoder);
            value.encode(encoder);
        }
    }
}

impl<A: Canonical, B: Canonical> Canonical for (A, B) {
    fn encode(&self, encoder: &mut Encoder) {
        self.0.encode(encoder);
        self.1.encode(encoder);
    }
}

impl<A: Canonical, B: Canonical, C: Canonical> Canonical for (A, B, C) {
    fn encode(&self, encoder: &mut Encoder) {
        self.0.encode(encoder);
        self.1.encode(encoder);
        self.2.encode(encoder);
    }
}

macro_rules! wrapper {
    ($($ty:ty),+ $(,)?) => {$ (
        impl Canonical for $ty {
            fn encode(&self, encoder: &mut Encoder) { self.0.encode(encoder); }
        }
    )+};
}
// Weapon and armor classes are catalog data (`assets/catalog/factions.ron`). Their authored IDs
// equal the explicit tags the former Rust enums had here, so they encode as the same single byte
// and every recorded checksum is unchanged. Changing an authored class ID is a schema change.
wrapper!(
    EntityId,
    UnitTypeId,
    PlayerId,
    Tick,
    CliffLevel,
    ResourceNodeId,
    WeaponClassId,
    ArmorClassId
);

impl Canonical for SimScalar {
    fn encode(&self, encoder: &mut Encoder) {
        self.raw().encode(encoder);
    }
}
// Plan `2026-12-05-half-unit-supply` §5 (schema 78): a supply amount is its count of half
// units, a `u32`.
impl Canonical for Supply {
    fn encode(&self, encoder: &mut Encoder) {
        self.halves().encode(encoder);
    }
}
impl Canonical for SimAngle {
    fn encode(&self, encoder: &mut Encoder) {
        self.raw().encode(encoder);
    }
}
impl Canonical for AttributeFlags {
    fn encode(&self, encoder: &mut Encoder) {
        self.bits().encode(encoder);
    }
}
// Plan `2026-12-07-autocast-toggle` §5 (schema 79): a unit's autocast switches, one `u8`.
impl Canonical for sim_types::AutocastMask {
    fn encode(&self, encoder: &mut Encoder) {
        self.bits().encode(encoder);
    }
}
// Plan `2026-12-07-autocast-toggle` §5 (schema 79): an autocast's key, tag 0 the attack dash, tag
// 1 a morph followed by its target; Amendment 1, §A1.5 (schema 82): tag 2 the lifted acquisition
// exclusions, no payload; plan `2026-12-12-sc2-mechanic-gaps` D-4 (rides schema 90): tag 3 a
// mode's leave followed by the mode's index; plan `2026-12-16-heal-and-repair` §6 (schema 95):
// tag 4 a healer ability started by itself, followed by its holder archetype and the ability's
// index.
impl Canonical for sim_types::AutocastKey {
    fn encode(&self, encoder: &mut Encoder) {
        match self {
            Self::AttackDash => 0_u8.encode(encoder),
            Self::Morph { into } => {
                1_u8.encode(encoder);
                into.encode(encoder);
            }
            Self::AcquireExcluded => 2_u8.encode(encoder),
            Self::LeaveMode { mode } => {
                3_u8.encode(encoder);
                mode.encode(encoder);
            }
            Self::Ability { holder, index } => {
                4_u8.encode(encoder);
                holder.encode(encoder);
                index.encode(encoder);
            }
        }
    }
}
impl Canonical for CellFlags {
    fn encode(&self, encoder: &mut Encoder) {
        self.bits().encode(encoder);
    }
}

// Field order below is part of the versioned schema. Destructuring intentionally
// has no rest pattern: adding fields must force an explicit coverage decision.
// A field listed after `unhashed` is left out of the checksum on purpose; its declaration
// states why that is sound.
macro_rules! fields {
    ($ty:ident { $($field:ident),+ $(,)? }) => {
        impl Canonical for $ty {
            fn encode(&self, encoder: &mut Encoder) {
                let Self { $($field),+ } = self;
                $($field.encode(encoder);)+
            }
        }
    };
    ($ty:ident { $($field:ident),+ $(,)? } unhashed { $($skip:ident),+ $(,)? }) => {
        impl Canonical for $ty {
            fn encode(&self, encoder: &mut Encoder) {
                let Self { $($field,)+ $($skip: _,)+ } = self;
                $($field.encode(encoder);)+
            }
        }
    };
}

/// Plan `2026-12-09-permanent-cloak-and-thor-modes` §6 (schema 86): the gaps as a length, then
/// each gap's two little-endian bytes; the unused inline entries are not encoded.
impl Canonical for StrikeIntervals {
    fn encode(&self, encoder: &mut Encoder) {
        self.gaps().encode(encoder);
    }
}

impl Canonical for AttributeBonuses {
    fn encode(&self, encoder: &mut Encoder) {
        // Every attribute's bonus in `Attribute::ALL` order, zeros included, so the encoding
        // has a fixed length and an attribute's place never depends on the others. A bonus of
        // 0 and none encode alike: which of the two a weapon has is fixed catalog data.
        for (_, bonus) in self.entries() {
            bonus.encode(encoder);
        }
    }
}

fields!(SimVec2 { x, y });
fields!(MovementMemory {
    abandoned_target,
    abandoned_ticks,
    leash_origin,
    last_seen,
    follow_rest,
    strafe_exit
});
fields!(LastSeen {
    target,
    point,
    lost
});
fields!(ActiveBuff {
    buff_id,
    remaining_ticks,
    speed_multiplier,
    attack_rate_multiplier
});
// Plan `2026-12-09-nydus-network` D-4 (schema 87): the stream's boarding bound, after the idle
// ticks.
fields!(UnloadHere {
    idle_ticks,
    boarded_before
});
fields!(BarrierState {
    raised_ticks,
    absorb_left,
    cooldown_ticks
});
fields!(ProductionJob {
    item,
    remaining_ticks,
    total_ticks,
    reserved_supply,
    in_production,
    paid_minerals,
    paid_gas
});
fields!(MorphProgress {
    source,
    target,
    remaining,
    total,
    paid_minerals,
    paid_gas,
    supply_delta
});
fields!(WarpProgress {
    gate,
    gate_type,
    progress,
    total,
    paid_minerals,
    paid_gas
});
fields!(WarpCharge { remaining });
fields!(QueuedInject { count, remaining });
fields!(LarvaState {
    spawn_progress,
    injects,
    pending_release,
    release_progress,
    larva,
});
fields!(LarvaLink {
    spawner,
    anchor,
    wander_remaining,
});
fields!(Entity {
    id,
    unit_type_id,
    owner,
    position,
    pos_at_tick_start,
    velocity,
    // Plan `2026-12-03-slowing-and-no-deceleration` D-1 (schema 72): the unit's own motion, which
    // the next tick's glide reads.
    own_velocity,
    heading,
    turret_angle,
    hp,
    shields,
    energy,
    ticks_since_last_damage,
    order_queue,
    movement,
    // Plan `2026-12-10-cliff-walkers-and-jumpers` D-6 (schema 89): the cliff jump in progress,
    // an option tag then its phase tag, ticks left, launch and landing point.
    cliff_jump,
    weapon_phase,
    weapon_cooldown_remaining,
    weapon_delay_carry,
    pending_strikes,
    pending_line,
    active_buffs,
    barrier,
    attack_dash_cooldown,
    // Plan `2026-12-07-transport-unload-cadence` D-3 (schema 80): the carrier's unload period.
    unload_cooldown,
    // Plan `2026-12-09-nydus-network` D-3 (schema 87): the door's load period.
    load_cooldown,
    // Its Amendment 1, D-A1 and D-A2 (schema 81): the passenger's place in the boarding order,
    // and the carrier's unload here (an option tag, then its idle ticks).
    boarding_seq,
    unload_here,
    // Schema 107: whether the carrier stops on its way for its passengers, a `bool`.
    awaits_passengers,
    production_queue,
    captured_supply_used,
    captured_supply_provided,
    rallies,
    task,
    cargo,
    construction,
    is_mineral_walking,
    is_holding_position,
    current_anim,
    last_hit_angle,
    shield_hit_flash_ticks,
    hull_hit_flash_ticks,
    current_target,
    // Plan `2026-11-24-fire-rules` D-8: the target the weapon chose inside an attack order.
    weapon_target,
    previous_target_position,
    engaged_target,
    is_immobile,
    unpushable,
    is_sieged,
    siege_weapon,
    active_mode,
    channeling_remaining_ticks,
    pending_ability,
    // Plan `2026-12-08-liberator-defender-viking-landing` D-3 (schema 81): the point of a zoned
    // mode's zone, an option tag then the point.
    mode_zone,
    // Plan `2026-12-14-morph-sections` D-3, §6 (schema 92): the zone's search clock, break
    // countdown and marks, an option tag then their fields.
    zone_marks,
    // Plan `2026-12-08-control-spells` §6 (schema 85): the spell channel the unit holds, an
    // option tag then its fields.
    channel,
    // Its D-7 (schema 85): the owner a controlled unit returns to, an option tag then the player.
    controlled_from,
    // Plan `2026-12-10-faction-construction` D-4 (schema 88): the foundation a consumed builder
    // is hidden inside, an option tag then its id.
    inside_foundation,
    ability_cooldowns,
    is_cloaked,
    max_hp,
    is_completed,
    transport_carrier,
    is_invulnerable,
    route_orders_issued,
    cast_lock_ticks,
    displacement,
    attack_reveal_ticks,
    teleport_count,
    // Plan `2026-11-28-carrier-interceptors` D-3: a hangar unit's magazine (its docked records,
    // counts, build, target and channel) and a launched member's link home, each an option tag
    // then its fields.
    hangar,
    hangar_link,
    // Plan `2026-11-28-broodlings` D-3, D-5, D-7: a unit's strike magazine (its armed count,
    // arming and build countdowns) and its timed life, each an option tag then its fields.
    strike_magazine,
    timed_life,
    // Plan `2026-12-02-creep` WP6 (schema 73): the unit's creep generation switch.
    generating_creep,
    // Plan `2026-12-02-creep` WP-T (schema 75): each ability slot's spent charges.
    ability_uses,
    // Plan `2026-12-02-morphs-larva-warpin-power` WP1 (schema 76): the unit morph in progress,
    // an option tag then its fields.
    morph,
    // Plan `2026-12-02-morphs-larva-warpin-power` WP6 (schema 77): the warp-in in progress (an
    // option tag then its fields) and the gate's warp charge; plan `2026-12-07-autocast-toggle`
    // (schema 79): the autocast switches, where schema 77 put the automatic-morph switch.
    warp,
    warp_charge,
    autocast,
    // Plan `2026-12-02-morphs-larva-warpin-power` WP7 (schema 78): a spawner's larva state and a
    // larva's link, each an option tag then its fields.
    larva,
    larva_of,
    // Plan `2026-12-12-sc2-mechanic-gaps` D-1, §6 (schema 90): the salvage countdown, a `u16`.
    salvage_remaining_ticks,
    // Plan `2026-12-13-sc2-ability-mode-and-slop-gaps` D-7, §6 (schema 91): the autocast
    // disabler's countdown, a `u16`.
    autocast_block_ticks,
    // Plan `2026-12-15-hellbat-archon-battlecruiser` D-5, §6 (schema 94): the merge, the partner
    // as an option tag then its id, then the forming countdown as an option tag then its raw
    // fixed point.
    merge,
    // Its D-7, D-8, §6 (schema 94): the cast prep (an option tag, then its ability index, its
    // target point and target unit, each an option tag then its value, and its ticks left, a
    // `u16`), then the finish hold (an option tag, then its ability index and its ticks left).
    holds,
    // Plan `2026-12-16-heal-and-repair` D-4, §6 (schema 95): the healing, an option tag, then
    // its ability index, its target unit and the two raws of its running repair cost.
    healing,
    // Plan `2026-12-20-cleanroom-movement` §2.2, WP-C2 (schema 98), in its built shape at landing
    // L-1 (schema 99): the clean-room state, every field of `CleanroomMemory` in declaration
    // order (`fields!(CleanroomMemory …)` below); its last, where and since when the unit stands,
    // since schema 100 (owner answer Q0265).
    cleanroom,
    // Schema 109: the ticks of production earned and not yet counted, a raw fixed point.
    production_credit,
    // Schema 110: the structure a module serves, an option tag then its id.
    serves,
} unhashed {
    hull_turn_budget,
    status_modifiers,
    // Plan `2026-12-09-bunker-garrison` D-3: a cache validated against the carrier link.
    garrison,
    // Plan `2026-12-12-sc2-mechanic-gaps` D-3, §6: set only on a unit dying this tick, which
    // the same tick's reap removes.
    detonated,
    // Its D-1: the removal mark, set only on a structure the same tick's reap removes.
    salvaged,
});
fields!(MergeState { with, remaining });
fields!(CastHolds { prep, finish });
fields!(HealingState {
    ability,
    target,
    owed
});
fields!(AbilityPrep {
    ability,
    target_pos,
    target_entity,
    remaining
});
fields!(AbilityFinish { ability, remaining });
// Plan `2026-12-08-control-spells` §6 (schema 85): a spell channel's reason to end, by tag.
impl Canonical for ChannelEnd {
    fn encode(&self, encoder: &mut Encoder) {
        self.tag().encode(encoder);
    }
}
// Plan `2026-12-10-cliff-walkers-and-jumpers` D-6 (schema 89): a cliff jump's phase, by tag.
impl Canonical for CliffJumpPhase {
    fn encode(&self, encoder: &mut Encoder) {
        self.tag().encode(encoder);
    }
}
fields!(CliffJump {
    phase,
    ticks_left,
    launch,
    land,
});
// Plan `2026-12-14-morph-sections` §6 (schema 92): the next search's countdown, the break's
// countdown as an option tag then a `u16`, and the marks as a count then each id and its
// remaining ticks, in ascending id.
fields!(ZoneMarks {
    search_in,
    break_in,
    marks,
});
fields!(SpellChannel {
    ability_index,
    target,
    started,
    pending_end,
});
fields!(HangarState {
    docked,
    launched,
    queued,
    build_progress,
    target,
    channel,
    // Plan `2026-12-01-death-spawns-and-hangar-commands` D-7: the player's auto-build switch.
    auto_build,
});
fields!(DockedMember {
    hp,
    shields,
    ticks_since_last_damage,
});
fields!(LaunchChannel {
    tries_left,
    next_try_in,
});
fields!(HangarLink { hangar, returning });
// Plan `2026-12-01-death-spawns-and-hangar-commands` D-2: a death spawn waiting for its delay.
fields!(PendingDeathSpawn {
    due_in,
    host,
    owner,
    point,
    heading
});
// Plan `2026-12-02-creep` §3.2 (schema 71): the creep field's cells, the sources and patches.
impl Canonical for CreepPhase {
    fn encode(&self, encoder: &mut Encoder) {
        let tag: u8 = match self {
            Self::Build => 0,
            Self::Growing => 1,
            Self::Grown => 2,
            // Plan `2026-12-02-creep` WP6: a source waiting out its rule's delay.
            Self::Delay => 3,
        };
        tag.encode(encoder);
    }
}
wrapper!(sim_types::CreepSourceId);
fields!(CreepSourceState {
    entity,
    rule,
    anchor,
    phase,
    period_acc,
    cursor
} unhashed { order, faction });
fields!(RecessionPatch { cells, cursor, acc } unhashed { faction });
impl Canonical for CreepField {
    fn encode(&self, encoder: &mut Encoder) {
        self.width().encode(encoder);
        self.height().encode(encoder);
        self.words().encode(encoder);
    }
}
impl Canonical for CreepWorld {
    fn encode(&self, encoder: &mut Encoder) {
        self.field().encode(encoder);
        self.sources().encode(encoder);
        self.patches().encode(encoder);
    }
}
fields!(StrikeMagazineState {
    armed,
    arming_left,
    build_left
});
wrapper!(EffectId, StatusId);
fields!(AbilitySource { unit_type, ability });
impl Canonical for EffectTarget {
    fn encode(&self, encoder: &mut Encoder) {
        match self {
            Self::Point(point) => {
                0_u8.encode(encoder);
                point.encode(encoder);
            }
            Self::Unit(entity) => {
                1_u8.encode(encoder);
                entity.encode(encoder);
            }
        }
    }
}
fields!(EffectContext {
    owner,
    caster,
    ability,
    origin,
    source_point,
    target,
    // Plan `2026-12-15-hellbat-archon-battlecruiser` D-8, §6 (schema 94): the root cast's point,
    // an option tag then the point, which a chain's `Teleport` node reads.
    cast_point,
});
impl Canonical for PersistentAnchor {
    fn encode(&self, encoder: &mut Encoder) {
        match self {
            Self::Point(point) => {
                0_u8.encode(encoder);
                point.encode(encoder);
            }
            Self::Unit(entity) => {
                1_u8.encode(encoder);
                entity.encode(encoder);
            }
        }
    }
}
fields!(ActiveStatus {
    entity,
    status,
    applied_tick,
    expires_at,
    pulses_done,
    context
});
fields!(ActivePersistent {
    id,
    node,
    context,
    anchor,
    created_tick,
    pulses_done
});
fields!(ActiveMissile {
    id,
    node,
    context,
    position,
    target,
    // Plan `2026-12-13-sc2-ability-mode-and-slop-gaps` D-8, §6 (schema 91): the flight state of
    // a phased missile (speed and path flown, `SimScalar` raw; the phase, a `u8`).
    speed,
    flown,
    phase
});
fields!(Displacement {
    node,
    context,
    from,
    to,
    start_tick
});
fields!(EffectWorld {
    next_persistent_id,
    next_missile_id,
    statuses,
    persistents,
    missiles
});
wrapper!(RouteGroupId);
impl Canonical for RouteGroupKind {
    fn encode(&self, encoder: &mut Encoder) {
        let tag: u8 = match self {
            RouteGroupKind::Move => 0,
            RouteGroupKind::AttackMove => 1,
        };
        tag.encode(encoder);
    }
}
impl Canonical for RouteGroup {
    fn encode(&self, encoder: &mut Encoder) {
        self.id.encode(encoder);
        self.player.encode(encoder);
        self.kind.encode(encoder);
        self.target.encode(encoder);
        self.members.encode(encoder);
    }
}
fields!(ActiveProjectile {
    id,
    owner,
    attacker_id,
    source_pos,
    current_pos,
    target_id,
    target_pos,
    target_mover,
    speed,
    weapon_spec,
    source_slug,
    remaining_lifetime_ticks,
    strikes,
    target_teleport_count,
    // Plan `2026-11-27-weapon-delivery` D-6: the mover chosen at the release, its phase and the
    // path flown, the authoritative state of a mover missile's flight.
    mover,
    phase,
    travelled,
    // Plan `2026-11-27-missile-throws-and-escorts` D-2, §5: the release's frame, the heading flown
    // and the banded throw's draw (an option tag, then its yaw and horizontal share).
    frame,
    heading,
    throw_draw,
    // Plan `2026-11-05-sc2-deviation-fixes` WP8d: the units the bounce chain was aimed at, a
    // length prefix first (empty for a missile that does not bounce).
    chain,
    // Plan `2026-12-08-control-spells` D-8: the attacker's combat plane at the release.
    attacker_plane,
});
fields!(ThrowDraw { yaw, horizontal });
fields!(WeaponSpec {
    name,
    visual_kind,
    target_flags,
    // Plan `2026-12-07-autocast-toggle` Amendment 1, §A1.5 (schema 82): the acquisition
    // exclusions, a `u16` like `target_flags`.
    acquire_excludes,
    min_range,
    max_range,
    // Plan `2026-12-13-sc2-ability-mode-and-slop-gaps` D-9, §6 (schema 91): the release slop,
    // `SimScalar` raw.
    range_slop,
    firing_arc,
    acquire_arc,
    has_turret,
    turret_turn_rate,
    turret_idle,
    allowed_movement,
    // Plan `2026-12-03-slowing-and-no-deceleration` D-4 (schema 72): `NoDeceleration`, a byte.
    stops_without_deceleration,
    fires_outside_attack_order,
    // Plan `2026-11-24-fire-rules` D-8: the two fire rules, one byte each.
    fires_at_other_targets,
    locks_turret_while_firing,
    // Plan `2026-11-26-turret-tracking-weapon` D-8: whether the turret tracks any enemy.
    turret_tracks_any_enemy,
    base_damage,
    attribute_bonuses,
    attacks_count,
    first_strike_delay_ticks,
    strike_interval_ticks,
    // Plan `2026-12-09-permanent-cloak-and-thor-modes` §6 (schema 86): the uneven gaps, an
    // option tag first, then their count and each gap.
    uneven_strike_intervals,
    followup_max_distance,
    channeled,
    period_ticks,
    damage_point_ticks,
    backswing_ticks,
    random_delay_min,
    random_delay_max,
    splash,
    projectile_speed,
    weapon_class,
    upgrade_bonus_per_level,
    bonus_upgrade_per_level,
    target_loss_behavior,
    max_projectile_lifetime_ticks,
    suicide_on_attack,
    structure_strike,
    melee,
    attack_visibility,
    missile_validation,
    // Plan `2026-11-27-launch-and-spell-visibility` D-5: what the missile's release shows of its
    // attacker, in `AttackVisibility`'s encoding.
    launch_visibility,
    // Plan `2026-11-27-weapon-delivery` D-6: the movers in order, a length prefix first; each
    // mover's range bound, then its phases.
    missile_movers,
    // Plan `2026-11-28-carrier-interceptors` D-4: a launch weapon's tries and interval, an
    // option tag first.
    magazine_launch,
    // Plan `2026-11-28-broodlings` D-4, D-7: what a finishing missile creates, an option tag
    // first, then its unit, count per strike, search range, timed life and order.
    impact_spawn,
    // Plan `2026-12-03-movement-work-on-solver` D-S1: a strafe's loiter radii, an option tag
    // first.
    strafe,
    // Plan `2026-11-05-sc2-deviation-fixes` WP8d: the bounce chain, an option tag first, then its
    // search radius and its steps (a length prefix, then each step's damage and upgrade).
    bounce,
} unhashed {
    // Plan `2026-12-10-weapon-and-ability-range-upgrades` D-2, §6: where the weapon is authored,
    // catalog data the loader sets; the hashed fields above already state the weapon.
    key,
});
fields!(BounceSpec {
    search_radius,
    steps
});
fields!(BounceStep {
    damage,
    upgrade_per_level
});
fields!(StrafeSpec {
    loiter_radius,
    loiter_inner_radius
});
fields!(ImpactSpawn {
    unit,
    per_strike,
    search_range,
    timed_life,
    order
});
fields!(TimedLifeSpec {
    ticks,
    random_extra_ticks
});
// Plan `2026-11-28-broodlings` D-7: the order's variant tag; one variant today.
impl Canonical for SpawnOrder {
    fn encode(&self, encoder: &mut Encoder) {
        match self {
            Self::AttackTargetOrPoint => 0_u8.encode(encoder),
        }
    }
}
fields!(MagazineLaunch {
    tries,
    interval_ticks
});
// Plan `2026-11-24-weapon-validation` D-7: the two flags in order, one byte each.
fields!(MissileValidation { weapon, teleport });
fields!(MissileMover {
    up_to_range,
    phases
});
// Plan `2026-11-28-missile-movers-b52` D-5: the end as an option tag, then `PhaseEnd`'s.
// Plan `2026-11-27-missile-throws-and-escorts` §5: after the end, the throw (an option tag, then
// its yaw, horizontal share, bands, rise and gravity) and the turn rate (an option tag, then its
// binary angle).
fields!(MissilePhase {
    speed,
    acceleration,
    max_speed,
    ends,
    throw,
    turn_rate
});
fields!(ThrowSpec {
    yaw,
    horizontal,
    yaw_band,
    pitch_band,
    rise,
    gravity
});
fields!(AngleBand { inner, outer });

// Plan `2026-11-28-missile-movers-b52` D-5: a variant tag (`Flown` 0, `Remaining` 1), then the
// end's distance.
impl Canonical for PhaseEnd {
    fn encode(&self, encoder: &mut Encoder) {
        match self {
            Self::Flown(after) => {
                0_u8.encode(encoder);
                after.encode(encoder);
            }
            Self::Remaining(within) => {
                1_u8.encode(encoder);
                within.encode(encoder);
            }
        }
    }
}
// `view` is presentation only (the line's renderer events): it decides nothing.
fields!(PendingLine {
    points,
    ticks_until_next,
    plane,
    angle,
    primary,
    struck
} unhashed {
    view
});
fields!(PendingStrikes {
    target_id,
    plane,
    remaining,
    ticks_until_next,
    channeled
});
fields!(SplashSpec {
    zones,
    shape,
    friendly_fire,
    offset_by_unit_radius,
    impact,
    target_radius_below,
    cliff,
    strike_target_on_other_level
} unhashed {
    // Plan `2026-12-10-weapon-and-ability-range-upgrades` D-7, §6: catalog data.
    requires_weapon_range,
});

impl Canonical for SplashCliff {
    fn encode(&self, encoder: &mut Encoder) {
        match self {
            Self::Same => 0_u8,
            Self::Any => 1_u8,
        }
        .encode(encoder);
    }
}

// Plan `2026-11-23-turret-wind-up` D-9: the engine default first.
impl Canonical for AllowedMovement {
    fn encode(&self, encoder: &mut Encoder) {
        match self {
            Self::Stopped => 0_u8,
            Self::Slowing => 1_u8,
            Self::Moving => 2_u8,
        }
        .encode(encoder);
    }
}

impl Canonical for SplashImpact {
    fn encode(&self, encoder: &mut Encoder) {
        match self {
            Self::Target => 0_u8,
            Self::Attacker => 1_u8,
        }
        .encode(encoder);
    }
}
fields!(SplashLine {
    origin,
    axis,
    offsets,
    period_ticks
} unhashed {
    // Plan `2026-12-10-weapon-and-ability-range-upgrades` D-6, §6: catalog data.
    count,
});

impl Canonical for SplashShape {
    fn encode(&self, encoder: &mut Encoder) {
        match self {
            Self::Circle => 0_u8.encode(encoder),
            Self::Line(line) => {
                1_u8.encode(encoder);
                line.encode(encoder);
            }
            Self::Arc(arc) => {
                2_u8.encode(encoder);
                arc.half_angle.encode(encoder);
            }
        }
    }
}

impl Canonical for SplashLineOrigin {
    fn encode(&self, encoder: &mut Encoder) {
        match self {
            Self::Attacker => 0_u8,
            Self::Target => 1_u8,
        }
        .encode(encoder);
    }
}

impl Canonical for SplashLineAxis {
    fn encode(&self, encoder: &mut Encoder) {
        match self {
            Self::Along => 0_u8,
            Self::Across => 1_u8,
        }
        .encode(encoder);
    }
}
fields!(SplashZone { radius, fraction });
fields!(StructureStrike {
    damage,
    upgrade_per_level,
    ignores_armor
});
fields!(PlayerResources {
    minerals,
    gas,
    supply_used,
    supply_max,
    supply_provided_total
});
fields!(PlayerUpgradeState {
    weapon_levels,
    armor_levels,
    shield_level,
    completed_upgrade_slugs,
    unit_stat_modifiers,
    unlocked_abilities,
});
fields!(UnitStatDeltas {
    max_hp_delta,
    move_speed_delta,
    sight_delta,
    weapon_range_delta,
    armor_delta,
    attack_cooldown_delta,
    bonus_damage_delta,
});
impl Canonical for MapCell {
    // PERFORMANCE RATIONALE:
    // Why: A digest encodes every cell of the map, and six fields a cell were six buffer writes.
    // What: A cell without ramp, structure and resource, nearly every cell, has a fixed size and
    // is written at once: level, option tag 0, terrain tag, two flag bytes, two option tags 0.
    // Trade-off: The field order stands here twice; a test compares both with the bytes written by hand.
    fn encode(&self, encoder: &mut Encoder) {
        let Self {
            cliff_level,
            ramp,
            terrain_kind,
            flags,
            occupying_structure,
            occupying_resource,
        } = self;
        if ramp.is_none() && occupying_structure.is_none() && occupying_resource.is_none() {
            let [low, high] = flags.bits().to_le_bytes();
            encoder.write(&[cliff_level.0, 0, terrain_kind.tag(), low, high, 0, 0]);
            return;
        }
        cliff_level.encode(encoder);
        ramp.encode(encoder);
        terrain_kind.encode(encoder);
        flags.encode(encoder);
        occupying_structure.encode(encoder);
        occupying_resource.encode(encoder);
    }
}
// Schema 93 (plan `2026-12-15-swarm-playable` §6): the open footprint after the prior flags.
fields!(PlacedStructure {
    id,
    top_left,
    width,
    height,
    prior_flags,
    ground_open,
    shape
});
// Schema 32 (plan `2026-11-20-resource-footprints` D-11): a leading variant tag, then a box's
// three quarter-cell values or an outline's vertex count and vertices.
impl Canonical for FootprintShape {
    fn encode(&self, encoder: &mut Encoder) {
        match self {
            Self::Box {
                half_width_q,
                half_height_q,
                chamfer_q,
            } => {
                0_u8.encode(encoder);
                half_width_q.encode(encoder);
                half_height_q.encode(encoder);
                chamfer_q.encode(encoder);
            }
            Self::Outline(outline) => {
                1_u8.encode(encoder);
                encoder.length(outline.vertices().len());
                for (x, y) in outline.vertices() {
                    x.encode(encoder);
                    y.encode(encoder);
                }
            }
        }
    }
}
// A placed footprint: its cells, then its outline's lattice points in stored order.
impl Canonical for PlacedFootprint {
    fn encode(&self, encoder: &mut Encoder) {
        self.top_left.encode(encoder);
        self.width.encode(encoder);
        self.height.encode(encoder);
        encoder.length(self.contour().len());
        for point in self.contour() {
            point.x.encode(encoder);
            point.y.encode(encoder);
        }
    }
}
fields!(PlacedResource {
    footprint,
    prior_flags
});
fields!(ResourceNode {
    pos,
    kind,
    remaining,
    cell
} unhashed {
    placed
});
fields!(Watchtower {
    id,
    pos,
    capture_radius,
    reveal_radius,
    controlling_player
});

// Stable explicit tags do not depend on declaration order or Rust enum layout.
/// An enum without payload that encodes as one explicit byte.
trait Tagged {
    /// The variant's byte.
    fn tag(&self) -> u8;
}

macro_rules! tags {
    ($ty:ident { $($variant:ident = $tag:literal),+ $(,)? }) => {
        impl Tagged for $ty {
            fn tag(&self) -> u8 {
                match self { $(Self::$variant => $tag),+ }
            }
        }

        impl Canonical for $ty {
            fn encode(&self, encoder: &mut Encoder) {
                self.tag().encode(encoder);
            }

            fn encode_run(values: &[Self], encoder: &mut Encoder) {
                encoder.write_run(values, |value| [value.tag()]);
            }
        }
    };
}
tags!(AnimState { Constructing = 0, Idle = 1, Walk = 2, Attack = 3, Cast = 4, Die = 5 });
tags!(WeaponVisualKind { None = 0, Hitscan = 1, Projectile = 2, LaserBeam = 3, LightningArc = 4, MeleeSlash = 5 });
tags!(VisibilityState { Unexplored = 0, Fogged = 1, Visible = 2 });
tags!(RampDir { North = 0, South = 1, East = 2, West = 3, NorthEast = 4, NorthWest = 5, SouthEast = 6, SouthWest = 7 });
tags!(TerrainKind { Grass = 0, MetalPlate = 1, Dirt = 2, Abyss = 3 });
tags!(ResourceKind { Mineral = 0, Gas = 1 });
tags!(AttackOrigin { Explicit = 0, Acquired = 1 });
tags!(FollowKind { Move = 0, AcquireMove = 1 });
// Plan `2026-12-20-cleanroom-movement` WP-C2 (schema 98): the clean-room per-unit state.
tags!(CleanroomMode { Idle = 0, Move = 1, Attack = 2, Wait = 3 });
tags!(CommitSide { Left = 0, Right = 1 });
fields!(Episode {
    origin,
    block_remaining,
    far,
    flips,
    boxed_ticks,
    ordinal,
    target
});
fields!(TravelGoal {
    ordinal,
    spot,
    arrival,
    settled
});
fields!(TrapBackoff { level, ticks_left });
fields!(AssignedPlace { target, index, row });
// Plan `2026-12-20-cleanroom-movement` Amendment 23 (B-425): the yield a unit remembers.
fields!(YieldWait { friend, waited });
// Owner answer Q0265 (schema 100): where the unit stands and since which tick.
fields!(Standing { at, since });
// How long an idle unit has been giving way to moving friends (schema 103), and its way
// back (schema 104).
fields!(GiveWay {
    given,
    refusing,
    post,
    quiet,
    stuck
});
// How far a unit has come on its `Move` (schema 105).
fields!(Progress { mark, last, ticks });
fields!(CleanroomMemory {
    mode,
    intent_direction,
    want_speed,
    side,
    side_ticks_left,
    episode,
    trap,
    latched_wait,
    retarget_ticks,
    place,
    blocked,
    travel,
    group,
    arrived,
    yielding,
    standing,
    give_way,
    progress
});
fields!(Cargo { kind, amount });
fields!(UnitTask {
    goal,
    legs,
    gather_ticks,
    return_ticks,
    wait_ticks,
    depot,
    last_node,
    housed_in
});
fields!(Construction {
    remaining_ticks,
    total_ticks,
    hp_per_tick,
    final_hp_residue,
    paid_minerals,
    paid_gas,
    last_worked_tick,
    // Plan `2026-12-10-faction-construction` D-2 (schema 88): who raises the foundation (a tag),
    // the builder hidden inside it (an option tag, then its id and its release byte), and D-8's
    // shield gain per worked tick and final residue.
    raising,
    consumed_builder,
    shields_per_tick,
    final_shields_residue
});
tags!(Raising { Builders = 0, Itself = 1 });
fields!(ConsumedBuilder { unit, release });
fields!(MatchState {
    result,
    participants,
    defeated,
    last_progress,
    hall_owners,
    hall_lost,
    revealed
});

impl Canonical for MatchResult {
    fn encode(&self, encoder: &mut Encoder) {
        match self {
            Self::InProgress => 0_u8.encode(encoder),
            Self::Victory { winner, tick } => {
                1_u8.encode(encoder);
                winner.encode(encoder);
                tick.encode(encoder);
            }
            Self::Draw { tick } => {
                2_u8.encode(encoder);
                tick.encode(encoder);
            }
        }
    }
}

impl Canonical for ProductionItem {
    fn encode(&self, encoder: &mut Encoder) {
        match self {
            Self::Unit(product) => {
                0_u8.encode(encoder);
                product.encode(encoder);
            }
            Self::Research(upgrade) => {
                1_u8.encode(encoder);
                upgrade.encode(encoder);
            }
            // Plan `2026-12-02-morphs-larva-warpin-power` D-6: a structure's morph job.
            Self::Morph(target) => {
                2_u8.encode(encoder);
                target.encode(encoder);
            }
        }
    }
}
tags!(MoverType { Ground = 0, Air = 1, CliffJumper = 2, CliffWalker = 3 });

impl Canonical for WeaponPhase {
    fn encode(&self, encoder: &mut Encoder) {
        match self {
            Self::Ready => 0_u8.encode(encoder),
            Self::RotatingToTarget { target_id } => {
                1_u8.encode(encoder);
                target_id.encode(encoder);
            }
            Self::Windup {
                target_id,
                remaining_ticks,
            } => {
                2_u8.encode(encoder);
                target_id.encode(encoder);
                remaining_ticks.encode(encoder);
            }
            Self::Backswing {
                target_id,
                remaining_ticks,
            } => {
                3_u8.encode(encoder);
                target_id.encode(encoder);
                remaining_ticks.encode(encoder);
            }
            Self::Cooldown => 4_u8.encode(encoder),
        }
    }
}

impl Canonical for TurretIdle {
    fn encode(&self, encoder: &mut Encoder) {
        let (tag, rate) = match *self {
            Self::Hold => (0_u8, SimAngle::ZERO),
            Self::Reset { rate } => (1, rate),
            Self::ResetIfMoving { rate } => (2, rate),
            Self::FollowMovement { rate } => (3, rate),
            Self::Spin { step } => (4, step),
        };
        tag.encode(encoder);
        rate.encode(encoder);
    }
}

// Plan `2026-11-23-vision-and-detection` D-7: the case's tag, then the reveal ticks of `Visible`.
impl Canonical for AttackVisibility {
    fn encode(&self, encoder: &mut Encoder) {
        match self {
            Self::Snapshot => 0_u8.encode(encoder),
            Self::Visible { reveal_ticks } => {
                1_u8.encode(encoder);
                reveal_ticks.encode(encoder);
            }
            Self::Hidden => 2_u8.encode(encoder),
        }
    }
}

// Every player slot's value, in slot order.
impl<T: Canonical> Canonical for PerPlayer<T> {
    fn encode(&self, encoder: &mut Encoder) {
        for value in self {
            value.encode(encoder);
        }
    }
}

impl Canonical for ProjectileTargetLossBehavior {
    fn encode(&self, encoder: &mut Encoder) {
        match self {
            Self::Fizzle => 0_u8.encode(encoder),
            Self::ImpactLastKnownPosition => 1_u8.encode(encoder),
            Self::RetargetNearest { search_radius } => {
                2_u8.encode(encoder);
                search_radius.encode(encoder);
            }
        }
    }
}

// Plan `2026-11-23-production-queue` D-6: a rally's variant tag, then its payload.
impl Canonical for RallyTarget {
    fn encode(&self, encoder: &mut Encoder) {
        match self {
            Self::Point(point) => {
                0_u8.encode(encoder);
                point.encode(encoder);
            }
            Self::Unit(unit) => {
                1_u8.encode(encoder);
                unit.encode(encoder);
            }
            Self::Node(node) => {
                2_u8.encode(encoder);
                node.encode(encoder);
            }
        }
    }
}

// Plan `2026-11-25-rallies` D-2: a route's slot, then its waypoints (count, then each target).
fields!(RallyRoute { slot, waypoints });

impl Canonical for UnitOrder {
    fn encode(&self, encoder: &mut Encoder) {
        match self {
            Self::Idle => 0_u8.encode(encoder),
            // A tag then its point: a tuple encodes its elements in order.
            Self::Move { target } => (1_u8, *target).encode(encoder),
            Self::AttackMove { target } => (2_u8, *target).encode(encoder),
            Self::AttackTarget { target, origin } => {
                3_u8.encode(encoder);
                target.encode(encoder);
                origin.encode(encoder);
            }
            Self::HoldPosition => 4_u8.encode(encoder),
            Self::Stop => 5_u8.encode(encoder),
            Self::UseStim => 6_u8.encode(encoder),
            Self::Produce { unit_type } => {
                7_u8.encode(encoder);
                unit_type.encode(encoder);
            }
            Self::Harvest { target } => {
                8_u8.encode(encoder);
                target.encode(encoder);
            }
            Self::ReturnCargo => 9_u8.encode(encoder),
            Self::Build {
                structure_type,
                cell_x,
                cell_y,
            } => {
                10_u8.encode(encoder);
                structure_type.encode(encoder);
                cell_x.encode(encoder);
                cell_y.encode(encoder);
            }
            Self::CastAbility {
                ability_index,
                target_pos,
                target_entity,
            } => {
                11_u8.encode(encoder);
                ability_index.encode(encoder);
                target_pos.encode(encoder);
                target_entity.encode(encoder);
            }
            Self::Construct { foundation } => {
                12_u8.encode(encoder);
                foundation.encode(encoder);
            }
            Self::CancelConstruction => 13_u8.encode(encoder),
            Self::Research { upgrade } => {
                14_u8.encode(encoder);
                upgrade.encode(encoder);
            }
            Self::CancelProduction { job_index } => {
                15_u8.encode(encoder);
                job_index.encode(encoder);
            }
            Self::Load { carrier } => {
                16_u8.encode(encoder);
                carrier.encode(encoder);
            }
            Self::UnloadAll => 17_u8.encode(encoder),
            Self::SetRally { target, slot } => {
                18_u8.encode(encoder);
                target.encode(encoder);
                slot.encode(encoder);
            }
            Self::Follow { target, kind } => {
                19_u8.encode(encoder);
                target.encode(encoder);
                kind.encode(encoder);
            }
            // Plan `2026-12-01-death-spawns-and-hangar-commands` D-6: instant commands, never in
            // an order queue, encoded for exhaustiveness as `CancelProduction` is.
            Self::HangarBuild => 20_u8.encode(encoder),
            Self::HangarCancelLast => 21_u8.encode(encoder),
            Self::SetHangarAutoBuild { enabled } => {
                22_u8.encode(encoder);
                enabled.encode(encoder);
            }
            // Plan `2026-12-03-movement-work-on-solver` WP-T1: a transport's pickup of a unit.
            Self::LoadUnit { passenger } => {
                23_u8.encode(encoder);
                passenger.encode(encoder);
            }
            // Plan `2026-12-02-creep` WP6: the creep generation switch, an instant command.
            Self::SetCreepGeneration { on } => {
                24_u8.encode(encoder);
                on.encode(encoder);
            }
            // Plan `2026-12-02-morphs-larva-warpin-power` D-5: the morph commands, instant.
            Self::Morph { into } => {
                25_u8.encode(encoder);
                into.encode(encoder);
            }
            Self::CancelMorph => 26_u8.encode(encoder),
            // Plan `2026-12-02-morphs-larva-warpin-power` D-13: the warp-in command, instant.
            Self::WarpIn { product, point } => (27_u8, *product, *point).encode(encoder),
            // Plan `2026-12-07-autocast-toggle` §5 (schema 79): the autocast switch, instant.
            Self::SetAutocast { ability, on } => (28_u8, *ability, *on).encode(encoder),
            // Plan `2026-12-08-liberator-defender-viking-landing` §6 (schema 83).
            // Plan `2026-12-07-transport-unload-cadence` §6 (schema 80) and its Amendment 1, D-A6
            // (schema 81): Unload All At and Load All; plan
            // `2026-12-15-hellbat-archon-battlecruiser` D-5: the merge command.
            Self::SwitchMode { .. }
            | Self::CancelChannel
            | Self::UnloadAt { .. }
            | Self::LoadAll
            | Self::Merge { .. }
            | Self::Surrender => encode_late_order(self, encoder),
        }
    }
}

/// Encodes the orders of the latest schemas: Unload All At, the tag 29 and its point, and Load
/// All, the tag 30 alone (plan `2026-12-07-transport-unload-cadence` §6 and Amendment 1, schemas
/// 80 and 81); a directional mode switch (plan
/// `2026-12-08-liberator-defender-viking-landing` §6, schema 83), the tag 31, its ability index,
/// its direction (0 `Enter`, 1 `Leave`) and its optional point; and the Cancel of a spell channel
/// (plan `2026-12-08-control-spells` §6, schema 85), the tag 32 alone, an instant command encoded
/// for exhaustiveness as `CancelMorph` is; and the merge command (plan
/// `2026-12-15-hellbat-archon-battlecruiser` D-5, §6, schema 94), the tag 33 and its partner as
/// an option tag then the id, an instant command encoded for exhaustiveness likewise; and the
/// surrender, the tag 34 alone, which no unit ever holds, so it moved no digest and no schema. Any
/// other order encodes nothing here.
fn encode_late_order(order: &UnitOrder, encoder: &mut Encoder) {
    match order {
        UnitOrder::UnloadAt { target } => (29_u8, *target).encode(encoder),
        UnitOrder::LoadAll => 30_u8.encode(encoder),
        UnitOrder::CancelChannel => 32_u8.encode(encoder),
        UnitOrder::SwitchMode {
            ability_index,
            direction,
            target,
        } => {
            let direction: u8 = match direction {
                sim_types::ModeDirection::Enter => 0,
                sim_types::ModeDirection::Leave => 1,
            };
            (31_u8, *ability_index, direction).encode(encoder);
            target.encode(encoder);
        }
        UnitOrder::Merge { partner } => (33_u8, *partner).encode(encoder),
        UnitOrder::Surrender => 34_u8.encode(encoder),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::{Canonical, Encoder};
    use xxhash_rust::xxh64::xxh64;

    #[test]
    fn canonical_primitives_match_explicit_little_endian_bytes() {
        let mut encoder = Encoder::new("test");
        0x1234_u16.encode(&mut encoder);
        (-2_i32).encode(&mut encoder);
        Some(0_u8).encode(&mut encoder);
        None::<u8>.encode(&mut encoder);
        "é".encode(&mut encoder);
        // Domain length, UTF-8 domain, schema u32, u16, i32, option tags/payload,
        // then UTF-8 string byte length and its two encoded bytes.
        let bytes = [
            4, 0, 0, 0, 0, 0, 0, 0, b't', b'e', b's', b't', 110, 0, 0, 0, 0x34, 0x12, 0xfe, 0xff,
            0xff, 0xff, 1, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0xc3, 0xa9,
        ];
        assert_eq!(encoder.finish(), xxh64(&bytes, 0));
    }

    fn digest<T: Canonical + ?Sized>(value: &T) -> u64 {
        let mut encoder = Encoder::new("test");
        value.encode(&mut encoder);
        encoder.finish()
    }

    /// Phase 9 WP12 (D-6): weapon and armor classes moved from Rust enums with explicit checksum
    /// tags into `factions.ron`. Each shipped class ID equals its former tag and encodes as the
    /// same single byte, alone, in an `Option` and as a level-map key, so no recorded checksum
    /// or golden replay changes.
    #[test]
    fn shipped_class_ids_encode_exactly_as_the_former_enum_tags() -> crate::error::SimResult<()> {
        use sim_types::{ArmorClassId, WeaponClassId};
        use std::collections::BTreeMap;
        // (slug, former tag) in the former declaration order of `WeaponClass` and `ArmorClass`.
        // The Nocturne Coven's classes (plan 2026-12-09-nocturne-coven-faction D-5) were never enum
        // tags; they follow at the next unused IDs and encode by the same rule.
        const WEAPON_TAGS: [(&str, u8); 11] = [
            ("directorate_infantry_weapons", 0),
            ("directorate_vehicle_weapons", 1),
            ("directorate_ship_weapons", 2),
            ("enclave_ground_weapons", 3),
            ("enclave_air_weapons", 4),
            ("swarm_melee_attacks", 5),
            ("swarm_missile_attacks", 6),
            ("swarm_flyer_attacks", 7),
            ("coven_melee_attacks", 8),
            ("coven_missile_attacks", 9),
            ("coven_flyer_attacks", 10),
        ];
        const ARMOR_TAGS: [(&str, u8); 8] = [
            ("directorate_infantry_armor", 0),
            ("directorate_vehicle_plating", 1),
            ("enclave_ground_armor", 2),
            ("enclave_air_armor", 3),
            ("swarm_ground_carapace", 4),
            ("swarm_flyer_carapace", 5),
            ("coven_ground_armor", 6),
            ("coven_flyer_armor", 7),
        ];
        let factions = crate::test_support::shipped_factions();
        assert_eq!(factions.weapon_classes().count(), WEAPON_TAGS.len());
        assert_eq!(factions.armor_classes().count(), ARMOR_TAGS.len());
        let mut weapon_levels = (BTreeMap::new(), BTreeMap::new());
        for (slug, tag) in WEAPON_TAGS {
            let id = factions.resolve_weapon_class("test", slug)?;
            assert_eq!(id, WeaponClassId(tag), "{slug}");
            assert_eq!(digest(&Some(id)), digest(&Some(tag)), "{slug}");
            weapon_levels.0.insert(id, tag + 1);
            weapon_levels.1.insert(tag, tag + 1);
        }
        assert_eq!(digest(&weapon_levels.0), digest(&weapon_levels.1));
        let mut armor_levels = (BTreeMap::new(), BTreeMap::new());
        for (slug, tag) in ARMOR_TAGS {
            let id = factions.resolve_armor_class("test", slug)?;
            assert_eq!(id, ArmorClassId(tag), "{slug}");
            assert_eq!(digest(&id), digest(&tag), "{slug}");
            armor_levels.0.insert(id, tag + 1);
            armor_levels.1.insert(tag, tag + 1);
        }
        assert_eq!(digest(&armor_levels.0), digest(&armor_levels.1));
        Ok(())
    }

    #[test]
    fn digest_does_not_depend_on_how_fields_meet_the_buffer() {
        // Straddles the buffer boundary and then exceeds the whole buffer in one field.
        for length in [
            1,
            super::ENCODER_BUFFER_BYTES - 1,
            super::ENCODER_BUFFER_BYTES,
            3 * super::ENCODER_BUFFER_BYTES,
        ] {
            let text = "x".repeat(length);
            let mut encoder = Encoder::new("test");
            7_u32.encode(&mut encoder);
            text.as_str().encode(&mut encoder);
            let mut bytes = vec![4, 0, 0, 0, 0, 0, 0, 0, b't', b'e', b's', b't', 110, 0, 0, 0];
            bytes.extend([7, 0, 0, 0]);
            bytes.extend((length as u64).to_le_bytes());
            bytes.extend(text.as_bytes());
            assert_eq!(encoder.finish(), xxh64(&bytes, 0));
        }
    }

    #[test]
    fn production_queue_encodes_all_four_remaining_tick_bytes() {
        let queue: std::collections::VecDeque<crate::production::ProductionJob> =
            [crate::production::ProductionJob {
                item: crate::production::ProductionItem::Unit(sim_types::UnitTypeId(0x1234)),
                remaining_ticks: 65_537,
                total_ticks: 2,
                reserved_supply: sim_types::Supply::from_halves(0x1234_5678),
                in_production: true,
                paid_minerals: 3,
                paid_gas: 4,
            }]
            .into();
        // Domain length and bytes, schema version, queue length, item tag, archetype u16,
        // then the full remaining duration u32 (0x0001_0001), total, supply (its half count), the
        // started flag and payments.
        let bytes = [
            4, 0, 0, 0, 0, 0, 0, 0, b't', b'e', b's', b't', 110, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0,
            0, 0x34, 0x12, 1, 0, 1, 0, 2, 0, 0, 0, 0x78, 0x56, 0x34, 0x12, 1, 3, 0, 0, 0, 4, 0, 0,
            0,
        ];
        assert_eq!(digest(&queue), xxh64(&bytes, 0));
    }

    /// Plan `2026-11-23-production-queue` D-6: a rally encodes its tag (0 point, 1 unit, 2 node)
    /// and then every byte of its payload.
    #[test]
    fn rally_targets_encode_their_tag_and_payload() {
        use sim_types::{EntityId, RallyTarget, ResourceNodeId, SimScalar, SimVec2};
        let header = [4, 0, 0, 0, 0, 0, 0, 0, b't', b'e', b's', b't', 110, 0, 0, 0];
        let point = SimVec2::new(SimScalar::from_raw(0x0102), SimScalar::from_raw(-1));
        let mut bytes = header.to_vec();
        bytes.push(0);
        bytes.extend(0x0102_i64.to_le_bytes());
        bytes.extend((-1_i64).to_le_bytes());
        assert_eq!(digest(&RallyTarget::Point(point)), xxh64(&bytes, 0));
        let mut bytes = header.to_vec();
        bytes.extend([1, 0x78, 0x56, 0x34, 0x12]);
        assert_eq!(
            digest(&RallyTarget::Unit(EntityId(0x1234_5678))),
            xxh64(&bytes, 0)
        );
        let mut bytes = header.to_vec();
        bytes.extend([2, 0x78, 0x56, 0x34, 0x12]);
        assert_eq!(
            digest(&RallyTarget::Node(ResourceNodeId(0x1234_5678))),
            xxh64(&bytes, 0)
        );
    }

    /// Plan `2026-11-25-rallies` D-2: a structure's routes encode the route count, then per
    /// route its slot byte, its waypoint count and each waypoint's tag and payload, after the
    /// domain and the schema (60 since plan `2026-11-28-missile-movers-b52` D-5).
    #[test]
    fn rally_routes_encode_their_count_slot_and_waypoints() {
        use sim_types::{EntityId, RallyRoute, RallyTarget, ResourceNodeId};
        let header = [4, 0, 0, 0, 0, 0, 0, 0, b't', b'e', b's', b't', 110, 0, 0, 0];
        let count = |n: u64| n.to_le_bytes();
        // No route.
        let mut bytes = header.to_vec();
        bytes.extend(count(0));
        assert_eq!(digest(&Vec::<RallyRoute>::new()), xxh64(&bytes, 0));
        // One route of two targets in slot 1.
        let route = RallyRoute {
            slot: 1,
            waypoints: vec![
                RallyTarget::Unit(EntityId(0x1234_5678)),
                RallyTarget::Node(ResourceNodeId(9)),
            ],
        };
        let mut bytes = header.to_vec();
        bytes.extend(count(1));
        bytes.push(1);
        bytes.extend(count(2));
        bytes.extend([1, 0x78, 0x56, 0x34, 0x12]);
        bytes.extend([2, 9, 0, 0, 0]);
        assert_eq!(digest(&vec![route.clone()]), xxh64(&bytes, 0));
        // Two routes, slot 0 first.
        let first = RallyRoute::single(0, RallyTarget::Node(ResourceNodeId(3)));
        let mut bytes = header.to_vec();
        bytes.extend(count(2));
        bytes.push(0);
        bytes.extend(count(1));
        bytes.extend([2, 3, 0, 0, 0]);
        bytes.push(1);
        bytes.extend(count(2));
        bytes.extend([1, 0x78, 0x56, 0x34, 0x12]);
        bytes.extend([2, 9, 0, 0, 0]);
        assert_eq!(digest(&vec![first, route]), xxh64(&bytes, 0));
    }

    /// The test encoder's header: the domain's length and bytes, then the schema.
    fn header() -> Vec<u8> {
        let mut bytes = vec![4, 0, 0, 0, 0, 0, 0, 0, b't', b'e', b's', b't'];
        bytes.extend(super::super::CHECKSUM_SCHEMA_VERSION.to_le_bytes());
        bytes
    }

    /// Plan `2026-12-02-morphs-larva-warpin-power` WP1: a unit morph's progress encodes its
    /// source, target, exact remaining and total ticks, payments and supply increment, in order.
    #[test]
    fn a_morph_progress_encodes_its_fields_in_order() {
        use crate::production::MorphProgress;
        use sim_types::{SimScalar, UnitTypeId};
        let progress = MorphProgress {
            source: UnitTypeId(0x0102),
            target: UnitTypeId(0x0304),
            remaining: SimScalar::from_raw(0x0506),
            total: SimScalar::from_raw(-2),
            paid_minerals: 7,
            paid_gas: 8,
            supply_delta: sim_types::Supply::from_halves(9),
        };
        let mut bytes = header();
        bytes.extend([1, 0x02, 0x01, 0x04, 0x03]);
        bytes.extend(0x0506_i64.to_le_bytes());
        bytes.extend((-2_i64).to_le_bytes());
        bytes.extend([7, 0, 0, 0, 8, 0, 0, 0, 9, 0, 0, 0]);
        assert_eq!(digest(&Some(progress)), xxh64(&bytes, 0));
        let mut none = header();
        none.push(0);
        assert_eq!(digest(&None::<MorphProgress>), xxh64(&none, 0));
    }

    /// Plan `2026-12-02-morphs-larva-warpin-power` WP1: a structure's morph job is the item tag
    /// 2 and its target; the morph commands are the order tags 25 (with the target) and 26.
    #[test]
    fn the_morph_job_and_commands_encode_their_tags() {
        use crate::production::ProductionItem;
        use sim_types::{UnitOrder, UnitTypeId};
        let mut bytes = header();
        bytes.extend([2, 0x34, 0x12]);
        assert_eq!(
            digest(&ProductionItem::Morph(UnitTypeId(0x1234))),
            xxh64(&bytes, 0)
        );
        let mut bytes = header();
        bytes.extend([25, 0x34, 0x12]);
        let order = UnitOrder::Morph {
            into: UnitTypeId(0x1234),
        };
        assert_eq!(digest(&order), xxh64(&bytes, 0));
        let mut bytes = header();
        bytes.push(26);
        assert_eq!(digest(&UnitOrder::CancelMorph), xxh64(&bytes, 0));
    }

    /// Plan `2026-12-02-morphs-larva-warpin-power` WP1: an entity's morph is hashed, so two
    /// entities that differ only in it differ in the checksum.
    #[test]
    fn an_entity_hashes_its_morph() -> Result<(), Box<dyn std::error::Error>> {
        use crate::production::MorphProgress;
        use sim_types::{EntityId, PlayerId, SimScalar, SimVec2};
        let catalogs = crate::test_support::shipped_catalogs();
        let arch = catalogs.units.archetypes().next().ok_or("a row")?;
        let still = crate::Entity::from_archetype(EntityId(1), PlayerId(0), SimVec2::ZERO, arch);
        let mut morphing = still.clone();
        morphing.morph = Some(MorphProgress {
            source: arch.unit_type_id,
            target: arch.unit_type_id,
            remaining: SimScalar::ONE,
            total: SimScalar::ONE,
            paid_minerals: 0,
            paid_gas: 0,
            supply_delta: sim_types::Supply::ZERO,
        });
        assert_ne!(digest(&still), digest(&morphing));
        Ok(())
    }

    /// Plan `2026-12-02-morphs-larva-warpin-power` WP7: a spawner's state encodes its natural
    /// accumulator, its injects (a count, then each inject's larva and exact remainder), its
    /// waiting larva and release accumulator, and its larva (a count, then each id); a larva's
    /// link its spawner, anchor and wander accumulator.
    #[test]
    fn a_spawner_state_and_a_larva_link_encode_their_fields_in_order() {
        use crate::larva::{LarvaLink, LarvaState, QueuedInject};
        use sim_types::{EntityId, SimScalar, SimVec2};
        let state = LarvaState {
            spawn_progress: SimScalar::from_raw(1),
            injects: vec![QueuedInject {
                count: 3,
                remaining: SimScalar::from_raw(-2),
            }],
            pending_release: 0x0405,
            release_progress: SimScalar::from_raw(6),
            larva: vec![EntityId(0x0708), EntityId(9)],
        };
        let mut bytes = header();
        bytes.extend(1_i64.to_le_bytes());
        bytes.extend(1_u64.to_le_bytes());
        bytes.push(3);
        bytes.extend((-2_i64).to_le_bytes());
        bytes.extend([0x05, 0x04]);
        bytes.extend(6_i64.to_le_bytes());
        bytes.extend(2_u64.to_le_bytes());
        bytes.extend([0x08, 0x07, 0, 0, 9, 0, 0, 0]);
        assert_eq!(digest(&state), xxh64(&bytes, 0));
        let link = LarvaLink {
            spawner: EntityId(0x0A0B),
            anchor: SimVec2::new(SimScalar::from_raw(12), SimScalar::from_raw(13)),
            wander_remaining: SimScalar::from_raw(14),
        };
        let mut bytes = header();
        bytes.extend([0x0B, 0x0A, 0, 0]);
        bytes.extend(12_i64.to_le_bytes());
        bytes.extend(13_i64.to_le_bytes());
        bytes.extend(14_i64.to_le_bytes());
        assert_eq!(digest(&link), xxh64(&bytes, 0));
    }

    /// Plan `2026-12-05-half-unit-supply` §5: a supply amount encodes its count of half units
    /// as a `u32`, so half a supply and one supply differ.
    #[test]
    fn a_supply_encodes_its_half_count() {
        use sim_types::Supply;
        let mut bytes = header();
        bytes.extend(3_u32.to_le_bytes());
        assert_eq!(digest(&Supply::from_halves(3)), xxh64(&bytes, 0));
        assert_ne!(digest(&Supply::HALF), digest(&Supply::ONE));
    }

    /// Plan `2026-12-05-half-unit-supply` §5: an entity's captured supply and a player's supply
    /// are hashed as half units: one supply encodes as two halves.
    #[test]
    fn entities_and_players_encode_supply_as_halves() -> Result<(), Box<dyn std::error::Error>> {
        use sim_types::{EntityId, PlayerId, SimVec2, Supply};
        let catalogs = crate::test_support::shipped_catalogs();
        let arch = catalogs.units.archetypes().next().ok_or("a row")?;
        let mut unit = crate::Entity::from_archetype(EntityId(1), PlayerId(0), SimVec2::ZERO, arch);
        unit.captured_supply_used = Supply::ONE;
        let one = digest(&unit);
        unit.captured_supply_used = Supply::from_halves(2);
        assert_eq!(digest(&unit), one, "one supply is two halves");
        unit.captured_supply_used = Supply::HALF;
        assert_ne!(digest(&unit), one);
        let resources = crate::PlayerResources {
            minerals: 0,
            gas: 0,
            supply_used: Supply::ONE,
            supply_max: Supply::whole(200),
            supply_provided_total: Supply::from_halves(3),
        };
        let mut bytes = header();
        bytes.extend([0, 0, 0, 0, 0, 0, 0, 0]);
        bytes.extend([2, 0, 0, 0]);
        bytes.extend(400_u32.to_le_bytes());
        bytes.extend([3, 0, 0, 0]);
        assert_eq!(digest(&resources), xxh64(&bytes, 0));
        Ok(())
    }

    /// Plan `2026-12-20-cleanroom-movement` WP-C2: the clean-room state is hashed under schema
    /// 98, the step after the heal-repair schema 95 (the healing and the healer autocast key,
    /// plan `2026-12-16-heal-and-repair` §6) and the released Horizon trial numbers 96 and 97;
    /// its remembered yield (Amendment 23) under 99 (landing L-1, Amendment 24 (b) B-5); where it
    /// stands and since when under 100 (owner answer Q0265); what ends a match that stands still
    /// or hides under 101 ([`crate::match_state`]). Schema 102 drops the state only the deleted
    /// movement code wrote (WP-C10); 103 adds how long an idle unit has been giving way;
    /// 104 its way back; 105 how far a `Move` has come; 106 the point it arrived at;
    /// 107 whether a carrier stops on its way for its passengers; 108 that it arrived (a flag
    /// again) and whether its travel spot is final; 109 a producer's credit; 110 the structure a module serves.
    #[test]
    fn the_schema_is_110() {
        assert_eq!(super::super::CHECKSUM_SCHEMA_VERSION, 110);
    }

    /// Plan `2026-12-20-cleanroom-movement` WP-C2, §8: the clean-room memory encodes its mode
    /// tag, intent direction, want-speed, commitment, trap back-off, latched wait, retarget clock
    /// and assigned place, then the stall count, travel goal, group, arrival and (Amendment 23)
    /// the remembered yield, then where the unit stands and since when (Q0265) and how long
    /// it has been giving way, then how far its `Move` has come, in that order, byte for byte.
    #[test]
    #[expect(
        clippy::too_many_lines,
        reason = "test: one entry per field, listed flat"
    )]
    fn a_cleanroom_memory_encodes_its_fields_in_order() {
        use crate::movement::cleanroom::memory::{
            AssignedPlace, CleanroomMemory, CleanroomMode, CommitSide, Episode, GiveWay, Progress,
            Standing, TrapBackoff, TravelGoal, YieldWait,
        };
        use sim_types::{EntityId, SimScalar, SimVec2};
        let raw = |v: i64| v.to_le_bytes();
        // The default: idle, zero vectors, no side, no episode, no trap, no wait, clock 0, no
        // place, not stalled, no travel goal, no group, not arrived.
        let mut bytes = header();
        bytes.push(0);
        bytes.extend(raw(0));
        bytes.extend(raw(0));
        bytes.extend(raw(0));
        bytes.push(0);
        bytes.extend([0, 0]);
        bytes.push(0);
        bytes.extend([0, 0, 0]);
        bytes.push(0);
        bytes.extend([0, 0]);
        bytes.push(0);
        bytes.extend([0, 0]);
        bytes.push(0);
        bytes.extend([0, 0, 0, 0]);
        bytes.push(0);
        bytes.push(0);
        bytes.push(0);
        bytes.extend([0; 9]);
        bytes.push(0);
        assert_eq!(digest(&CleanroomMemory::default()), xxh64(&bytes, 0));
        // Every field set.
        let memory = CleanroomMemory {
            mode: CleanroomMode::Wait,
            intent_direction: SimVec2::new(SimScalar::from_raw(0x0102), SimScalar::from_raw(-3)),
            want_speed: SimScalar::from_raw(0x0405),
            side: Some(CommitSide::Right),
            side_ticks_left: 0x0b0c,
            episode: Some(Episode {
                origin: SimVec2::new(SimScalar::from_raw(6), SimScalar::from_raw(7)),
                block_remaining: SimScalar::from_raw(0x22),
                far: true,
                flips: 8,
                boxed_ticks: 0x090a,
                ordinal: 0x2324_2526,
                target: Some(EntityId(0x2728_292a)),
            }),
            trap: TrapBackoff {
                level: 13,
                ticks_left: 0x0e0f,
            },
            latched_wait: true,
            retarget_ticks: 0x1011,
            place: Some(AssignedPlace {
                target: EntityId(0x1213_1415),
                index: 0x1617,
                row: 0x18,
            }),
            blocked: 0x1920,
            travel: Some(TravelGoal {
                ordinal: 0x3132_3334,
                spot: SimVec2::new(SimScalar::from_raw(0x35), SimScalar::from_raw(0x36)),
                arrival: SimScalar::from_raw(0x37),
                settled: true,
            }),
            group: 0x4142_4344,
            arrived: true,
            yielding: Some(YieldWait {
                friend: EntityId(0x5152_5354),
                waited: 0x5556,
            }),
            standing: Some(Standing {
                at: SimVec2::new(SimScalar::from_raw(0x61), SimScalar::from_raw(0x62)),
                since: 0x6364_6566,
            }),
            give_way: GiveWay {
                given: 0x7172,
                refusing: 0x7374,
                post: Some(SimVec2::new(
                    SimScalar::from_raw(0x75),
                    SimScalar::from_raw(0x76),
                )),
                quiet: 0x7778,
                stuck: 0x797a,
            },
            progress: Some(Progress {
                mark: SimScalar::from_raw(0x81),
                last: SimScalar::from_raw(0x82),
                ticks: 0x8384,
            }),
        };
        let mut bytes = header();
        bytes.push(3);
        bytes.extend(raw(0x0102));
        bytes.extend(raw(-3));
        bytes.extend(raw(0x0405));
        bytes.extend([1, 1]);
        bytes.extend([0x0c, 0x0b]);
        bytes.push(1);
        bytes.extend(raw(6));
        bytes.extend(raw(7));
        bytes.extend(raw(0x22));
        bytes.extend([1, 8, 0x0a, 0x09]);
        bytes.extend([0x26, 0x25, 0x24, 0x23]);
        bytes.extend([1, 0x2a, 0x29, 0x28, 0x27]);
        bytes.extend([13, 0x0f, 0x0e]);
        bytes.push(1);
        bytes.extend([0x11, 0x10]);
        bytes.extend([1, 0x15, 0x14, 0x13, 0x12, 0x17, 0x16, 0x18]);
        bytes.extend([0x20, 0x19]);
        bytes.push(1);
        bytes.extend([0x34, 0x33, 0x32, 0x31]);
        bytes.extend(raw(0x35));
        bytes.extend(raw(0x36));
        bytes.extend(raw(0x37));
        bytes.push(1);
        bytes.extend([0x44, 0x43, 0x42, 0x41]);
        bytes.push(1);
        bytes.extend([1, 0x54, 0x53, 0x52, 0x51, 0x56, 0x55]);
        bytes.push(1);
        bytes.extend(raw(0x61));
        bytes.extend(raw(0x62));
        bytes.extend([0x66, 0x65, 0x64, 0x63]);
        bytes.extend([0x72, 0x71, 0x74, 0x73, 1]);
        bytes.extend(raw(0x75));
        bytes.extend(raw(0x76));
        bytes.extend([0x78, 0x77, 0x7a, 0x79]);
        bytes.push(1);
        bytes.extend(raw(0x81));
        bytes.extend(raw(0x82));
        bytes.extend([0x84, 0x83]);
        assert_eq!(digest(&memory), xxh64(&bytes, 0));
    }

    /// Plan `2026-12-20-cleanroom-movement` WP-C2, §8: two entities differing only in one field of
    /// their clean-room memory digest differently, for every field; the mode tags and sides are
    /// distinct.
    #[test]
    #[expect(
        clippy::too_many_lines,
        reason = "test: one variant per hashed field, listed flat"
    )]
    fn an_entity_hashes_its_cleanroom_memory() -> Result<(), Box<dyn std::error::Error>> {
        use crate::movement::cleanroom::memory::{
            AssignedPlace, CleanroomMemory, CleanroomMode, CommitSide, Episode, GiveWay, Progress,
            Standing, TrapBackoff, TravelGoal, YieldWait,
        };
        use sim_types::{EntityId, PlayerId, SimScalar, SimVec2};
        let catalogs = crate::test_support::shipped_catalogs();
        let arch = catalogs.units.archetypes().next().ok_or("a row")?;
        let still = crate::Entity::from_archetype(EntityId(1), PlayerId(0), SimVec2::ZERO, arch);
        let base = still.cleanroom;
        let episode = Episode {
            origin: SimVec2::ZERO,
            block_remaining: SimScalar::ZERO,
            far: false,
            flips: 0,
            boxed_ticks: 0,
            ordinal: 0,
            target: None,
        };
        let way = |mark, last, ticks| Progress {
            mark: SimScalar::from_raw(mark),
            last: SimScalar::from_raw(last),
            ticks,
        };
        let variants = [
            CleanroomMemory {
                mode: CleanroomMode::Move,
                ..base
            },
            CleanroomMemory {
                mode: CleanroomMode::Attack,
                ..base
            },
            CleanroomMemory {
                mode: CleanroomMode::Wait,
                ..base
            },
            CleanroomMemory {
                intent_direction: SimVec2::new(SimScalar::ONE, SimScalar::ZERO),
                ..base
            },
            CleanroomMemory {
                want_speed: SimScalar::from_raw(1),
                ..base
            },
            CleanroomMemory {
                side: Some(CommitSide::Left),
                ..base
            },
            CleanroomMemory {
                side: Some(CommitSide::Right),
                ..base
            },
            CleanroomMemory {
                side_ticks_left: 1,
                ..base
            },
            CleanroomMemory {
                episode: Some(episode),
                ..base
            },
            CleanroomMemory {
                episode: Some(Episode {
                    far: true,
                    ..episode
                }),
                ..base
            },
            CleanroomMemory { blocked: 1, ..base },
            CleanroomMemory {
                travel: Some(TravelGoal {
                    ordinal: 0,
                    spot: SimVec2::ZERO,
                    arrival: SimScalar::ZERO,
                    settled: false,
                }),
                ..base
            },
            CleanroomMemory {
                travel: Some(TravelGoal {
                    ordinal: 0,
                    spot: SimVec2::ZERO,
                    arrival: SimScalar::ZERO,
                    settled: true,
                }),
                ..base
            },
            CleanroomMemory { group: 1, ..base },
            CleanroomMemory {
                arrived: true,
                ..base
            },
            CleanroomMemory {
                trap: TrapBackoff {
                    level: 1,
                    ticks_left: 0,
                },
                ..base
            },
            CleanroomMemory {
                latched_wait: true,
                ..base
            },
            CleanroomMemory {
                retarget_ticks: 1,
                ..base
            },
            CleanroomMemory {
                place: Some(AssignedPlace {
                    target: EntityId(2),
                    index: 0,
                    row: 0,
                }),
                ..base
            },
            CleanroomMemory {
                yielding: Some(YieldWait {
                    friend: EntityId(2),
                    waited: 1,
                }),
                ..base
            },
            CleanroomMemory {
                yielding: Some(YieldWait {
                    friend: EntityId(2),
                    waited: 2,
                }),
                ..base
            },
            CleanroomMemory {
                standing: Some(Standing {
                    at: SimVec2::ZERO,
                    since: 0,
                }),
                ..base
            },
            CleanroomMemory {
                standing: Some(Standing {
                    at: SimVec2::ZERO,
                    since: 1,
                }),
                ..base
            },
            CleanroomMemory {
                standing: Some(Standing {
                    at: SimVec2::X_AXIS,
                    since: 0,
                }),
                ..base
            },
            CleanroomMemory {
                give_way: GiveWay {
                    given: 1,
                    ..GiveWay::default()
                },
                ..base
            },
            CleanroomMemory {
                give_way: GiveWay {
                    refusing: 1,
                    ..GiveWay::default()
                },
                ..base
            },
            CleanroomMemory {
                give_way: GiveWay {
                    post: Some(SimVec2::ZERO),
                    ..GiveWay::default()
                },
                ..base
            },
            CleanroomMemory {
                give_way: GiveWay {
                    quiet: 1,
                    ..GiveWay::default()
                },
                ..base
            },
            CleanroomMemory {
                give_way: GiveWay {
                    stuck: 1,
                    ..GiveWay::default()
                },
                ..base
            },
            CleanroomMemory {
                progress: Some(way(0, 0, 0)),
                ..base
            },
            CleanroomMemory {
                progress: Some(way(1, 0, 0)),
                ..base
            },
            CleanroomMemory {
                progress: Some(way(0, 1, 0)),
                ..base
            },
            CleanroomMemory {
                progress: Some(way(0, 0, 1)),
                ..base
            },
        ];
        let mut digests = vec![digest(&still)];
        for memory in variants {
            let mut changed = still.clone();
            changed.cleanroom = memory;
            digests.push(digest(&changed));
        }
        let count = digests.len();
        digests.sort_unstable();
        digests.dedup();
        assert_eq!(digests.len(), count, "every variant digests differently");
        Ok(())
    }

    /// Plan `2026-12-15-hellbat-archon-battlecruiser` P-19: two entities differing only in their
    /// merge partner or forming countdown digest differently, as do the countdown's presence and
    /// its value.
    #[test]
    fn an_entity_hashes_its_merge() -> Result<(), Box<dyn std::error::Error>> {
        use crate::world::merge::MergeState;
        use sim_types::{EntityId, PlayerId, SimScalar, SimVec2};
        let catalogs = crate::test_support::shipped_catalogs();
        let arch = catalogs.units.archetypes().next().ok_or("a row")?;
        let still = crate::Entity::from_archetype(EntityId(1), PlayerId(0), SimVec2::ZERO, arch);
        let states = [
            MergeState::default(),
            MergeState {
                with: Some(EntityId(2)),
                remaining: None,
            },
            MergeState {
                with: Some(EntityId(3)),
                remaining: None,
            },
            MergeState {
                with: None,
                remaining: Some(SimScalar::ONE),
            },
            MergeState {
                with: None,
                remaining: Some(SimScalar::from_num(2)),
            },
        ];
        let digests: Vec<u64> = states
            .iter()
            .map(|state| {
                let mut unit = still.clone();
                unit.merge = *state;
                digest(&unit)
            })
            .collect();
        for (i, a) in digests.iter().enumerate() {
            for b in &digests[i + 1..] {
                assert_ne!(a, b, "every merge state digests apart");
            }
        }
        Ok(())
    }

    /// Plan `2026-12-15-hellbat-archon-battlecruiser` P-19: two entities differing only in one
    /// field of their cast prep or finish hold, or in either hold's presence, digest differently.
    #[test]
    fn an_entity_hashes_its_cast_holds() -> Result<(), Box<dyn std::error::Error>> {
        use crate::world::prep::{AbilityFinish, AbilityPrep, CastHolds};
        use sim_types::{EntityId, PlayerId, SimScalar, SimVec2};
        let catalogs = crate::test_support::shipped_catalogs();
        let arch = catalogs.units.archetypes().next().ok_or("a row")?;
        let still = crate::Entity::from_archetype(EntityId(1), PlayerId(0), SimVec2::ZERO, arch);
        let prep = AbilityPrep {
            ability: 0,
            target_pos: None,
            target_entity: Some(EntityId(2)),
            remaining: 54,
        };
        let finish = AbilityFinish {
            ability: 1,
            remaining: 133,
        };
        let holds = [
            CastHolds::default(),
            CastHolds {
                prep: Some(prep),
                finish: None,
            },
            CastHolds {
                prep: Some(AbilityPrep { ability: 1, ..prep }),
                finish: None,
            },
            CastHolds {
                prep: Some(AbilityPrep {
                    target_pos: Some(SimVec2::new(SimScalar::ONE, SimScalar::ONE)),
                    ..prep
                }),
                finish: None,
            },
            CastHolds {
                prep: Some(AbilityPrep {
                    target_entity: Some(EntityId(3)),
                    ..prep
                }),
                finish: None,
            },
            CastHolds {
                prep: Some(AbilityPrep {
                    remaining: 53,
                    ..prep
                }),
                finish: None,
            },
            CastHolds {
                prep: None,
                finish: Some(finish),
            },
            CastHolds {
                prep: None,
                finish: Some(AbilityFinish {
                    ability: 0,
                    ..finish
                }),
            },
            CastHolds {
                prep: None,
                finish: Some(AbilityFinish {
                    remaining: 132,
                    ..finish
                }),
            },
        ];
        let digests: Vec<u64> = holds
            .iter()
            .map(|state| {
                let mut unit = still.clone();
                unit.holds = *state;
                digest(&unit)
            })
            .collect();
        for (i, a) in digests.iter().enumerate() {
            for b in &digests[i + 1..] {
                assert_ne!(a, b, "every cast hold digests apart");
            }
        }
        Ok(())
    }

    /// Plan `2026-12-16-heal-and-repair` §6 (schema 95): an entity's healing is hashed, each of
    /// its fields (none, the ability, the target, each running cost) apart; and the healer's
    /// autocast key digests apart from every other key and by its holder and index.
    #[test]
    fn an_entity_hashes_its_healing_and_the_healer_key() -> Result<(), Box<dyn std::error::Error>> {
        use crate::world::healing::HealingState;
        use sim_types::{AutocastKey, EntityId, PlayerId, SimScalar, SimVec2, UnitTypeId};
        let catalogs = crate::test_support::shipped_catalogs();
        let arch = catalogs.units.archetypes().next().ok_or("a row")?;
        let still = crate::Entity::from_archetype(EntityId(1), PlayerId(0), SimVec2::ZERO, arch);
        let state = HealingState {
            ability: 0,
            target: EntityId(2),
            owed: [SimScalar::ZERO; 2],
        };
        let half = SimScalar::HALF;
        let healings = [
            None,
            Some(state),
            Some(HealingState {
                ability: 1,
                ..state
            }),
            Some(HealingState {
                target: EntityId(3),
                ..state
            }),
            Some(HealingState {
                owed: [half, SimScalar::ZERO],
                ..state
            }),
            Some(HealingState {
                owed: [SimScalar::ZERO, half],
                ..state
            }),
        ];
        let digests: Vec<u64> = healings
            .iter()
            .map(|healing| {
                let mut unit = still.clone();
                unit.healing = *healing;
                digest(&unit)
            })
            .collect();
        for (i, a) in digests.iter().enumerate() {
            for b in &digests[i + 1..] {
                assert_ne!(a, b, "every healing digests apart");
            }
        }
        let keys = [
            AutocastKey::AttackDash,
            AutocastKey::LeaveMode { mode: 0 },
            AutocastKey::Ability {
                holder: UnitTypeId(1),
                index: 0,
            },
            AutocastKey::Ability {
                holder: UnitTypeId(17),
                index: 0,
            },
            AutocastKey::Ability {
                holder: UnitTypeId(1),
                index: 1,
            },
        ];
        let digests: Vec<u64> = keys.iter().map(digest).collect();
        for (i, a) in digests.iter().enumerate() {
            for b in &digests[i + 1..] {
                assert_ne!(a, b, "every autocast key digests apart");
            }
        }
        Ok(())
    }

    /// Plan `2026-12-15-hellbat-archon-battlecruiser` P-19: two effect contexts differing only
    /// in the root cast point, or its presence, digest differently.
    #[test]
    fn an_effect_context_hashes_its_cast_point() {
        use sim_types::{AbilitySource, EffectContext, EffectTarget, PlayerId, SimScalar, SimVec2};
        let base = EffectContext {
            owner: PlayerId(0),
            caster: None,
            ability: AbilitySource::default(),
            origin: SimVec2::ZERO,
            source_point: SimVec2::ZERO,
            target: EffectTarget::Point(SimVec2::ZERO),
            cast_point: None,
        };
        let here = EffectContext {
            cast_point: Some(SimVec2::ZERO),
            ..base
        };
        let there = EffectContext {
            cast_point: Some(SimVec2::new(SimScalar::ONE, SimScalar::ZERO)),
            ..base
        };
        assert_ne!(digest(&base), digest(&here));
        assert_ne!(digest(&here), digest(&there));
    }

    /// Plan `2026-12-15-hellbat-archon-battlecruiser` §6, P-19: the merge command encodes the tag
    /// 33 then its partner as an option, and digests unlike every other payload-free order.
    #[test]
    fn the_merge_command_encodes_its_tag_and_partner() {
        use sim_types::{EntityId, UnitOrder};
        let mut bytes = header();
        bytes.extend([33, 0]);
        let pair_selection = UnitOrder::Merge { partner: None };
        assert_eq!(digest(&pair_selection), xxh64(&bytes, 0));
        let mut bytes = header();
        bytes.extend([33, 1]);
        bytes.extend(7_u32.to_le_bytes());
        let with_seven = UnitOrder::Merge {
            partner: Some(EntityId(7)),
        };
        assert_eq!(digest(&with_seven), xxh64(&bytes, 0));
        for other in [
            UnitOrder::CancelChannel,
            UnitOrder::LoadAll,
            UnitOrder::CancelMorph,
            UnitOrder::Stop,
            UnitOrder::Surrender,
        ] {
            assert_ne!(digest(&pair_selection), digest(&other));
        }
    }

    /// Plan `2026-12-13-sc2-ability-mode-and-slop-gaps` P-16: two entities differing only in
    /// their autocast disabler's countdown digest differently.
    #[test]
    fn an_entity_hashes_its_autocast_block() -> Result<(), Box<dyn std::error::Error>> {
        use sim_types::{EntityId, PlayerId, SimVec2};
        let catalogs = crate::test_support::shipped_catalogs();
        let arch = catalogs.units.archetypes().next().ok_or("a row")?;
        let mut unit = crate::Entity::from_archetype(EntityId(1), PlayerId(0), SimVec2::ZERO, arch);
        let idle = digest(&unit);
        unit.autocast_block_ticks = 36;
        assert_ne!(digest(&unit), idle, "the countdown is hashed");
        Ok(())
    }

    /// Plan `2026-12-13-sc2-ability-mode-and-slop-gaps` P-16: two spell missiles differing only
    /// in their speed, their path flown or their phase digest differently.
    #[test]
    fn a_spell_missile_hashes_its_flight_state() {
        use crate::effects::state::ActiveMissile;
        use sim_types::{
            AbilitySource, EffectContext, EffectId, EffectTarget, EntityId, PlayerId, SimScalar,
            SimVec2,
        };
        let target = EffectTarget::Unit(EntityId(2));
        let base = ActiveMissile {
            id: 1,
            node: EffectId(0),
            context: EffectContext {
                owner: PlayerId(0),
                caster: None,
                ability: AbilitySource::default(),
                origin: SimVec2::ZERO,
                source_point: SimVec2::ZERO,
                target,
                cast_point: None,
            },
            position: SimVec2::ZERO,
            target,
            speed: SimScalar::ZERO,
            flown: SimScalar::ZERO,
            phase: 0,
        };
        let variants = [
            ActiveMissile {
                speed: SimScalar::ONE,
                ..base
            },
            ActiveMissile {
                flown: SimScalar::ONE,
                ..base
            },
            ActiveMissile { phase: 1, ..base },
        ];
        for variant in variants {
            assert_ne!(digest(&variant), digest(&base), "{variant:?}");
        }
    }

    /// Plan `2026-12-12-sc2-mechanic-gaps` P-21: two entities differing only in their salvage
    /// countdown digest differently; the removal mark is not hashed.
    #[test]
    fn an_entity_hashes_its_salvage_countdown() -> Result<(), Box<dyn std::error::Error>> {
        use sim_types::{EntityId, PlayerId, SimVec2};
        let catalogs = crate::test_support::shipped_catalogs();
        let arch = catalogs.units.archetypes().next().ok_or("a row")?;
        let mut unit = crate::Entity::from_archetype(EntityId(1), PlayerId(0), SimVec2::ZERO, arch);
        let idle = digest(&unit);
        unit.salvage_remaining_ticks = 89;
        assert_ne!(digest(&unit), idle, "the countdown is hashed");
        unit.salvage_remaining_ticks = 0;
        unit.salvaged = true;
        assert_eq!(digest(&unit), idle, "the removal mark is not");
        Ok(())
    }

    /// Plan `2026-12-10-faction-construction` §6: two records differing only in who raises them,
    /// in their hidden builder or its release, or in their shield gain digest differently.
    #[test]
    fn a_construction_record_hashes_its_raiser_builder_and_shields() {
        use crate::production::construction::{Construction, ConsumedBuilder, Raising};
        use sim_types::{EntityId, SimScalar};
        let base = Construction {
            remaining_ticks: 3,
            total_ticks: 4,
            hp_per_tick: SimScalar::ONE,
            final_hp_residue: SimScalar::ZERO,
            paid_minerals: 100,
            paid_gas: 0,
            last_worked_tick: None,
            raising: Raising::Builders,
            consumed_builder: None,
            shields_per_tick: SimScalar::ZERO,
            final_shields_residue: SimScalar::ZERO,
        };
        let hidden = ConsumedBuilder {
            unit: EntityId(9),
            release: false,
        };
        let variants = [
            Construction {
                raising: Raising::Itself,
                ..base
            },
            Construction {
                consumed_builder: Some(hidden),
                ..base
            },
            Construction {
                consumed_builder: Some(ConsumedBuilder {
                    release: true,
                    ..hidden
                }),
                ..base
            },
            Construction {
                shields_per_tick: SimScalar::ONE,
                ..base
            },
            Construction {
                final_shields_residue: SimScalar::ONE,
                ..base
            },
        ];
        let mut digests = vec![digest(&base)];
        digests.extend(variants.iter().map(digest));
        let mut unique = digests.clone();
        unique.sort_unstable();
        unique.dedup();
        assert_eq!(unique.len(), digests.len(), "every variant digests apart");
    }

    /// Plan `2026-12-10-faction-construction` §6: two entities differing only in the foundation
    /// they are hidden inside digest differently.
    #[test]
    fn an_entity_hashes_its_foundation() -> Result<(), Box<dyn std::error::Error>> {
        use sim_types::{EntityId, PlayerId, SimVec2};
        let catalogs = crate::test_support::shipped_catalogs();
        let arch = catalogs.units.archetypes().next().ok_or("a row")?;
        let outside = crate::Entity::from_archetype(EntityId(1), PlayerId(0), SimVec2::ZERO, arch);
        let mut inside = outside.clone();
        inside.inside_foundation = Some(EntityId(2));
        assert_ne!(digest(&outside), digest(&inside));
        let mut elsewhere = outside.clone();
        elsewhere.inside_foundation = Some(EntityId(3));
        assert_ne!(digest(&inside), digest(&elsewhere));
        Ok(())
    }

    /// Plan `2026-12-10-cliff-walkers-and-jumpers` §6 (schema 89): a cliff jump encodes its
    /// phase tag, its ticks left, its launch and its landing point, in that order, and an
    /// entity's digest changes with each.
    #[test]
    fn a_cliff_jump_encodes_its_fields_in_order() -> Result<(), Box<dyn std::error::Error>> {
        use crate::movement::cliff_jump::{CliffJump, CliffJumpPhase};
        use sim_types::{EntityId, PlayerId, SimScalar, SimVec2};
        let jump = CliffJump {
            phase: CliffJumpPhase::Flight,
            ticks_left: 3,
            launch: SimVec2::new(SimScalar::ONE, SimScalar::ONE),
            land: SimVec2::new(SimScalar::ONE, SimScalar::from_num(2)),
        };
        let mut encoder = Encoder::new("test");
        1_u8.encode(&mut encoder);
        3_u32.encode(&mut encoder);
        jump.launch.encode(&mut encoder);
        jump.land.encode(&mut encoder);
        assert_eq!(digest(&jump), encoder.finish());
        let tags: Vec<u8> = [
            CliffJumpPhase::PreLaunch,
            CliffJumpPhase::Flight,
            CliffJumpPhase::PostLand,
            CliffJumpPhase::MoveOut,
        ]
        .into_iter()
        .map(CliffJumpPhase::tag)
        .collect();
        assert_eq!(tags, [0, 1, 2, 3]);
        let catalogs = crate::test_support::shipped_catalogs();
        let arch = catalogs.units.archetypes().next().ok_or("a row")?;
        let still = crate::Entity::from_archetype(EntityId(1), PlayerId(0), SimVec2::ZERO, arch);
        let mut jumping = still.clone();
        jumping.cliff_jump = Some(jump);
        assert_ne!(digest(&still), digest(&jumping));
        let mut later = jumping.clone();
        later.cliff_jump = Some(CliffJump {
            ticks_left: 2,
            ..jump
        });
        assert_ne!(digest(&jumping), digest(&later));
        Ok(())
    }

    /// Plan `2026-12-09-permanent-cloak-and-thor-modes` §6: no gaps encode the option tag 0
    /// alone; gaps their tag 1, their count's eight bytes, then each gap's two bytes.
    #[test]
    fn uneven_strike_gaps_encode_their_tag_count_and_ticks() {
        use sim_types::StrikeIntervals;
        let header = [4, 0, 0, 0, 0, 0, 0, 0, b't', b'e', b's', b't', 110, 0, 0, 0];
        let mut bytes = header.to_vec();
        bytes.push(0);
        assert_eq!(digest(&None::<StrikeIntervals>), xxh64(&bytes, 0));
        let gaps = StrikeIntervals::from_ticks(&[2, 0x0104, 2]);
        let mut bytes = header.to_vec();
        bytes.push(1);
        bytes.extend(3_u64.to_le_bytes());
        bytes.extend([2, 0, 0x04, 0x01, 2, 0]);
        assert_eq!(digest(&gaps), xxh64(&bytes, 0));
    }

    /// Plan `2026-12-08-liberator-defender-viking-landing` §6, P-7: `SwitchMode` encodes the tag
    /// 31, its ability, its direction and its point; the digests differ by direction and by
    /// point, and neither digests as a `CastAbility` of the same ability.
    #[test]
    fn a_mode_switch_encodes_its_direction_and_point() {
        use sim_types::{ModeDirection, SimScalar, SimVec2, UnitOrder};
        let point = |x: i32| SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(3));
        let order = |direction, target| UnitOrder::SwitchMode {
            ability_index: 1,
            direction,
            target,
        };
        let enter = order(ModeDirection::Enter, None);
        assert_eq!(
            digest(&enter),
            digest(&((31_u8, 1_u8, 0_u8), None::<SimVec2>))
        );
        assert_eq!(
            digest(&order(ModeDirection::Leave, Some(point(5)))),
            digest(&((31_u8, 1_u8, 1_u8), Some(point(5))))
        );
        assert_ne!(digest(&enter), digest(&order(ModeDirection::Leave, None)));
        assert_ne!(
            digest(&order(ModeDirection::Enter, Some(point(5)))),
            digest(&order(ModeDirection::Enter, Some(point(6))))
        );
        let cast = UnitOrder::CastAbility {
            ability_index: 1,
            target_pos: None,
            target_entity: None,
        };
        assert_ne!(digest(&enter), digest(&cast));
    }

    /// Plan `2026-12-08-liberator-defender-viking-landing` §6, P-7: two entities differing only
    /// in their zone point digest differently.
    #[test]
    fn an_entity_hashes_its_mode_zone() -> Result<(), Box<dyn std::error::Error>> {
        use sim_types::{EntityId, PlayerId, SimScalar, SimVec2};
        let catalogs = crate::test_support::shipped_catalogs();
        let arch = catalogs.units.archetypes().next().ok_or("a row")?;
        let still = crate::Entity::from_archetype(EntityId(1), PlayerId(0), SimVec2::ZERO, arch);
        let mut zoned = still.clone();
        zoned.mode_zone = Some(SimVec2::new(SimScalar::ONE, SimScalar::ONE));
        assert_ne!(digest(&still), digest(&zoned));
        let mut elsewhere = still.clone();
        elsewhere.mode_zone = Some(SimVec2::new(SimScalar::ONE, SimScalar::from_num(2)));
        assert_ne!(digest(&zoned), digest(&elsewhere));
        Ok(())
    }

    /// Plan `2026-12-14-morph-sections` P-11: two entities differing only in their zone's
    /// presence, search countdown, break countdown, a mark's id or a mark's remaining ticks
    /// digest differently.
    #[test]
    fn an_entity_hashes_its_zone_marks() -> Result<(), Box<dyn std::error::Error>> {
        use crate::world::mode_zone::ZoneMarks;
        use sim_types::{EntityId, PlayerId, SimVec2};
        let catalogs = crate::test_support::shipped_catalogs();
        let arch = catalogs.units.archetypes().next().ok_or("a row")?;
        let still = crate::Entity::from_archetype(EntityId(1), PlayerId(0), SimVec2::ZERO, arch);
        let base = ZoneMarks {
            search_in: 4,
            break_in: None,
            marks: vec![(EntityId(2), 6)],
        };
        let variants = [
            None,
            Some(base.clone()),
            Some(ZoneMarks {
                search_in: 3,
                ..base.clone()
            }),
            Some(ZoneMarks {
                break_in: Some(2),
                ..base.clone()
            }),
            Some(ZoneMarks {
                marks: vec![(EntityId(3), 6)],
                ..base.clone()
            }),
            Some(ZoneMarks {
                marks: vec![(EntityId(2), 5)],
                ..base.clone()
            }),
            Some(ZoneMarks {
                marks: Vec::new(),
                ..base
            }),
        ];
        let mut digests = Vec::new();
        for marks in variants {
            let mut unit = still.clone();
            unit.zone_marks = marks;
            digests.push(digest(&unit));
        }
        let mut unique = digests.clone();
        unique.sort_unstable();
        unique.dedup();
        assert_eq!(unique.len(), digests.len(), "every variant digests apart");
        Ok(())
    }

    /// Plan `2026-12-07-autocast-toggle` Amendment 1, A-11, §A1.5: `SetAutocast` with the
    /// `AcquireExcluded` key encodes the tag 28, the key's tag 2 (no payload) and the state's
    /// byte; both states differ from each other and from tags 0 and 1 in the same state.
    #[test]
    fn the_acquisition_switch_encodes_its_key_tag() {
        use sim_types::{AutocastKey, UnitOrder, UnitTypeId};
        let mut digests = Vec::new();
        for on in [false, true] {
            let order = UnitOrder::SetAutocast {
                ability: AutocastKey::AcquireExcluded,
                on,
            };
            let mut bytes = header();
            bytes.extend([28, 2, u8::from(on)]);
            assert_eq!(digest(&order), xxh64(&bytes, 0), "{order:?}");
            digests.push(digest(&order));
            for other in [
                AutocastKey::AttackDash,
                AutocastKey::Morph {
                    into: UnitTypeId(2),
                },
            ] {
                let other = UnitOrder::SetAutocast { ability: other, on };
                assert_ne!(digest(&order), digest(&other), "{order:?} {other:?}");
            }
        }
        assert_ne!(digests[0], digests[1]);
    }

    /// Plan `2026-12-07-autocast-toggle` Amendment 1, A-11, §A1.5: a weapon's acquisition
    /// exclusions are hashed, so two weapons, and two sieged entities carrying them, that differ
    /// only in `acquire_excludes` differ in the checksum.
    #[test]
    fn a_weapon_hashes_its_acquisition_exclusions() -> Result<(), Box<dyn std::error::Error>> {
        use sim_types::{AttributeFlags, EntityId, PlayerId, SimVec2};
        let catalogs = crate::test_support::shipped_catalogs();
        let arch = catalogs
            .units
            .archetypes()
            .find(|arch| arch.weapon.is_some())
            .ok_or("an armed row")?;
        let plain = arch.weapon.clone().ok_or("the weapon")?;
        let mut excluding = plain.clone();
        excluding.acquire_excludes = AttributeFlags::STRUCTURE;
        assert_ne!(digest(&plain), digest(&excluding));
        let mut first =
            crate::Entity::from_archetype(EntityId(1), PlayerId(0), SimVec2::ZERO, arch);
        let mut second = first.clone();
        first.siege_weapon = Some(Box::new(plain));
        second.siege_weapon = Some(Box::new(excluding));
        assert_ne!(digest(&first), digest(&second));
        Ok(())
    }

    /// Amendment 1, P-A21: `LoadAll` encodes the tag 30 alone, and digests unlike every other
    /// payload-free order.
    #[test]
    fn load_all_encodes_its_tag() {
        use sim_types::UnitOrder;
        let mut bytes = header();
        bytes.push(30);
        assert_eq!(digest(&UnitOrder::LoadAll), xxh64(&bytes, 0));
        for other in [
            UnitOrder::UnloadAll,
            UnitOrder::CancelMorph,
            UnitOrder::HangarBuild,
            UnitOrder::Stop,
        ] {
            assert_ne!(digest(&UnitOrder::LoadAll), digest(&other));
        }
    }

    /// Plan `2026-12-08-control-spells` §6: `CancelChannel` encodes the tag 32 alone, and
    /// digests unlike every other payload-free order.
    #[test]
    fn cancel_channel_encodes_its_tag() {
        use sim_types::UnitOrder;
        let mut bytes = header();
        bytes.push(32);
        assert_eq!(digest(&UnitOrder::CancelChannel), xxh64(&bytes, 0));
        for other in [
            UnitOrder::LoadAll,
            UnitOrder::CancelMorph,
            UnitOrder::HangarBuild,
            UnitOrder::Stop,
        ] {
            assert_ne!(digest(&UnitOrder::CancelChannel), digest(&other));
        }
    }

    /// Plan `2026-12-08-control-spells` P-7: every field of an entity's spell channel moves its
    /// digest, as does the channel's presence; each pending reason digests apart.
    #[test]
    fn an_entity_hashes_its_spell_channel() -> Result<(), Box<dyn std::error::Error>> {
        use crate::world::channels::{ChannelEnd, SpellChannel};
        use sim_types::{EntityId, PlayerId, SimVec2, Tick};
        let catalogs = crate::test_support::shipped_catalogs();
        let arch = catalogs.units.archetypes().next().ok_or("a row")?;
        let idle = crate::Entity::from_archetype(EntityId(1), PlayerId(0), SimVec2::ZERO, arch);
        let channel = SpellChannel {
            ability_index: 1,
            target: EntityId(2),
            started: Tick(5),
            pending_end: None,
        };
        let with = |channel: SpellChannel| {
            let mut entity = idle.clone();
            entity.channel = Some(channel);
            digest(&entity)
        };
        let base = with(channel);
        assert_ne!(digest(&idle), base, "presence");
        let edits: [(&str, SpellChannel); 4] = [
            (
                "ability index",
                SpellChannel {
                    ability_index: 2,
                    ..channel
                },
            ),
            (
                "target",
                SpellChannel {
                    target: EntityId(3),
                    ..channel
                },
            ),
            (
                "started",
                SpellChannel {
                    started: Tick(6),
                    ..channel
                },
            ),
            (
                "pending end",
                SpellChannel {
                    pending_end: Some(ChannelEnd::Finished),
                    ..channel
                },
            ),
        ];
        for (name, edited) in edits {
            assert_ne!(with(edited), base, "{name}");
        }
        let reasons = [
            ChannelEnd::Finished,
            ChannelEnd::CasterDied,
            ChannelEnd::TargetLost,
            ChannelEnd::OutOfReach,
            ChannelEnd::OutOfSight,
            ChannelEnd::Stunned,
            ChannelEnd::Ordered,
            ChannelEnd::Cancelled,
            ChannelEnd::Stopped,
        ];
        for (tag, reason) in (0_u8..).zip(reasons) {
            assert_eq!(digest(&reason), digest(&tag), "{reason:?}");
        }
        Ok(())
    }

    /// Plan `2026-12-08-control-spells` P-7 (WP3): the owner a controlled unit returns to moves
    /// its digest, by presence and by player.
    #[test]
    fn an_entity_hashes_whom_it_returns_to() -> Result<(), Box<dyn std::error::Error>> {
        use sim_types::{EntityId, PlayerId, SimVec2};
        let catalogs = crate::test_support::shipped_catalogs();
        let arch = catalogs.units.archetypes().next().ok_or("a row")?;
        let own = crate::Entity::from_archetype(EntityId(1), PlayerId(0), SimVec2::ZERO, arch);
        let from = |player| {
            let mut entity = own.clone();
            entity.controlled_from = Some(player);
            digest(&entity)
        };
        assert_ne!(digest(&own), from(PlayerId(0)), "presence");
        assert_ne!(from(PlayerId(0)), from(PlayerId(1)), "player");
        Ok(())
    }

    /// Plan `2026-12-07-transport-unload-cadence` P-16, §6: `UnloadAt` encodes the tag 29 and
    /// its point; two points digest differently, and neither as `UnloadAll`.
    #[test]
    fn unload_at_encodes_its_tag_and_point() {
        use sim_types::{SimScalar, SimVec2, UnitOrder};
        let point = |x: i32| SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(3));
        let order = |x| UnitOrder::UnloadAt { target: point(x) };
        assert_eq!(digest(&order(5)), digest(&(29_u8, point(5))));
        assert_ne!(digest(&order(5)), digest(&order(6)));
        assert_ne!(digest(&order(5)), digest(&UnitOrder::UnloadAll));
    }

    /// Plan `2026-12-02-morphs-larva-warpin-power` WP7: an entity's larva state and larva link
    /// are hashed.
    #[test]
    fn an_entity_hashes_its_larva_state_and_link() -> Result<(), Box<dyn std::error::Error>> {
        use crate::larva::{LarvaLink, LarvaState};
        use sim_types::{EntityId, PlayerId, SimScalar, SimVec2};
        let catalogs = crate::test_support::shipped_catalogs();
        let arch = catalogs.units.archetypes().next().ok_or("a row")?;
        let still = crate::Entity::from_archetype(EntityId(1), PlayerId(0), SimVec2::ZERO, arch);
        let mut spawner = still.clone();
        spawner.larva = Some(LarvaState::default());
        assert_ne!(digest(&still), digest(&spawner));
        let mut larva = still.clone();
        larva.larva_of = Some(LarvaLink {
            spawner: EntityId(2),
            anchor: SimVec2::ZERO,
            wander_remaining: SimScalar::ONE,
        });
        assert_ne!(digest(&still), digest(&larva));
        Ok(())
    }

    /// Plan `2026-12-02-morphs-larva-warpin-power` WP6: a warp-in's progress encodes its gate,
    /// gate type, exact progress and total, and payments, in order; a charge its exact
    /// remainder; the warp-in command is the order tag 27 with its product and point.
    #[test]
    fn a_warp_and_the_warp_in_command_encode_their_fields_in_order() {
        use crate::production::{WarpCharge, WarpProgress};
        use sim_types::{EntityId, SimScalar, SimVec2, UnitOrder, UnitTypeId};
        let warp = WarpProgress {
            gate: EntityId(0x0102_0304),
            gate_type: UnitTypeId(0x0506),
            progress: SimScalar::from_raw(7),
            total: SimScalar::from_raw(-8),
            paid_minerals: 9,
            paid_gas: 10,
        };
        let mut bytes = header();
        bytes.extend([1, 0x04, 0x03, 0x02, 0x01, 0x06, 0x05]);
        bytes.extend(7_i64.to_le_bytes());
        bytes.extend((-8_i64).to_le_bytes());
        bytes.extend([9, 0, 0, 0, 10, 0, 0, 0]);
        assert_eq!(digest(&Some(warp)), xxh64(&bytes, 0));
        let mut bytes = header();
        bytes.extend(11_i64.to_le_bytes());
        assert_eq!(
            digest(&WarpCharge {
                remaining: SimScalar::from_raw(11)
            }),
            xxh64(&bytes, 0)
        );
        let order = UnitOrder::WarpIn {
            product: UnitTypeId(0x1234),
            point: SimVec2::new(SimScalar::from_raw(3), SimScalar::from_raw(4)),
        };
        let mut bytes = header();
        bytes.extend([27, 0x34, 0x12]);
        bytes.extend(3_i64.to_le_bytes());
        bytes.extend(4_i64.to_le_bytes());
        assert_eq!(digest(&order), xxh64(&bytes, 0));
    }

    /// Plan `2026-12-02-morphs-larva-warpin-power` WP6: an entity's warp and charge are hashed.
    #[test]
    fn an_entity_hashes_its_warp_and_charge() -> Result<(), Box<dyn std::error::Error>> {
        use crate::production::{WarpCharge, WarpProgress};
        use sim_types::{EntityId, PlayerId, SimScalar, SimVec2};
        let catalogs = crate::test_support::shipped_catalogs();
        let arch = catalogs.units.archetypes().next().ok_or("a row")?;
        let still = crate::Entity::from_archetype(EntityId(1), PlayerId(0), SimVec2::ZERO, arch);
        let mut warping = still.clone();
        warping.warp = Some(WarpProgress {
            gate: EntityId(2),
            gate_type: arch.unit_type_id,
            progress: SimScalar::ONE,
            total: SimScalar::ONE,
            paid_minerals: 0,
            paid_gas: 0,
        });
        assert_ne!(digest(&still), digest(&warping));
        let mut charging = still.clone();
        charging.warp_charge = WarpCharge {
            remaining: SimScalar::ONE,
        };
        assert_ne!(digest(&still), digest(&charging));
        let mut credited = still.clone();
        credited.production_credit = SimScalar::HALF;
        assert_ne!(digest(&still), digest(&credited));
        let mut serving = still.clone();
        serving.serves = Some(EntityId(2));
        assert_ne!(digest(&still), digest(&serving));
        Ok(())
    }

    /// Plan `2026-12-07-autocast-toggle` P-10: two entities differing only in one bit of their
    /// autocast switches differ in checksum, for every bit.
    #[test]
    fn an_entity_hashes_its_autocast_switches() -> Result<(), Box<dyn std::error::Error>> {
        use sim_types::{AutocastMask, EntityId, PlayerId, SimVec2};
        let catalogs = crate::test_support::shipped_catalogs();
        let arch = catalogs.units.archetypes().next().ok_or("a row")?;
        let still = crate::Entity::from_archetype(EntityId(1), PlayerId(0), SimVec2::ZERO, arch);
        for bit in 0..sim_types::MAX_AUTOCASTS {
            let mut switched = still.clone();
            switched.autocast = still.autocast.with(bit, !still.autocast.is_on(bit));
            assert_ne!(digest(&still), digest(&switched), "bit {bit}");
        }
        let mut bytes = Vec::new();
        bytes.extend([4, 0, 0, 0, 0, 0, 0, 0, b't', b'e', b's', b't']);
        bytes.extend(super::super::CHECKSUM_SCHEMA_VERSION.to_le_bytes());
        bytes.push(0b1010_0101);
        assert_eq!(
            digest(&AutocastMask::from_bits(0b1010_0101)),
            xxh64(&bytes, 0)
        );
        Ok(())
    }

    /// Plan `2026-12-07-autocast-toggle` P-10, §5: `SetAutocast` encodes the tag 28, the key's
    /// tag (0 the attack dash; 1 a morph, then its target) and the state's byte; the four
    /// combinations of key kind and state, and two morph targets, all differ.
    #[test]
    fn the_autocast_switch_encodes_its_tag() {
        use sim_types::{AutocastKey, UnitOrder, UnitTypeId};
        let mut header = vec![4, 0, 0, 0, 0, 0, 0, 0, b't', b'e', b's', b't'];
        header.extend(super::super::CHECKSUM_SCHEMA_VERSION.to_le_bytes());
        let morph = AutocastKey::Morph {
            into: UnitTypeId(0x1234),
        };
        let cases = [
            (AutocastKey::AttackDash, false, vec![28, 0, 0]),
            (AutocastKey::AttackDash, true, vec![28, 0, 1]),
            (morph, false, vec![28, 1, 0x34, 0x12, 0]),
            (morph, true, vec![28, 1, 0x34, 0x12, 1]),
        ];
        let mut digests = Vec::new();
        for (ability, on, tail) in cases {
            let order = UnitOrder::SetAutocast { ability, on };
            let mut bytes = header.clone();
            bytes.extend(tail);
            assert_eq!(digest(&order), xxh64(&bytes, 0), "{order:?}");
            digests.push(digest(&order));
        }
        digests.push(digest(&UnitOrder::SetAutocast {
            ability: AutocastKey::Morph {
                into: UnitTypeId(0x1235),
            },
            on: true,
        }));
        digests.sort_unstable();
        digests.dedup();
        assert_eq!(digests.len(), 5, "every case digests differently");
    }

    /// Plan `2026-12-02-creep` §3.2 (schema 71): the creep encodes the field's width and height
    /// (four bytes each), its word count's eight bytes and each word's eight; the source count,
    /// then per source its entity's four bytes, rule byte, anchor's two four-byte coordinates,
    /// phase tag, accumulator's eight bytes and cursor's four; the patch count, then per patch
    /// its cell count and cells (eight bytes, then four each), cursor's four and accumulator's
    /// eight. The growth order and the support counts are not encoded.
    #[test]
    fn the_creep_encodes_its_cells_sources_and_patches() {
        use crate::creep::{CreepPhase, CreepSourceState, CreepWorld, RecessionPatch};
        use sim_types::{CreepSourceId, EntityId, SimScalar};
        let header = [4, 0, 0, 0, 0, 0, 0, 0, b't', b'e', b's', b't', 110, 0, 0, 0];
        let mut creep = CreepWorld::new(3, 2);
        creep.field.cells[0] = 0b101;
        creep.sources.push(CreepSourceState {
            entity: EntityId(0x0102_0304),
            rule: CreepSourceId(2),
            anchor: (5, 6),
            phase: CreepPhase::Growing,
            period_acc: SimScalar::HALF,
            cursor: 7,
            order: vec![9, 9, 9],
            faction: sim_types::FactionId(3),
        });
        creep.patches.push(RecessionPatch {
            cells: vec![4, 1],
            cursor: 1,
            acc: SimScalar::ONE,
            faction: sim_types::FactionId(3),
        });
        let mut bytes = header.to_vec();
        bytes.extend(3_u32.to_le_bytes());
        bytes.extend(2_u32.to_le_bytes());
        bytes.extend(1_u64.to_le_bytes());
        bytes.extend(0b101_u64.to_le_bytes());
        bytes.extend(1_u64.to_le_bytes());
        bytes.extend([0x04, 0x03, 0x02, 0x01, 2]);
        bytes.extend(5_u32.to_le_bytes());
        bytes.extend(6_u32.to_le_bytes());
        bytes.push(1);
        bytes.extend(SimScalar::HALF.raw().to_le_bytes());
        bytes.extend(7_u32.to_le_bytes());
        bytes.extend(1_u64.to_le_bytes());
        bytes.extend(2_u64.to_le_bytes());
        bytes.extend(4_u32.to_le_bytes());
        bytes.extend(1_u32.to_le_bytes());
        bytes.extend(1_u32.to_le_bytes());
        bytes.extend(SimScalar::ONE.raw().to_le_bytes());
        assert_eq!(digest(&creep), xxh64(&bytes, 0));
        for (phase, tag) in [
            (CreepPhase::Build, 0_u8),
            (CreepPhase::Grown, 2),
            (CreepPhase::Delay, 3),
        ] {
            let mut bytes = header.to_vec();
            bytes.push(tag);
            assert_eq!(digest(&phase), xxh64(&bytes, 0));
        }
    }

    /// `WP8d` (B-20): no chain encodes its option tag 0 alone; a chain its tag 1, its search
    /// radius's eight bytes, its step count's eight bytes, then each step's damage and upgrade.
    #[test]
    fn a_bounce_chain_encodes_its_tag_radius_and_steps() {
        use sim_types::{BounceSpec, BounceStep, SimScalar};
        let header = [4, 0, 0, 0, 0, 0, 0, 0, b't', b'e', b's', b't', 110, 0, 0, 0];
        let mut bytes = header.to_vec();
        bytes.push(0);
        assert_eq!(digest(&None::<BounceSpec>), xxh64(&bytes, 0));
        let chain = BounceSpec {
            search_radius: SimScalar::from_raw(0x0102_0304_0506_0708),
            steps: vec![BounceStep {
                damage: SimScalar::from_raw(0x11),
                upgrade_per_level: SimScalar::from_raw(0x22),
            }],
        };
        let mut bytes = header.to_vec();
        bytes.push(1);
        bytes.extend(0x0102_0304_0506_0708_i64.to_le_bytes());
        bytes.extend(1_u64.to_le_bytes());
        bytes.extend(0x11_i64.to_le_bytes());
        bytes.extend(0x22_i64.to_le_bytes());
        assert_eq!(digest(&Some(chain)), xxh64(&bytes, 0));
    }

    /// `WP8c` (B-19): a circle encodes its tag 0 alone, a line its tag 1 and its fields, and an arc
    /// its tag 2 then its half angle's two little-endian bytes.
    #[test]
    fn a_splash_arc_encodes_its_tag_then_its_half_angle() {
        use sim_types::{SimAngle, SplashArc, SplashShape};
        let header = [4, 0, 0, 0, 0, 0, 0, 0, b't', b'e', b's', b't', 110, 0, 0, 0];
        let mut bytes = header.to_vec();
        bytes.push(0);
        assert_eq!(digest(&SplashShape::Circle), xxh64(&bytes, 0));
        let arc = SplashShape::Arc(SplashArc {
            half_angle: SimAngle::from_raw(0x4000),
        });
        let mut bytes = header.to_vec();
        bytes.extend([2, 0x00, 0x40]);
        assert_eq!(digest(&arc), xxh64(&bytes, 0));
    }

    /// Plan `2026-11-27-missile-throws-and-escorts` §5, T-10: a phase encodes its throw's
    /// option tag, then the throw's yaw (two bytes), horizontal share (eight), each band's
    /// option tag and bounds, rise and gravity; then the turn rate's option tag and two bytes. A
    /// throw draw encodes its yaw and horizontal share.
    #[test]
    fn a_throw_and_a_turn_rate_encode_their_tags_and_values() {
        use crate::entity::ThrowDraw;
        use sim_types::{AngleBand, SimAngle, SimScalar, ThrowSpec};
        let header = [4, 0, 0, 0, 0, 0, 0, 0, b't', b'e', b's', b't', 110, 0, 0, 0];
        let raw = |value: SimScalar| value.raw().to_le_bytes();
        let throw = ThrowSpec {
            yaw: SimAngle::from_raw(0x0102),
            horizontal: SimScalar::HALF,
            yaw_band: Some(AngleBand {
                inner: SimAngle::from_raw(0x0304),
                outer: SimAngle::from_raw(0x0506),
            }),
            pitch_band: None,
            rise: SimScalar::ONE,
            gravity: SimScalar::from_raw(7),
        };
        let mut bytes = header.to_vec();
        bytes.extend([1, 0x02, 0x01]);
        bytes.extend(raw(SimScalar::HALF));
        bytes.extend([1, 0x04, 0x03, 0x06, 0x05, 0]);
        bytes.extend(raw(SimScalar::ONE));
        bytes.extend(raw(SimScalar::from_raw(7)));
        assert_eq!(digest(&Some(throw)), xxh64(&bytes, 0));
        let mut bytes = header.to_vec();
        bytes.extend([1, 0x63, 0x0e]);
        assert_eq!(digest(&Some(SimAngle::from_raw(0x0e63))), xxh64(&bytes, 0));
        let mut bytes = header.to_vec();
        bytes.extend([0x08, 0x07]);
        bytes.extend(raw(SimScalar::HALF));
        let draw = ThrowDraw {
            yaw: SimAngle::from_raw(0x0708),
            horizontal: SimScalar::HALF,
        };
        assert_eq!(digest(&draw), xxh64(&bytes, 0));
    }

    /// Plan `2026-12-03-movement-work-on-solver` WP-T1: a pickup encodes the tag 23, then the
    /// passenger's id, distinct from every other order's tag.
    #[test]
    fn the_pickup_encodes_its_tag_and_passenger() {
        use sim_types::{EntityId, UnitOrder};
        let mut bytes = vec![4, 0, 0, 0, 0, 0, 0, 0, b't', b'e', b's', b't', 110, 0, 0, 0];
        bytes.extend([23, 0x78, 0x56, 0x34, 0x12]);
        let order = UnitOrder::LoadUnit {
            passenger: EntityId(0x1234_5678),
        };
        assert_eq!(digest(&order), xxh64(&bytes, 0));
    }

    /// Plan `2026-12-01-death-spawns-and-hangar-commands` D-6: the hangar commands encode the
    /// tags 20 and 21 alone, and 22 followed by the switch's byte, distinct from every other.
    #[test]
    fn the_hangar_commands_encode_their_tags() {
        use sim_types::UnitOrder;
        let header = [4, 0, 0, 0, 0, 0, 0, 0, b't', b'e', b's', b't', 110, 0, 0, 0];
        for (order, tail) in [
            (UnitOrder::HangarBuild, vec![20]),
            (UnitOrder::HangarCancelLast, vec![21]),
            (
                UnitOrder::SetHangarAutoBuild { enabled: false },
                vec![22, 0],
            ),
            (UnitOrder::SetHangarAutoBuild { enabled: true }, vec![22, 1]),
        ] {
            let mut bytes = header.to_vec();
            bytes.extend(tail);
            assert_eq!(digest(&order), xxh64(&bytes, 0), "{order:?}");
        }
    }

    /// Plan `2026-12-02-creep` WP6: the creep generation switch encodes the tag 24 followed by
    /// its byte.
    #[test]
    fn the_creep_generation_switch_encodes_its_tag() {
        use sim_types::UnitOrder;
        let header = [4, 0, 0, 0, 0, 0, 0, 0, b't', b'e', b's', b't', 110, 0, 0, 0];
        for (on, byte) in [(false, 0_u8), (true, 1)] {
            let mut bytes = header.to_vec();
            bytes.extend([24, byte]);
            assert_eq!(
                digest(&UnitOrder::SetCreepGeneration { on }),
                xxh64(&bytes, 0)
            );
        }
    }

    /// Plan `2026-12-01-death-spawns-and-hangar-commands` D-7: a hangar's state ends with its
    /// switch's byte, after the channel's option tag.
    #[test]
    fn a_hangar_state_encodes_its_switch_last() {
        use crate::hangar::HangarState;
        let header = [4, 0, 0, 0, 0, 0, 0, 0, b't', b'e', b's', b't', 110, 0, 0, 0];
        for (auto_build, byte) in [(false, 0), (true, 1)] {
            let state = HangarState {
                docked: Vec::new(),
                launched: 2,
                queued: 1,
                build_progress: 7,
                target: None,
                channel: None,
                auto_build,
            };
            let mut bytes = header.to_vec();
            bytes.extend([0, 0, 0, 0, 0, 0, 0, 0]); // no docked records (a u64 length)
            bytes.extend([2, 1, 7, 0, 0, 0, byte]);
            assert_eq!(digest(&state), xxh64(&bytes, 0), "{auto_build}");
        }
    }

    /// Plan `2026-11-28-broodlings` D-7: a strike magazine encodes its option tag, then its armed
    /// byte and its arming and build countdowns' two bytes each; a timed life its option tag and
    /// its two bytes.
    #[test]
    fn a_strike_magazine_and_a_timed_life_encode_their_tags_and_counts() {
        use crate::entity::StrikeMagazineState;
        let header = [4, 0, 0, 0, 0, 0, 0, 0, b't', b'e', b's', b't', 110, 0, 0, 0];
        let mut bytes = header.to_vec();
        bytes.push(0);
        assert_eq!(digest(&None::<StrikeMagazineState>), xxh64(&bytes, 0));
        let magazine = StrikeMagazineState {
            armed: 2,
            arming_left: 0x0102,
            build_left: 0x0304,
        };
        let mut bytes = header.to_vec();
        bytes.extend([1, 2, 0x02, 0x01, 0x04, 0x03]);
        assert_eq!(digest(&Some(magazine)), xxh64(&bytes, 0));
        let mut bytes = header.to_vec();
        bytes.extend([1, 89, 0]);
        assert_eq!(digest(&Some(89_u16)), xxh64(&bytes, 0));
    }

    /// Plan `2026-11-28-broodlings` D-7: an impact spawn encodes its option tag, then its unit's
    /// two bytes, its count byte, its search range's eight bytes, its timed life (an option tag,
    /// then its ticks and random extra, two bytes each) and its order's variant tag.
    #[test]
    fn an_impact_spawn_encodes_its_unit_count_range_life_and_order() {
        use sim_types::{ImpactSpawn, SimScalar, SpawnOrder, TimedLifeSpec, UnitTypeId};
        let header = [4, 0, 0, 0, 0, 0, 0, 0, b't', b'e', b's', b't', 110, 0, 0, 0];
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
        let mut bytes = header.to_vec();
        bytes.extend([1, 48, 0, 1]);
        bytes.extend(SimScalar::from_i32(5).raw().to_le_bytes());
        bytes.extend([1, 89, 0, 5, 0, 0]);
        assert_eq!(digest(&Some(spawn)), xxh64(&bytes, 0));
        let mut bytes = header.to_vec();
        bytes.push(0);
        assert_eq!(digest(&None::<ImpactSpawn>), xxh64(&bytes, 0));
    }

    /// Plan `2026-12-01-death-spawns-and-hangar-commands` D-2: the pending death spawns encode as
    /// a list: its length's eight bytes, then per entry its countdown's two bytes, its host type's
    /// two bytes, its owner's byte, its point's two eight-byte coordinates and its heading's two
    /// bytes.
    #[test]
    fn pending_death_spawns_encode_their_length_then_each_field() {
        use crate::world::death_spawns::PendingDeathSpawn;
        use sim_types::{PlayerId, SimAngle, SimScalar, SimVec2, UnitTypeId};
        let header = [4, 0, 0, 0, 0, 0, 0, 0, b't', b'e', b's', b't', 110, 0, 0, 0];
        let entry = PendingDeathSpawn {
            due_in: 0x0109,
            host: UnitTypeId(0x0203),
            owner: PlayerId(1),
            point: SimVec2::from_i32(3, 4),
            heading: SimAngle::from_raw(0x0506),
        };
        let mut bytes = header.to_vec();
        bytes.extend(1_u64.to_le_bytes());
        bytes.extend([0x09, 0x01, 0x03, 0x02, 1]);
        bytes.extend(SimScalar::from_i32(3).raw().to_le_bytes());
        bytes.extend(SimScalar::from_i32(4).raw().to_le_bytes());
        bytes.extend([0x06, 0x05]);
        assert_eq!(digest(&vec![entry]), xxh64(&bytes, 0));
        let mut bytes = header.to_vec();
        bytes.extend(0_u64.to_le_bytes());
        assert_eq!(digest(&Vec::<PendingDeathSpawn>::new()), xxh64(&bytes, 0));
    }

    /// Plan `2026-11-28-missile-movers-b52` D-5: a phase end encodes its option tag, then its
    /// variant tag (`Flown` 0, `Remaining` 1), then its distance's eight bytes.
    #[test]
    fn a_phase_end_encodes_its_variant_tag_and_distance() {
        use sim_types::{PhaseEnd, SimScalar};
        let header = [4, 0, 0, 0, 0, 0, 0, 0, b't', b'e', b's', b't', 110, 0, 0, 0];
        let one = SimScalar::ONE.raw().to_le_bytes();
        for (end, tag) in [
            (PhaseEnd::Flown(SimScalar::ONE), 0),
            (PhaseEnd::Remaining(SimScalar::ONE), 1),
        ] {
            let mut bytes = header.to_vec();
            bytes.extend([1, tag]);
            bytes.extend(one);
            assert_eq!(digest(&Some(end)), xxh64(&bytes, 0), "{end:?}");
        }
    }

    /// Plan `2026-11-28-carrier-interceptors` D-4: a magazine launch encodes its option tag, then
    /// its tries byte and its interval's two bytes.
    #[test]
    fn a_magazine_launch_encodes_its_tag_tries_and_interval() {
        use sim_types::MagazineLaunch;
        let header = [4, 0, 0, 0, 0, 0, 0, 0, b't', b'e', b's', b't', 110, 0, 0, 0];
        let mut bytes = header.to_vec();
        bytes.push(0);
        assert_eq!(digest(&None::<MagazineLaunch>), xxh64(&bytes, 0));
        let mut bytes = header.to_vec();
        bytes.extend([1, 8, 7, 0]);
        let launch = MagazineLaunch {
            tries: 8,
            interval_ticks: 7,
        };
        assert_eq!(digest(&Some(launch)), xxh64(&bytes, 0));
    }

    /// Plan `2026-11-26-follow-order` D-1: a follow is tag 19, then its target's id bytes, then
    /// its kind, 0 for `Move` and 1 for `AcquireMove`.
    #[test]
    fn a_follow_encodes_its_tag_target_and_kind() {
        use sim_types::{EntityId, FollowKind, UnitOrder};
        let header = [4, 0, 0, 0, 0, 0, 0, 0, b't', b'e', b's', b't', 110, 0, 0, 0];
        for (kind, byte) in [(FollowKind::Move, 0), (FollowKind::AcquireMove, 1)] {
            let order = UnitOrder::Follow {
                target: EntityId(0x1234_5678),
                kind,
            };
            let mut bytes = header.to_vec();
            bytes.extend([19, 0x78, 0x56, 0x34, 0x12, byte]);
            assert_eq!(digest(&order), xxh64(&bytes, 0), "{kind:?}");
        }
    }

    /// Plan `2026-11-26-follow-order` D-4: each unit's follow rest is hashed after its last seen
    /// point, as an option tag and, when present, the point.
    #[test]
    fn the_follow_rest_is_hashed_last_in_the_movement_memory() {
        use crate::entity::MovementMemory;
        use sim_types::{SimScalar, SimVec2};
        let point = SimVec2::new(SimScalar::from_num(3), SimScalar::from_num(-2));
        for rest in [None, Some(point)] {
            let memory = MovementMemory {
                follow_rest: rest,
                ..MovementMemory::default()
            };
            let MovementMemory {
                abandoned_target,
                abandoned_ticks,
                leash_origin,
                last_seen,
                follow_rest,
                strafe_exit,
            } = memory;
            let mut encoder = Encoder::new("test");
            abandoned_target.encode(&mut encoder);
            abandoned_ticks.encode(&mut encoder);
            leash_origin.encode(&mut encoder);
            last_seen.encode(&mut encoder);
            follow_rest.encode(&mut encoder);
            strafe_exit.encode(&mut encoder);
            assert_eq!(digest(&memory), encoder.finish(), "{rest:?}");
        }
        let resting = MovementMemory {
            follow_rest: Some(point),
            ..MovementMemory::default()
        };
        assert_ne!(digest(&resting), digest(&MovementMemory::default()));
    }

    /// Plan `2026-12-03-movement-work-on-solver` D-S2, I-A6: a unit's strafe exit is hashed
    /// last in its movement memory (the order is
    /// `the_follow_rest_is_hashed_last_in_the_movement_memory`'s field list), so an exit set
    /// changes the digest; a weapon's strafe is hashed as its two radii in order, behind an
    /// option tag.
    #[test]
    fn the_strafe_exit_and_the_weapon_strafe_are_hashed() {
        use crate::entity::MovementMemory;
        use sim_types::{SimScalar, SimVec2, StrafeSpec};
        let point = SimVec2::new(SimScalar::from_num(5), SimScalar::from_num(-1));
        let passing = MovementMemory {
            strafe_exit: Some(point),
            ..MovementMemory::default()
        };
        assert_ne!(digest(&passing), digest(&MovementMemory::default()));
        let spec = StrafeSpec {
            loiter_radius: SimScalar::from_i32(4),
            loiter_inner_radius: SimScalar::from_i32(2),
        };
        let mut expected = Encoder::new("test");
        spec.loiter_radius.encode(&mut expected);
        spec.loiter_inner_radius.encode(&mut expected);
        assert_eq!(digest(&spec), expected.finish());
        assert_ne!(digest(&Some(spec)), digest(&None::<StrafeSpec>));
    }

    #[test]
    fn carrier_identity_has_explicit_option_tag_and_all_id_bytes() {
        let mut bytes = vec![4, 0, 0, 0, 0, 0, 0, 0, b't', b'e', b's', b't', 110, 0, 0, 0];
        bytes.push(0);
        assert_eq!(digest(&None::<sim_types::EntityId>), xxh64(&bytes, 0));
        bytes.pop();
        bytes.extend([1, 0x78, 0x56, 0x34, 0x12]);
        assert_eq!(
            digest(&Some(sim_types::EntityId(0x1234_5678))),
            xxh64(&bytes, 0)
        );
    }

    /// A run of values is a faster way to the same bytes, across the ends of the buffer too: the
    /// digest is that of the bytes put together by hand.
    #[test]
    fn runs_give_the_bytes_of_their_values() {
        use sim_map::{CellFlags, CliffLevel, MapCell, RampDir, TerrainKind};
        use sim_types::{EntityId, ResourceNodeId, VisibilityState};
        let header = |length: u64| {
            let mut bytes = vec![4, 0, 0, 0, 0, 0, 0, 0, b't', b'e', b's', b't', 110, 0, 0, 0];
            bytes.extend(length.to_le_bytes());
            bytes
        };
        for length in [0_u16, 1, 7, 2035, 2036, 2037, 4071, 4072, 4073, 9001] {
            let count = u64::from(length);
            let words: Vec<u16> = (0..length).map(|i| i.wrapping_mul(40_503)).collect();
            let mut bytes = header(count);
            bytes.extend(words.iter().flat_map(|word| word.to_le_bytes()));
            assert_eq!(digest(&words), xxh64(&bytes, 0), "{length} words");

            let bits: Vec<bool> = words.iter().map(|word| word % 3 == 0).collect();
            let mut bytes = header(count);
            bytes.extend(bits.iter().map(|&bit| u8::from(bit)));
            assert_eq!(digest(&bits), xxh64(&bytes, 0), "{length} flags");

            let (states, tags): (Vec<_>, Vec<u8>) = words
                .iter()
                .map(|word| match word % 3 {
                    0 => (VisibilityState::Unexplored, 0),
                    1 => (VisibilityState::Fogged, 1),
                    _ => (VisibilityState::Visible, 2),
                })
                .unzip();
            let mut bytes = header(count);
            bytes.extend(&tags);
            assert_eq!(digest(&states), xxh64(&bytes, 0), "{length} states");

            let mut encoder = Encoder::new("test");
            encoder.length(tags.len());
            let other: Vec<u8> = tags.iter().map(|tag| tag + 7).collect();
            encoder.paired_grids(&tags, &other);
            let mut bytes = header(count);
            bytes.extend(tags.iter().zip(&other).flat_map(|(&a, &b)| [a, b]));
            assert_eq!(encoder.finish(), xxh64(&bytes, 0), "{length} pairs");

            let mut bytes = header(count);
            let cells: Vec<MapCell> = words
                .iter()
                .map(|&word| {
                    let level = u8::try_from(word % 4).unwrap_or(0);
                    let flags = CellFlags::from_bits_truncate(word);
                    let ramp = (word % 5 == 0).then_some(RampDir::West);
                    let structure = (word % 7 == 0).then_some(EntityId(u32::from(word)));
                    let resource = (word % 11 == 0).then_some(ResourceNodeId(9));
                    bytes.push(level);
                    bytes.extend(ramp.map_or(vec![0], |_| vec![1, 3]));
                    bytes.push(2);
                    bytes.extend(flags.bits().to_le_bytes());
                    bytes.push(u8::from(structure.is_some()));
                    bytes.extend(structure.iter().flat_map(|id| id.0.to_le_bytes()));
                    bytes.push(u8::from(resource.is_some()));
                    bytes.extend(resource.iter().flat_map(|id| id.0.to_le_bytes()));
                    MapCell {
                        cliff_level: CliffLevel(level),
                        ramp,
                        terrain_kind: TerrainKind::Dirt,
                        flags,
                        occupying_structure: structure,
                        occupying_resource: resource,
                    }
                })
                .collect();
            assert_eq!(digest(&cells), xxh64(&bytes, 0), "{length} cells");
        }
    }

    #[test]
    fn options_and_collection_boundaries_are_unambiguous() {
        assert_ne!(digest(&None::<u8>), digest(&Some(0_u8)));
        assert_ne!(
            digest(&vec!["ab".to_owned(), "c".to_owned()]),
            digest(&vec!["a".to_owned(), "bc".to_owned()])
        );
        assert_ne!(
            digest(&vec![vec![1_u8], vec![2_u8, 3]]),
            digest(&vec![vec![1_u8, 2], vec![3_u8]])
        );
    }
}
