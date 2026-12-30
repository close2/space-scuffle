//! Asks for the sounds of the interface, the alerts and the units' answers.
//!
//! # Responsibility
//! Once a frame [`sound_interface`] looks at what the player was told and did since the last one, and
//! asks [`GameSounds`] for its sounds by name:
//! - what the feed, the minimap's alerts, the command queue and the control groups counted in their
//!   [`Cues`];
//! - a pressed button, by the mouse or by its key, and the match menu closing;
//! - what the state on screen shows to have changed: the line to the other player, the verdict, a match
//!   that begins, a unit that is there, research that is done;
//! - the answer of the unit the panel leads with, to a selection (`units/<slug>/select`) and to an
//!   order (`units/<slug>/order`), with the slug from the catalog; a building answers a selection with the
//!   sound of its faction (`select_building_<faction>`) and an order with none but the order's own.
//!
//! # What is not heard
//! - News of a past that is caught up with ([`BattleClock::is_heard`]). News of the line to the other
//!   player is always of the present, and is heard while the window is hidden.
//! - The same news within [`NEWS_GAP`]. How often an attack is news at all is the rule of the minimap's
//!   alerts.
//! - The click of a button whose order is answered on the same frame, by the order's sound or by that of
//!   a refusal: one press, one sound.
//! - A unit that comes to the viewer by a change of its owner: it was not made for them.
//! - An attack on a unit that is in view: the fight itself is heard.
//!
//! # Invariants
//! - It changes nothing of what it reads but the note of a pressed button.
//! - A frame without news allocates nothing.

use std::time::Duration;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use bevy_egui::EguiContext;
use lockstep::Wait;
use sim_core::catalog::{UnitArchetype, UnitCatalog};
use sim_types::{CommandSubject, EntityId, OptionLock, PlayerId, PlayerView, ShapeKind};

use super::cues::{Cue, Cues, CUES};
use super::director::{GameSounds, Place};
use super::BattleClock;
use crate::battle_hud::catalog::CommandCatalog;
use crate::battle_hud::feed::BattleFeed;
use crate::battle_hud::look;
use crate::battle_hud::model::HudModel;
use crate::battle_hud::result::{ResultScreen, ViewerResult};
use crate::battle_pipeline::commands::SessionGeneration;
use crate::battle_pipeline::session::BattleSession;
use crate::battle_selection::BattleSelection;
use crate::minimap::alerts::{AlertKind, AlertLog};
use crate::net_match::NetMatch;
use crate::skirmish::SkirmishSetup;

/// Seconds in which the same news is not heard a second time.
const NEWS_GAP: f64 = 3.0;

/// The last tick at which a match still begins: two seconds. A match entered later is one that
/// goes on.
const BEGINNING: u32 = 50;

/// What the name of the answer of a building begins with, before the slug of its faction.
pub(super) const SELECT_BUILDING: &str = "select_building_";

/// Room for the units of a long match, so that a new one allocates nothing.
const MOST_UNITS: usize = 4_096;

/// Where the news stands. A client without one of them has no such news.
#[derive(SystemParam)]
pub(super) struct Told<'w> {
    session: Res<'w, BattleSession>,
    feed: Option<Res<'w, BattleFeed>>,
    alerts: Option<Res<'w, AlertLog>>,
    selection: Option<Res<'w, BattleSelection>>,
    model: Option<Res<'w, HudModel>>,
    result: Option<Res<'w, ResultScreen>>,
    setup: Option<Res<'w, SkirmishSetup>>,
    net: Option<Res<'w, NetMatch>>,
}

/// What was known on the last frame.
#[derive(Debug)]
pub(super) struct Listener {
    feed: Cues,
    alerts: Cues,
    orders: Cues,
    groups: Cues,
    choices: u64,
    unit_orders: u64,
    menu_depth: u8,
    line: Line,
    battle: BattleNews,
    /// When each news was heard last, seconds.
    heard_at: [f64; CUES],
}

impl Default for Listener {
    fn default() -> Self {
        Self {
            feed: Cues::default(),
            alerts: Cues::default(),
            orders: Cues::default(),
            groups: Cues::default(),
            choices: 0,
            unit_orders: 0,
            menu_depth: 0,
            line: Line::default(),
            battle: BattleNews::default(),
            heard_at: [f64::NEG_INFINITY; CUES],
        }
    }
}

impl Listener {
    /// Asks for the sound of `cue`, unless it is news that was just heard.
    fn say(&mut self, sounds: &mut GameSounds, cue: Cue, now: f64) {
        let mut cue = cue;
        if self.is_stale(cue, now) {
            // Every refused order is answered, also when supply is no news any more.
            if cue != Cue::Supply {
                return;
            }
            cue = Cue::Refusal;
        }
        self.heard_at[cue as usize] = now;
        sounds.ask(cue.name(), Place::Interface, now);
    }

    fn is_stale(&self, cue: Cue, now: f64) -> bool {
        cue.is_news() && now - self.heard_at[cue as usize] < NEWS_GAP
    }
}

/// How the line to the other player of a match over a network stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LineState {
    /// The match runs, or waits too briefly to tell.
    Runs,
    /// It stands still: somebody paused, or, if `cut`, the other player is not heard.
    Stands { cut: bool },
    /// It goes on after this many seconds, rounded up.
    GoesOnIn(u64),
}

impl LineState {
    /// `None` when no match over a network runs here, or this side is on its way back into one.
    fn of(net: &NetMatch) -> Option<Self> {
        if !net.is_started() || net.end_reason().is_some() || net.is_returning() {
            return None;
        }
        let cut = net.outage_left().is_some();
        Some(match net.wait() {
            Some(Wait::Resuming(left)) => {
                Self::GoesOnIn(left.as_secs() + u64::from(left.subsec_nanos() > 0))
            }
            Some(Wait::Paused { .. }) => Self::Stands { cut },
            _ if cut => Self::Stands { cut },
            _ => Self::Runs,
        })
    }
}

/// The line to the other player as it was told last.
#[derive(Debug, Default)]
struct Line {
    state: Option<LineState>,
    /// Whether the end of the present cut was told: [`NetMatch::interruption`] tells of it once more.
    told: bool,
    /// How long ago the latest interruption ended.
    ended: Option<Duration>,
}

impl Line {
    /// What is new when the line stands at `state` and the latest interruption ended `ended` ago.
    fn follow(&mut self, state: Option<LineState>, ended: Option<Duration>) -> [Option<Cue>; 2] {
        use LineState::{GoesOnIn, Stands};
        let before = std::mem::replace(&mut self.state, state);
        let newly_ended = ended.is_some_and(|ago| self.ended.is_none_or(|before| ago < before));
        self.ended = ended;
        let (Some(before), Some(state)) = (before, state) else {
            // Who comes into a match, or leaves it, knows how it stands.
            self.told = false;
            return [None; 2];
        };
        let stood = matches!(before, Stands { .. });
        let mut news = [None; 2];
        match state {
            Stands { .. } if !stood => {
                news[0] = Some(Cue::PlayerAway);
                self.told = false;
            }
            Stands { .. } => {}
            _ if stood => {
                news[0] = Some(Cue::PlayerBack);
                self.told = before == Stands { cut: true } && !newly_ended;
            }
            // A computer that slept hears of the interruption only when it is over.
            _ if newly_ended => {
                news[0] = (!self.told).then_some(Cue::PlayerBack);
                self.told = false;
            }
            _ => {}
        }
        if matches!(state, GoesOnIn(1..)) && state != before {
            news[1] = Some(Cue::Countdown);
        }
        news
    }
}

/// What the running battle has shown so far.
#[derive(Debug)]
struct BattleNews {
    battle: Option<SessionGeneration>,
    /// Whether it began, for the player or before they came.
    begun: bool,
    /// Tick of the view the next two were read from.
    tick: Option<u32>,
    /// The units of all players that were seen finished, by ID, so that one that changes its owner is
    /// no new one.
    units: Vec<EntityId>,
    /// The most upgrades the viewer was seen to have. It never falls: who loses the building for them
    /// does not see them until it stands again.
    upgrades: usize,
    decided: bool,
}

impl Default for BattleNews {
    fn default() -> Self {
        Self {
            battle: None,
            begun: false,
            tick: None,
            units: Vec::with_capacity(MOST_UNITS),
            upgrades: 0,
            decided: false,
        }
    }
}

impl BattleNews {
    /// Starts again if `battle` is another one than before.
    fn enter(&mut self, battle: Option<SessionGeneration>) {
        if self.battle != battle {
            self.battle = battle;
            self.begun = false;
            self.tick = None;
            self.units.clear();
            self.upgrades = 0;
            self.decided = false;
        }
    }

    /// Takes in that the battle shows `tick`; whether it begins with it. Nothing begins for who is
    /// `returning` into it.
    fn begins(&mut self, tick: u32, returning: bool) -> bool {
        let begins = !self.begun && tick > 0;
        self.begun |= begins;
        begins && tick <= BEGINNING && !returning
    }

    /// Takes in the verdict, and returns what it sounds like the first time.
    fn decide(&mut self, verdict: Option<ViewerResult>) -> Option<Cue> {
        let cue = match verdict? {
            ViewerResult::Victory => Cue::Victory,
            ViewerResult::Defeat | ViewerResult::Eliminated => Cue::Defeat,
            ViewerResult::Draw => Cue::Draw,
        };
        (!std::mem::replace(&mut self.decided, true)).then_some(cue)
    }

    /// Takes in the state of `model` with the presented `bubbles`, and returns whether a unit is ready
    /// and whether research is done since the tick before. The first state of a battle is no news.
    fn look(&mut self, session: &BattleSession, model: &HudModel) -> [Option<Cue>; 2] {
        let tick = model.view.tick.0;
        let (Some(viewer), true) = (model.viewer, self.tick != Some(tick)) else {
            return [None; 2];
        };
        let first = self.tick.replace(tick).is_none();
        let ready = self.meet_units(session, model, viewer);
        let upgrades = researched(&model.view);
        let done = upgrades > self.upgrades;
        self.upgrades = self.upgrades.max(upgrades);
        [
            (ready && !first).then_some(Cue::UnitReady),
            (done && !first).then_some(Cue::Research),
        ]
    }

    /// Takes in the units that are finished and here; whether a new one is `viewer`'s. What is on its
    /// way into another shape (an egg) is none until it is done.
    fn meet_units(&mut self, session: &BattleSession, model: &HudModel, viewer: PlayerId) -> bool {
        let mut new = false;
        let bubbles = &session.frames.presented().bubbles;
        for bubble in bubbles {
            let id = bubble.entity_id;
            let known = self.units.binary_search(&id);
            let is_unit = |catalog: &CommandCatalog| {
                catalog.is_ordered_unit(bubble.unit_type)
                    && model.arriving.binary_search(&id).is_err()
            };
            match (known, is_unit(&model.catalog)) {
                (Ok(at), false) => {
                    self.units.remove(at);
                }
                (Err(at), true) => {
                    self.units.insert(at, id);
                    new |= bubble.owner == viewer;
                }
                _ => {}
            }
        }
        new
    }
}

/// How many upgrades the owner of `view` is seen to have.
fn researched(view: &PlayerView) -> usize {
    let options = view.options.iter();
    options
        .filter(|option| {
            matches!(option.subject, CommandSubject::Research(_))
                && option.lock == Some(OptionLock::Researched)
        })
        .count()
}

/// Whether the newest attack on a unit of `alerts` is in the picture `camera` shows.
fn is_in_view(
    alerts: &AlertLog,
    cameras: &Query<'_, '_, (&Camera, &GlobalTransform, &crate::RtsCamera)>,
) -> bool {
    let mut attacks = alerts.alerts().iter().rev();
    let attack = attacks.find(|alert| alert.kind == AlertKind::Unit);
    let (Some(attack), Ok((camera, transform, rts))) = (attack, cameras.get_single()) else {
        return false;
    };
    let place = Vec3::new(attack.at.x, rts.look_at_y, attack.at.y);
    camera
        .world_to_ndc(transform, place)
        .is_some_and(|ndc| ndc.z > 0.0 && ndc.x.abs() <= 1.0 && ndc.y.abs() <= 1.0)
}

/// Asks for what is new to the player on this frame.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy passes system parameters by value"
)]
pub(super) fn sound_interface(
    mut listener: Local<'_, Listener>,
    mut sounds: ResMut<'_, GameSounds>,
    (clock, time): (Res<'_, BattleClock>, Res<'_, Time<Real>>),
    told: Told<'_>,
    mut windows: Query<'_, '_, &mut EguiContext, With<PrimaryWindow>>,
    cameras: Query<'_, '_, (&Camera, &GlobalTransform, &crate::RtsCamera)>,
) {
    let now = time.elapsed_secs_f64();
    let sounds = &mut *sounds;
    let listener = &mut *listener;
    let pressed = windows
        .get_single_mut()
        .is_ok_and(|mut window| look::take_press(window.get_mut()));
    let net = told.net.as_deref();
    // While the past of a match is run again, nothing of it is shown.
    let returning = net.is_some_and(NetMatch::is_returning);
    let present = !returning && told.session.world().is_some();
    let heard = present && clock.is_heard();
    press_and_order(listener, sounds, &told, (pressed, heard), now);

    let ended = net.and_then(NetMatch::interruption).map(|over| over.ago);
    let state = net.and_then(LineState::of);
    for cue in listener.line.follow(state, ended).into_iter().flatten() {
        listener.say(sounds, cue, now);
    }

    let queue = &told.session.commands;
    listener.battle.enter(queue.generation());
    let feed = told.feed.as_deref();
    let news = feed.map(|feed| listener.feed.catch_up(feed.cues()));
    for cue in news.into_iter().flatten().filter(|_| heard) {
        listener.say(sounds, cue, now);
    }
    if let Some(alerts) = told.alerts.as_deref() {
        for cue in listener.alerts.catch_up(alerts.cues()) {
            let seen = cue == Cue::UnitAttack && is_in_view(alerts, &cameras);
            // The player's own ping is an answer, and no news of the battle.
            if (heard || !cue.is_news()) && !seen {
                listener.say(sounds, cue, now);
            }
        }
    }
    if !present {
        return;
    }
    let tick = told.session.frames.presented().tick.0;
    if listener.battle.begins(tick, returning) {
        listener.say(sounds, Cue::MatchStart, now);
    }
    if let Some(model) = told.model.as_deref().filter(|model| !model.settled) {
        for cue in listener
            .battle
            .look(&told.session, model)
            .into_iter()
            .flatten()
        {
            if heard {
                listener.say(sounds, cue, now);
            }
        }
    }
    let verdict = told.result.as_deref().and_then(ResultScreen::verdict);
    if let Some(cue) = listener.battle.decide(verdict) {
        listener.say(sounds, cue, now);
    }
}

/// Answers what the player did: a button, the menu, a group, an order, a selection. `pressed` is
/// whether the mouse pressed a button, and `heard` whether the feed's news is.
fn press_and_order(
    listener: &mut Listener,
    sounds: &mut GameSounds,
    told: &Told<'_>,
    (pressed, heard): (bool, bool),
    now: f64,
) {
    let queue = &told.session.commands;
    let cues = queue.cues();
    let refused = told.feed.as_deref().is_some_and(|feed| {
        let mut refusals = [Cue::Refusal, Cue::Supply].into_iter();
        refusals.any(|cue| listener.feed.lacks(feed.cues(), cue))
    });
    let mut orders = [Cue::OrderMove, Cue::OrderAttack, Cue::Place].into_iter();
    let answered = orders.any(|cue| listener.orders.lacks(cues, cue)) || (refused && heard);
    let depth = told.setup.as_deref().map_or(0, SkirmishSetup::menu_depth);
    if depth < std::mem::replace(&mut listener.menu_depth, depth) {
        listener.say(sounds, Cue::MenuBack, now);
    } else if (pressed || listener.orders.lacks(cues, Cue::Click)) && !answered {
        listener.say(sounds, Cue::Click, now);
    }
    let orders = listener.orders.catch_up(cues);
    for cue in orders.filter(|&cue| cue != Cue::Click) {
        listener.say(sounds, cue, now);
    }
    let Some(selection) = told.selection.as_deref() else {
        return;
    };
    for cue in listener.groups.catch_up(selection.cues()) {
        listener.say(sounds, cue, now);
    }
    let orders = queue.unit_orders();
    let ordered = std::mem::replace(&mut listener.unit_orders, orders) != orders;
    let choices = selection.choices();
    let chosen = std::mem::replace(&mut listener.choices, choices) != choices;
    let event = match (ordered, chosen) {
        (true, _) => "order",
        (false, true) => "select",
        (false, false) => return,
    };
    let answer = || {
        let catalog = &told.session.world()?.catalog;
        let lead = leading_unit(told, catalog).filter(|_| !selection.ids().is_empty())?;
        if !matches!(lead.shape, ShapeKind::BuildingDome { .. }) {
            return Some(format!("units/{}/{event}", lead.slug));
        }
        let faction = catalog.factions().faction(lead.faction)?;
        (!ordered).then(|| format!("{SELECT_BUILDING}{}", faction.slug))
    };
    if let Some(name) = answer() {
        sounds.ask(&name, Place::Unit, now);
    }
}

/// The viewer's unit or building the panel leads with, by its entry in `catalog`.
fn leading_unit<'a>(told: &Told<'_>, catalog: &'a UnitCatalog) -> Option<&'a UnitArchetype> {
    let model = told.model.as_deref()?;
    let lead = model.lead.filter(|lead| Some(lead.owner) == model.viewer)?;
    catalog.get(lead.unit_type).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    const AWAY: Option<LineState> = Some(LineState::Stands { cut: true });
    const PAUSED: Option<LineState> = Some(LineState::Stands { cut: false });
    const RUNS: Option<LineState> = Some(LineState::Runs);

    /// Follows frames in which nothing but the state changes, and returns what is heard.
    fn heard(line: &mut Line, states: &[Option<LineState>]) -> Vec<Cue> {
        let news = states.iter().map(|&state| line.follow(state, line.ended));
        news.flatten().flatten().collect()
    }

    #[test]
    fn a_cut_line_is_told_when_it_breaks_and_once_when_it_is_back() {
        let mut line = Line::default();
        let left = |seconds| Some(LineState::GoesOnIn(seconds));
        let away = heard(&mut line, &[RUNS, RUNS, AWAY, PAUSED, AWAY]);
        assert_eq!(away, [Cue::PlayerAway]);
        let back = heard(&mut line, &[left(2), left(2), left(1), left(0)]);
        assert_eq!(back, [Cue::PlayerBack, Cue::Countdown, Cue::Countdown]);
        // The match runs, and says how long it was interrupted.
        assert_eq!(line.follow(RUNS, Some(Duration::ZERO)), [None; 2]);
        // A computer that slept was never told that the line was cut.
        let later = line.follow(RUNS, Some(Duration::from_secs(9)));
        assert_eq!(later, [None; 2]);
        let woken = line.follow(RUNS, Some(Duration::ZERO));
        assert_eq!(woken, [Some(Cue::PlayerBack), None]);
        assert_eq!(
            heard(&mut line, &[PAUSED, RUNS]),
            [Cue::PlayerAway, Cue::PlayerBack]
        );
    }

    #[test]
    fn who_comes_into_a_match_or_leaves_it_is_told_nothing_of_the_line() {
        let mut line = Line::default();
        assert_eq!(heard(&mut line, &[None, AWAY, None, RUNS, None]), []);
    }

    #[test]
    fn a_match_begins_once_and_only_at_its_beginning() {
        let mut news = BattleNews::default();
        assert!(!news.begins(0, false), "it is still paused");
        assert!(news.begins(1, false));
        assert!(!news.begins(2, false));
        for (tick, returning) in [(BEGINNING + 1, false), (1, true)] {
            let mut news = BattleNews::default();
            assert!(!news.begins(tick, returning));
            assert!(!news.begins(tick + 1, false));
        }
    }

    #[test]
    fn a_match_is_won_or_lost_once() {
        let mut news = BattleNews::default();
        assert_eq!(news.decide(None), None);
        assert_eq!(
            news.decide(Some(ViewerResult::Eliminated)),
            Some(Cue::Defeat)
        );
        assert_eq!(news.decide(Some(ViewerResult::Defeat)), None);
        let draw = BattleNews::default().decide(Some(ViewerResult::Draw));
        assert_eq!(draw, Some(Cue::Draw));
    }
}
