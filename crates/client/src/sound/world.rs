//! Asks for the sounds of what happens in the battle without an effect: buildings, work and abilities.
//!
//! # Responsibility
//! Once a presented tick [`sound_world`] compares the units and buildings on the map with those of the tick
//! shown before ([`WorldSounds`]) and asks [`GameSounds`] for the sounds of part 4 of
//! `docs/media/missing-audio.md` and of the abilities no effect stands for:
//! - a building that is begun (`build_start_<faction>`), an egg or a shroud that opens (`egg_hatch`), a
//!   worker that takes minerals or delivers (`gather_minerals`, `deliver_cargo`), larvae given to a building
//!   (`inject_larva`);
//! - what the catalog names for a unit: its start from its carrier and an ability it begins to prepare;
//! - loops for what goes on ([`Ongoing`]): a building that burns (`building_burns`) or is raised by builders
//!   (`engineer_repair`), and an ability that restores another unit, by the catalog's name.
//!
//! The death of a building is that of its effect, which sounds as `building_destroyed_<faction>`
//! ([`WorldSounds::destroyed`]).
//!
//! # What is heard
//! Only what the viewer is shown ([`presence_of`]), and only what happens now
//! ([`BattleClock::is_heard`]); a loop falls silent in the fog and comes back out of it. Of another player's
//! unit the viewer is told that it casts and not what, so it sounds only where its type leaves no choice. Who
//! gives larvae to an enemy's building is not told at all.
//!
//! # Invariants
//! - It reads the battle's presentation and changes nothing of it.
//! - The names are looked up when a battle is entered. After that a tick allocates nothing, but for more
//!   units than there ever were.

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use sim_core::catalog::{UnitArchetype, UnitCatalog};
use sim_types::{
    AnimState, BubbleRenderInstance, EntityId, PlayerId, PlayerView, ResourceKind, ShapeKind,
    UnitTypeId,
};

use super::catalog::{SoundId, Sounds};
use super::director::{Cause, GameSounds, Place, Presence};
use super::BattleClock;
use crate::battle_hud::model::HudModel;
use crate::battle_pipeline::commands::SessionGeneration;
use crate::battle_pipeline::fog::{presence_of, BattleFog};
use crate::battle_pipeline::session::BattleSession;
use crate::damaged_look::DamagedLook;
use crate::flipbook_clock::damaged_look;

/// The names of sounds that belong to no single unit.
pub(super) const NAMES: [&str; 6] = [
    "egg_hatch",
    "gather_minerals",
    "deliver_cargo",
    "building_burns",
    "engineer_repair",
    "inject_larva",
];

/// What the names of the sounds of a building begin with, before the slug of its faction.
pub(super) const BEGUN: &str = "build_start_";
/// See [`BEGUN`].
pub(super) const DESTROYED: &str = "building_destroyed_";

/// Room for the units and buildings of a long match, so that a new one allocates nothing.
const MOST_UNITS: usize = 4_096;

/// Room for the units that cast, restore or give larvae at the same time.
const MOST_BUSY: usize = 256;

/// Ticks without progress after which a foundation counts as left by its builders. They may miss single
/// ones while they walk around it.
const LEFT_AFTER: u32 = 5;

/// What goes on without an effect and sounds for as long as it does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ongoing {
    /// This building burns.
    Burns(EntityId),
    /// Builders raise this building.
    IsRaised(EntityId),
    /// This unit restores another one.
    Restores(EntityId),
}

impl Ongoing {
    const fn entity(self) -> EntityId {
        match self {
            Self::Burns(id) | Self::IsRaised(id) | Self::Restores(id) => id,
        }
    }
}

/// What one type of unit or building sounds like.
#[derive(Debug, Clone, Copy, Default)]
struct Kind {
    begun: Option<SoundId>,
    destroyed: Option<SoundId>,
    launched: Option<SoundId>,
    /// The sound of the only ability it can be seen to cast.
    prepares: Option<SoundId>,
    /// Whether it is an egg or a shroud in which something turns into another.
    is_egg: bool,
    /// Whether it comes out of one.
    hatches: bool,
}

/// The sounds of a battle's catalog.
#[derive(Debug, Default)]
struct Voices {
    /// By [`UnitTypeId`].
    kinds: Vec<Kind>,
    /// The abilities with a sound, by type and place among its abilities.
    abilities: Vec<(UnitTypeId, u8, SoundId)>,
    hatch: Option<SoundId>,
    gather: Option<SoundId>,
    deliver: Option<SoundId>,
    burns: Option<SoundId>,
    raised: Option<SoundId>,
    inject: Option<SoundId>,
}

impl Voices {
    fn new(sounds: &Sounds, units: &UnitCatalog) -> Self {
        let [hatch, gather, deliver, burns, raised, inject] = NAMES.map(|name| sounds.id(name));
        let mut voices = Self {
            hatch,
            gather,
            deliver,
            burns,
            raised,
            inject,
            ..Self::default()
        };
        for unit in units.archetypes() {
            let kind = voices.kind_mut(unit.unit_type_id);
            kind.launched = sounds.of_launch(&unit.slug);
            let faction = units.factions().faction(unit.faction);
            let building = faction.filter(|_| is_building(unit.shape));
            let of_faction = |event: &str| sounds.id(&format!("{event}{}", building?.slug));
            kind.begun = of_faction(BEGUN);
            kind.destroyed = of_faction(DESTROYED);
            kind.prepares = only_cast(unit).and_then(|name| sounds.of_ability(&unit.slug, name));
            for (index, ability) in (0_u8..).zip(&unit.abilities) {
                if let Some(sound) = sounds.of_ability(&unit.slug, &ability.name) {
                    voices.abilities.push((unit.unit_type_id, index, sound));
                }
            }
            for morph in &unit.capabilities.morphs {
                let Some(egg) = morph.via.as_deref().and_then(|via| units.id_by_slug(via)) else {
                    continue;
                };
                voices.kind_mut(egg).is_egg = true;
                if let Some(into) = units.id_by_slug(&morph.into) {
                    voices.kind_mut(into).hatches = true;
                }
            }
        }
        voices
    }

    fn kind_mut(&mut self, unit_type: UnitTypeId) -> &mut Kind {
        let index = usize::from(unit_type.0);
        if index >= self.kinds.len() {
            self.kinds.resize(index + 1, Kind::default());
        }
        &mut self.kinds[index]
    }

    fn kind(&self, unit_type: UnitTypeId) -> Kind {
        let kind = self.kinds.get(usize::from(unit_type.0));
        kind.copied().unwrap_or_default()
    }

    fn ability(&self, unit_type: UnitTypeId, index: u8) -> Option<SoundId> {
        let mut abilities = self.abilities.iter();
        let found = abilities.find(|&&(unit, at, _)| (unit, at) == (unit_type, index))?;
        Some(found.2)
    }
}

/// The name of the ability `unit` casts when all the viewer is told is that it casts; `None` if that
/// could be more than one.
fn only_cast(unit: &UnitArchetype) -> Option<&str> {
    let mut casts = unit.abilities.iter().filter(|ability| {
        ability.prep_ticks > 0 || ability.channel.is_some() || ability.effect.healer().is_some()
    });
    let only = casts.next()?;
    (casts.next().is_none() && only.prep_ticks > 0).then_some(only.name.as_str())
}

const fn is_building(shape: ShapeKind) -> bool {
    matches!(shape, ShapeKind::BuildingDome { .. })
}

/// What a unit or building was like on a tick.
#[derive(Debug, Clone, Copy)]
struct Seen {
    id: EntityId,
    unit_type: UnitTypeId,
    owner: PlayerId,
    /// Where it stood, in world space.
    place: Vec3,
    carried: Option<ResourceKind>,
    is_foundation: bool,
    burns: bool,
    /// How much of the foundation stood, 0 to 1.
    raised: f32,
    /// The last tick on which builders raised it.
    worked_on: Option<u32>,
}

impl Seen {
    /// `bubble` on `tick`, after it was like `before`.
    fn new(
        bubble: &BubbleRenderInstance,
        before: Option<&Self>,
        rule: Option<&DamagedLook>,
        tick: u32,
    ) -> Self {
        let is_foundation = bubble.anim_state == AnimState::Constructing;
        let burned = before.map(|before| before.burns);
        let burns = is_building(bubble.shape)
            && rule.is_some_and(|rule| damaged_look(burned, bubble.damage_look_ratio(), rule));
        let raised = bubble.build_or_queue_progress.unwrap_or_default();
        let grew = before.is_some_and(|before| before.is_foundation && raised > before.raised);
        let worked_on = before.and_then(|before| before.worked_on);
        Self {
            id: bubble.entity_id,
            unit_type: bubble.unit_type,
            owner: bubble.owner,
            place: place(bubble),
            carried: bubble.carried,
            is_foundation,
            burns,
            raised,
            worked_on: if grew && is_foundation && !bubble.raises_itself {
                Some(tick)
            } else {
                worked_on.filter(|&last| is_foundation && tick.saturating_sub(last) < LEFT_AFTER)
            },
        }
    }
}

/// Where `bubble` is, in world space.
fn place(bubble: &BubbleRenderInstance) -> Vec3 {
    let [x, y, height] = bubble.world_pos;
    Vec3::new(x, height, y)
}

fn bubble_of(bubbles: &[BubbleRenderInstance], id: EntityId) -> Option<&BubbleRenderInstance> {
    let at = bubbles.binary_search_by_key(&id, |bubble| bubble.entity_id);
    bubbles.get(at.ok()?)
}

/// The battle as the sounds last saw it.
#[derive(Resource, Debug)]
pub(super) struct WorldSounds {
    battle: Option<SessionGeneration>,
    voices: Voices,
    /// The tick [`Self::now`] is of; `None` before the first one of a battle, which is no news.
    tick: Option<u32>,
    /// By ID, as the presented bubbles are.
    now: Vec<Seen>,
    /// The tick seen before that.
    before: Vec<Seen>,
    /// The eggs that went without a trace since then: whose they were, and where.
    gone_eggs: Vec<(PlayerId, Vec3)>,
    /// The players somebody hatched for since then.
    hatched_for: Vec<PlayerId>,
    /// Who is preparing an ability.
    casting: Vec<EntityId>,
    /// Who restores somebody, with a sound.
    restoring: Vec<(EntityId, SoundId)>,
    /// How many gifts of larvae wait in each building of the viewer.
    injects: Vec<(EntityId, u8)>,
    /// Room to renew the three lists above.
    casting_before: Vec<EntityId>,
    restoring_before: Vec<(EntityId, SoundId)>,
    injects_before: Vec<(EntityId, u8)>,
}

impl Default for WorldSounds {
    fn default() -> Self {
        Self {
            battle: None,
            voices: Voices::default(),
            tick: None,
            now: Vec::with_capacity(MOST_UNITS),
            before: Vec::with_capacity(MOST_UNITS),
            gone_eggs: Vec::with_capacity(MOST_BUSY),
            hatched_for: Vec::with_capacity(MOST_BUSY),
            casting: Vec::with_capacity(MOST_BUSY),
            restoring: Vec::with_capacity(MOST_BUSY),
            injects: Vec::with_capacity(MOST_BUSY),
            casting_before: Vec::with_capacity(MOST_BUSY),
            restoring_before: Vec::with_capacity(MOST_BUSY),
            injects_before: Vec::with_capacity(MOST_BUSY),
        }
    }
}

/// Where the sounds of a tick go.
struct Teller<'a> {
    sounds: &'a mut GameSounds,
    fog: Option<&'a BattleFog>,
    /// Whether the tick is of the present.
    heard: bool,
    now: f64,
}

impl Teller<'_> {
    /// Asks for `sound` at `bubble`, if the viewer is shown that.
    fn tell(&mut self, sound: Option<SoundId>, bubble: &BubbleRenderInstance) {
        if presence_of(self.fog, bubble).draws_bubble() {
            self.tell_at(sound, place(bubble));
        }
    }

    fn tell_at(&mut self, sound: Option<SoundId>, place: Vec3) {
        if let Some(sound) = sound.filter(|_| self.heard) {
            self.sounds.ask_for(sound, Place::At(place), self.now);
        }
    }
}

impl WorldSounds {
    /// The sound of the death of a building of the type `unit_type`, if somebody made it.
    pub(super) fn destroyed(&self, unit_type: UnitTypeId) -> Option<SoundId> {
        self.voices.kind(unit_type).destroyed
    }

    /// Whether `ongoing` still goes on.
    fn goes_on(&self, ongoing: Ongoing) -> bool {
        let id = ongoing.entity();
        let seen = |holds: fn(&Seen) -> bool| {
            let at = self.now.binary_search_by_key(&id, |seen| seen.id);
            at.is_ok_and(|at| holds(&self.now[at]))
        };
        match ongoing {
            Ongoing::Burns(_) => seen(|seen| seen.burns),
            Ongoing::IsRaised(_) => seen(|seen| seen.worked_on.is_some()),
            Ongoing::Restores(_) => self.restoring.iter().any(|&(healer, _)| healer == id),
        }
    }

    /// How `ongoing` is heard among the presented `bubbles`, where `heard_at` says how a place is, or
    /// `None` for one the viewer is not shown.
    pub(super) fn presence(
        &self,
        ongoing: Ongoing,
        (bubbles, fog): (&[BubbleRenderInstance], Option<&BattleFog>),
        heard_at: impl Fn(Option<Vec3>) -> Presence,
    ) -> Presence {
        let bubble = bubble_of(bubbles, ongoing.entity()).filter(|_| self.goes_on(ongoing));
        bubble.map_or(Presence::Gone, |bubble| {
            let shown = presence_of(fog, bubble).draws_bubble();
            heard_at(shown.then(|| place(bubble)))
        })
    }

    /// Forgets everything of the battle, whose loops end with that.
    fn leave(&mut self) {
        self.battle = None;
        self.tick = None;
        self.now.clear();
        self.casting.clear();
        self.restoring.clear();
        self.injects.clear();
    }

    /// Takes in `bubbles`, those of `tick`, and tells what is new of them.
    fn look(
        &mut self,
        bubbles: &[BubbleRenderInstance],
        rule: Option<&DamagedLook>,
        tick: u32,
        teller: &mut Teller<'_>,
    ) {
        std::mem::swap(&mut self.now, &mut self.before);
        self.now.clear();
        self.gone_eggs.clear();
        self.hatched_for.clear();
        let mut old = self.before.iter().peekable();
        for bubble in bubbles {
            while let Some(gone) = old.next_if(|old| old.id < bubble.entity_id) {
                if self.voices.kind(gone.unit_type).is_egg {
                    self.gone_eggs.push((gone.owner, gone.place));
                }
            }
            let before = old.next_if(|old| old.id == bubble.entity_id);
            let seen = Seen::new(bubble, before, rule, tick);
            self.now.push(seen);
            let kind = self.voices.kind(seen.unit_type);
            if seen.is_foundation && before.is_none_or(|before| !before.is_foundation) {
                teller.tell(kind.begun, bubble);
            }
            if let Some(before) = before {
                self.voices.tell_change(before, &seen, bubble, teller);
            } else {
                teller.tell(kind.launched, bubble);
                if kind.hatches {
                    self.hatched_for.push(seen.owner);
                }
            }
            if seen.burns && before.is_none_or(|before| !before.burns) {
                teller.follow(self.voices.burns, Ongoing::Burns(seen.id));
            }
            if seen.worked_on.is_some() && before.is_none_or(|before| before.worked_on.is_none()) {
                teller.follow(self.voices.raised, Ongoing::IsRaised(seen.id));
            }
        }
        for gone in old.filter(|gone| self.voices.kind(gone.unit_type).is_egg) {
            self.gone_eggs.push((gone.owner, gone.place));
        }
        // An egg that was killed leaves nobody behind.
        for &(owner, at) in &self.gone_eggs {
            let shown = teller.fog.is_none_or(|fog| fog.shows(owner, at.x, at.z));
            if shown && self.hatched_for.contains(&owner) {
                teller.tell_at(self.voices.hatch, at);
            }
        }
    }

    /// Takes in who restores somebody by the tethers `links`.
    fn look_at_links(&mut self, links: &[sim_types::LinkView], teller: &mut Teller<'_>) {
        std::mem::swap(&mut self.restoring, &mut self.restoring_before);
        self.restoring.clear();
        for link in links {
            let source = link.source;
            let sound = self.voices.ability(source.unit_type, source.ability);
            if let Some(sound) = sound {
                self.restoring.push((link.from, sound));
                if !self.restoring_before.contains(&(link.from, sound)) {
                    teller.follow(Some(sound), Ongoing::Restores(link.from));
                }
            }
        }
    }

    /// Takes in what `view` tells of `bubbles`: who prepares an ability, and larvae that are given.
    /// The `first` state of a battle is no news.
    fn look_at_view(
        &mut self,
        view: &PlayerView,
        bubbles: &[BubbleRenderInstance],
        first: bool,
        teller: &mut Teller<'_>,
    ) {
        std::mem::swap(&mut self.casting, &mut self.casting_before);
        std::mem::swap(&mut self.injects, &mut self.injects_before);
        self.casting.clear();
        self.injects.clear();
        let own = view.ability_preps.iter();
        let own = own.map(|prep| (prep.entity, Some(prep.ability_index)));
        let others = view.casting_others.iter().map(|&id| (id, None));
        for (id, ability) in own.chain(others) {
            self.casting.push(id);
            if first || self.casting_before.contains(&id) {
                continue;
            }
            if let Some(bubble) = bubble_of(bubbles, id) {
                let sound = match ability {
                    Some(index) => self.voices.ability(bubble.unit_type, index),
                    None => self.voices.kind(bubble.unit_type).prepares,
                };
                teller.tell(sound, bubble);
            }
        }
        for spawner in &view.larva_spawners {
            self.injects.push((spawner.entity, spawner.injects));
            let mut before = self.injects_before.iter();
            let before = before.find(|(id, _)| *id == spawner.entity);
            if !first && spawner.injects > before.map_or(0, |&(_, injects)| injects) {
                if let Some(bubble) = bubble_of(bubbles, spawner.entity) {
                    teller.tell(self.voices.inject, bubble);
                }
            }
        }
    }
}

impl Voices {
    /// Tells what is new of a unit that was like `before` and is like `now`, shown as `bubble`.
    fn tell_change(
        &self,
        before: &Seen,
        now: &Seen,
        bubble: &BubbleRenderInstance,
        teller: &mut Teller<'_>,
    ) {
        if self.kind(before.unit_type).is_egg && !self.kind(now.unit_type).is_egg {
            teller.tell(self.hatch, bubble);
        }
        if before.unit_type != now.unit_type {
            return;
        }
        match (before.carried, now.carried) {
            (None, Some(ResourceKind::Mineral)) => teller.tell(self.gather, bubble),
            (Some(_), None) => teller.tell(self.deliver, bubble),
            _ => {}
        }
    }
}

impl Teller<'_> {
    /// Lets the loop `sound` sound while `ongoing` goes on, also when the present is only reached later.
    fn follow(&mut self, sound: Option<SoundId>, ongoing: Ongoing) {
        if let Some(sound) = sound {
            self.sounds.follow(sound, Cause::Ongoing(ongoing));
        }
    }
}

/// What is read of the battle. A client without one of them has no such news.
#[derive(SystemParam)]
pub(super) struct Shown<'w> {
    session: Res<'w, BattleSession>,
    fog: Option<Res<'w, BattleFog>>,
    model: Option<Res<'w, HudModel>>,
    damaged: Option<Res<'w, DamagedLook>>,
}

/// Asks for the sounds of what changed on the map since the last frame.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
pub(super) fn sound_world(
    mut world: ResMut<'_, WorldSounds>,
    mut sounds: ResMut<'_, GameSounds>,
    (clock, time): (Res<'_, BattleClock>, Res<'_, Time<Real>>),
    shown: Shown<'_>,
) {
    let frames = &shown.session.frames;
    // While the past of a match is run again there is no world, and nothing of it is shown.
    let (Some(simulated), Some(battle)) = (shown.session.world(), frames.generation()) else {
        world.leave();
        return;
    };
    if world.battle != Some(battle) {
        world.leave();
        world.voices = Voices::new(sounds.sounds(), &simulated.catalog);
        world.battle = Some(battle);
    }
    let tick = frames.presented().tick.0;
    if world.tick == Some(tick) {
        return;
    }
    let first = world.tick.replace(tick).is_none();
    let mut teller = Teller {
        sounds: &mut sounds,
        fog: shown.fog.as_deref(),
        heard: clock.is_heard() && !first,
        now: time.elapsed_secs_f64(),
    };
    let bubbles = &frames.presented().bubbles;
    world.look(bubbles, shown.damaged.as_deref(), tick, &mut teller);
    world.look_at_links(frames.presented_effect_views().1, &mut teller);
    if let Some(model) = shown
        .model
        .as_deref()
        .filter(|model| model.viewer.is_some())
    {
        world.look_at_view(&model.view, bubbles, first, &mut teller);
    }
}
