//! Two clients play one match over a network in memory (plan `2026-12-22-lockstep-multiplayer`
//! §6, points 2 to 4).
//!
//! # Responsibility
//! Each test runs two applications with the production tick driver, command queue and
//! [`NetMatch`], headless, on the shipped default battle, and checks what the driver owes the
//! match: equal worlds, orders that survive their journey, answers to the right player, and a
//! clean end. The lockstep protocol itself is tested in the `lockstep` crate.
//!
//! # Invariants
//! - The two clients share nothing but the network. Where a test changes a world, it changes both
//!   at the same tick.

#![allow(clippy::expect_used, clippy::panic)]

#[allow(
    dead_code,
    reason = "shared by several test binaries that each use a subset"
)]
#[path = "support/battle_harness.rs"]
mod battle_harness;
#[path = "support/memory_link.rs"]
mod memory_link;
#[allow(
    dead_code,
    reason = "shared by several test binaries that each use a subset"
)]
#[path = "support/named_sounds.rs"]
mod named_sounds;

use std::time::Duration;

use bevy::app::AppExit;
use bevy::prelude::*;
use bevy::time::TimeUpdateStrategy;
use client::battle_hud::first_hint::FIRST_HINT_DELAY;
use client::battle_hud::match_notices::MatchNotices;
use client::battle_pipeline::commands::{
    RejectedSubmission, SessionGeneration, SubmissionError, SubmissionSequence,
};
use client::battle_pipeline::driver::{
    advance_battle_ticks, publish_combat_events, AdmissionOutcome, CommandNotice,
};
use client::battle_pipeline::session::{BattleSession, CommittedBattleMetadata};
use client::media::{load_registry, AtlasPixels, MediaDevice, MediaFailurePolicy};
use client::net_match::{receive_net_match, send_net_match, NetMatch, NetMatchError, RanTick};
use client::runtime_battle::{BattleDefinition, DEFAULT_BATTLE_SCENARIO, SKIRMISH_SCENARIO};
use client::vfx::CombatVisualEvent;
use client::{ClientMode, LabState, LabTab};
use lockstep::{
    EndReason, GuestConfig, HostConfig, Identity, Label, Lockstep, Phase, ReturnStage, RulesDigest,
    Seat, Slug, Wait,
};
use memory_link::{memory_links, Weather, WeatherControl};
use sim_core::SimWorld;
use sim_types::{
    EntityId, PlayerCommand, PlayerId, PlayerSlot, SimScalar, SimVec2, UnitOrder, UnitTypeId,
};

/// Time of one frame of both clients: 50 a second.
const FRAME: Duration = Duration::from_millis(20);

/// Most ticks one frame may run, however far behind the client is.
const TICKS_PER_FRAME: usize = 5;

/// 100 ms one way, nothing lost.
const FAR: Weather = Weather {
    delay: Duration::from_millis(100),
    loss: 0,
    cut: false,
};

/// One player's client.
struct Client {
    app: App,
    player: PlayerId,
    /// Every tick run so far.
    ran: Vec<RanTick>,
    notices: Vec<CommandNotice>,
    rejected: Vec<RejectedSubmission>,
    /// Whether the client was on its way back into the match when its last frame ended.
    is_returning: bool,
}

fn label(text: &str) -> Label {
    Label::new(text).expect("a valid label")
}

fn slug(text: &str) -> Slug {
    Slug::new(text).expect("a valid slug")
}

/// The host's session and the guest's.
fn sessions(seed: u64) -> [Lockstep; 2] {
    let host = HostConfig {
        identity: identity(),
        seat: Seat {
            slot: PlayerSlot::ALL[0],
            name: label("Ann"),
            loadout: slug("battle_automaton"),
        },
        guest_slot: PlayerSlot::ALL[1],
        guest_loadouts: vec![slug("battle_automaton")],
        map: slug("showcase_canyon"),
        map_digest: RulesDigest(2),
        seed,
    };
    [
        Lockstep::host(host, 1_111).expect("two slots"),
        Lockstep::join(guest_config(), 2_222),
    ]
}

/// What the guest brings.
fn guest_config() -> GuestConfig {
    GuestConfig {
        identity: identity(),
        name: label("Ben"),
        loadout: slug("battle_automaton"),
    }
}

/// What both clients are.
fn identity() -> Identity {
    Identity {
        build: label("test"),
        rules: RulesDigest(1),
    }
}

impl Client {
    /// A client with the starting world of `definition` committed and no match yet.
    fn new(definition: &BattleDefinition, player: PlayerId) -> Self {
        let mut world = definition.instantiate().expect("the starting world");
        let metadata = CommittedBattleMetadata::from_definition(definition).expect("metadata");
        let session = BattleSession::prepare(SessionGeneration::FIRST, &mut world, metadata)
            .expect("a session")
            .with_world(world);
        let assets = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let (registry, media) = load_registry(
            &assets.join("textures"),
            &definition.catalogs.units,
            &mut Assets::<Image>::default(),
            MediaDevice::CPU_ONLY,
            AtlasPixels::for_renderer(false),
            MediaFailurePolicy::default(),
        );
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .insert_resource(TimeUpdateStrategy::ManualDuration(FRAME))
            .add_event::<AppExit>()
            .add_event::<CombatVisualEvent>()
            .insert_resource(session)
            .insert_resource(registry)
            .insert_resource(media)
            .insert_resource(LabState {
                current_tab: LabTab::LiveBattle,
                // Nothing runs before the match is agreed; from then on the driver sees to it.
                battle_paused: true,
                ..default()
            })
            .add_systems(
                Update,
                (
                    receive_net_match,
                    advance_battle_ticks,
                    send_net_match,
                    publish_combat_events,
                )
                    .chain(),
            );
        // The first frame of an application passes no time.
        app.update();
        Self {
            app,
            player,
            ran: Vec::new(),
            notices: Vec::new(),
            rejected: Vec::new(),
            is_returning: false,
        }
    }

    fn frame(&mut self) {
        self.app.update();
        let world = self.app.world();
        let battle = world.resource::<BattleSession>();
        self.notices.extend(battle.notices.iter().cloned());
        self.rejected.extend(battle.rejected.iter().cloned());
        if let Some(net) = world.get_resource::<NetMatch>() {
            // The past is run on a thread, as fast as that can.
            let is_past = self.is_returning || net.is_returning();
            assert!(
                is_past || net.ran().len() <= TICKS_PER_FRAME,
                "one frame's work"
            );
            self.is_returning = net.is_returning();
            self.ran.extend_from_slice(net.ran());
        }
    }

    fn net(&self) -> &NetMatch {
        self.app.world().resource::<NetMatch>()
    }

    fn net_mut(&mut self) -> Mut<'_, NetMatch> {
        self.app.world_mut().resource_mut::<NetMatch>()
    }

    fn battle(&self) -> &BattleSession {
        self.app.world().resource::<BattleSession>()
    }

    fn world(&self) -> &SimWorld {
        self.battle().world().expect("a committed world")
    }

    fn lab(&mut self) -> Mut<'_, LabState> {
        self.app.world_mut().resource_mut::<LabState>()
    }

    /// Begins the match in the committed battle.
    fn start(&mut self) -> Result<(), NetMatchError> {
        self.app
            .world_mut()
            .resource_scope(|world, mut net: Mut<'_, NetMatch>| {
                net.start(world.resource::<BattleSession>())
            })
    }

    /// Gives an order as the client's input does.
    fn order(
        &mut self,
        entities: Vec<EntityId>,
        order: UnitOrder,
    ) -> Result<SubmissionSequence, SubmissionError> {
        let command = PlayerCommand {
            player_id: self.player,
            entities,
            order,
            queue: false,
        };
        let mut battle = self.app.world_mut().resource_mut::<BattleSession>();
        let (world, queue) = battle.world_and_commands();
        queue.submit(world.expect("a committed world"), command)
    }

    /// Units of this player that walk, in identity order.
    fn army(&self) -> Vec<EntityId> {
        let units = self.world().entities.values();
        units
            .filter(|unit| {
                unit.owner == self.player
                    && unit.is_alive()
                    && !unit.is_hidden()
                    && !unit.is_immobile
            })
            .map(|unit| unit.id)
            .collect()
    }
}

/// The shipped default battle.
fn default_battle() -> BattleDefinition {
    let assets = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let root = client::ResolvedAssetsRoot::from_directory(&assets).expect("the assets");
    BattleDefinition::load(root.as_path(), DEFAULT_BATTLE_SCENARIO.as_ref())
        .expect("the default battle")
}

/// Both clients and what lies between them.
struct Duel {
    clients: [Client; 2],
    weather: WeatherControl,
}

impl Duel {
    /// Two clients whose match runs.
    fn begin(weather: Weather) -> Self {
        let definition = default_battle();
        let mut clients = [PlayerId(0), PlayerId(1)].map(|player| Client::new(&definition, player));
        let (links, control) = memory_links(weather, 77);
        let sessions = sessions(definition.scenario.seed);
        for ((client, link), session) in clients.iter_mut().zip(links).zip(sessions) {
            client.app.insert_resource(NetMatch::new(session, link));
        }
        let mut duel = Self {
            clients,
            weather: control,
        };
        // The host says yes at once; the question, the yes and the offer travel first.
        let mut started = [false; 2];
        let mut loading = [0; 2];
        for _ in 0..200 {
            duel.frame();
            for (side, client) in duel.clients.iter_mut().enumerate() {
                let asked = client.net().question().map(|question| question.id);
                if let Some(question) = asked {
                    client.net_mut().answer(question, true);
                }
                let started = &mut started[side];
                if *started || !matches!(client.net().phase(), Phase::Loading(_)) {
                    continue;
                }
                client.lab().battle_paused = false;
                loading[side] += 1;
                // Some frames pass between the agreement and the start, as in a real client.
                if loading[side] > 10 {
                    assert_eq!(client.start(), Ok(()));
                    *started = true;
                }
            }
            if duel.clients.iter().all(|client| !client.ran.is_empty()) {
                return duel;
            }
        }
        panic!("the match did not start: {started:?}");
    }

    fn frame(&mut self) {
        for client in &mut self.clients {
            client.frame();
        }
    }

    /// Closes the guest's game as a crash does, starts it again and lets its past begin.
    fn restart_guest(&mut self, weather: Weather) {
        let key = self.clients[1].net().match_key().expect("a match");
        self.weather.set(Weather {
            cut: true,
            ..weather
        });
        let definition = default_battle();
        self.clients[1] = Client::new(&definition, PlayerId(1));
        self.weather.set(weather);
        let link = self.weather.end_again(1);
        let client = &mut self.clients[1];
        let session = Lockstep::join(guest_config(), 3_333).coming_back(key);
        client.app.insert_resource(NetMatch::new(session, link));
        for _ in 0..200 {
            self.frame();
            if matches!(self.clients[1].net().phase(), Phase::Replaying(_)) {
                assert_eq!(self.clients[1].start(), Ok(()));
                self.clients[1].lab().battle_paused = false;
                return;
            }
        }
        panic!("no way back: {:?}", self.clients[1].net().phase());
    }

    fn frames(&mut self, count: usize) {
        for _ in 0..count {
            self.frame();
        }
    }

    /// The ticks both have run, checked to be the same with the same results.
    fn common_ticks(&self) -> usize {
        let [host, guest] = &self.clients;
        let common = host.ran.len().min(guest.ran.len());
        for (ours, theirs) in host.ran[..common].iter().zip(&guest.ran[..common]) {
            assert_eq!(ours, theirs);
        }
        for client in &self.clients {
            assert_eq!(client.ran.len(), client.world().current_tick as usize);
        }
        common
    }

    fn assert_playing(&self) {
        for client in &self.clients {
            let phase = client.net().phase();
            assert!(matches!(phase, Phase::Playing(_)), "{phase:?}");
        }
    }
}

fn point(x: i32, y: i32) -> SimVec2 {
    SimVec2::new(SimScalar::from_i32(x), SimScalar::from_i32(y))
}

/// An order the client takes and the simulation refuses.
const UNKNOWN_PRODUCT: UnitOrder = UnitOrder::Produce {
    unit_type: UnitTypeId(u16::MAX),
};

fn producer(client: &Client) -> EntityId {
    let world = client.world();
    let trains = |unit: &&sim_core::Entity| {
        let archetype = world.catalog.get(unit.unit_type_id);
        unit.owner == client.player && archetype.is_ok_and(|a| !a.trains_units.is_empty())
    };
    let found = world.entities.values().find(trains);
    found.expect("a producer").id
}

fn result_of(notice: &CommandNotice) -> Result<usize, ()> {
    match &notice.outcome {
        AdmissionOutcome::Movement(outcome) => outcome
            .result
            .as_ref()
            .map(|receipt| receipt.recipient_count)
            .map_err(|_| ()),
        AdmissionOutcome::Production(outcome) => outcome.result.as_ref().map(|_| 1).map_err(|_| ()),
        AdmissionOutcome::Game(outcome) => outcome.result.as_ref().map(|_| 1).map_err(|_| ()),
    }
}

#[test]
fn two_clients_stay_equal_at_100_ms_with_losses_and_orders_from_both() {
    let mut duel = Duel::begin(Weather { loss: 5, ..FAR });
    assert_eq!(duel.clients[0].net().local_slot(), Some(PlayerSlot::ALL[0]));
    assert_eq!(duel.clients[1].net().local_slot(), Some(PlayerSlot::ALL[1]));
    let name = |seat: Option<&Seat>| seat.map(|seat| seat.name.clone());
    assert_eq!(name(duel.clients[1].net().local_seat()), Some(label("Ben")));
    assert_eq!(name(duel.clients[1].net().peer_seat()), Some(label("Ann")));

    let mut given = [Vec::new(), Vec::new()];
    for round in 0..240 {
        for (side, client) in duel.clients.iter_mut().enumerate() {
            let army = client.army();
            let part = army
                .into_iter()
                .skip(round % 3)
                .step_by(3)
                .collect::<Vec<_>>();
            if part.is_empty() {
                continue;
            }
            let round = i32::try_from(round).expect("few rounds");
            let target = point(20 + (round * 7) % 40, 20 + (round * 11) % 40);
            let order = if round % 2 == 0 {
                UnitOrder::Move { target }
            } else {
                UnitOrder::AttackMove { target }
            };
            given[side].push(client.order(part, order).expect("a legal order"));
        }
        duel.frames(10);
    }
    duel.frames(100);

    duel.assert_playing();
    let ticks = duel.common_ticks();
    assert!(ticks > 1_000, "{ticks} ticks");
    for (client, given) in duel.clients.iter().zip(&given) {
        assert!(given.len() > 50, "{} orders", given.len());
        let answered: Vec<_> = client
            .notices
            .iter()
            .map(|notice| notice.sequence)
            .collect();
        assert_eq!(&answered, given, "each order is answered once and in order");
        assert_eq!(client.rejected, []);
        assert_eq!(client.battle().commands.pending_len(), 0);
    }
}

#[test]
fn an_order_outlives_a_unit_that_dies_on_its_way() {
    let mut duel = Duel::begin(FAR);
    duel.frames(40);
    let squad = duel.clients[0].army()[..3].to_vec();
    let target = point(30, 30);
    let given = duel.clients[0].order(squad.clone(), UnitOrder::Move { target });
    let alone = duel.clients[0].order(squad[..1].to_vec(), UnitOrder::Move { target });
    // One of them falls on both machines at the start of the tick after the next.
    let death = duel.clients[0].world().current_tick + 2;
    let mut fallen = [false; 2];
    for _ in 0..60 {
        for (client, fallen) in duel.clients.iter_mut().zip(&mut fallen) {
            if client.world().current_tick == death && !*fallen {
                let mut battle = client.app.world_mut().resource_mut::<BattleSession>();
                let world = battle.world_mut().expect("a committed world");
                world.entities.get_mut(&squad[0]).expect("the unit").hp = SimScalar::ZERO;
                *fallen = true;
            }
        }
        duel.frame();
    }
    assert_eq!(fallen, [true; 2], "both worlds saw the death");
    duel.assert_playing();
    assert!(duel.common_ticks() > death as usize + 10);

    let [host, guest] = &duel.clients;
    let answers: Vec<_> = host
        .notices
        .iter()
        .map(|notice| (Ok(notice.sequence), result_of(notice)))
        .collect();
    assert_eq!(
        answers,
        [(given, Ok(2)), (alone, Err(()))],
        "the survivors obey; the order nobody is left for is refused"
    );
    assert!(guest.notices.is_empty(), "{:?}", guest.notices);
    // It had left before the unit died.
    let sent = host
        .ran
        .iter()
        .position(|tick| !tick.bundle.commands.is_empty());
    assert!(sent.expect("the order ran") > death as usize);
}

#[test]
fn a_refused_order_is_answered_to_its_giver_only() {
    let mut duel = Duel::begin(FAR);
    duel.frames(40);
    let mut given = Vec::new();
    // On successive ticks each side goes first once, so both places in the bundle are covered.
    for _ in 0..6 {
        let host = &mut duel.clients[0];
        let (hall, unit) = (producer(host), host.army()[0]);
        let target = point(30, 30);
        given.push((host.order(vec![hall], UNKNOWN_PRODUCT), Err(())));
        given.push((host.order(vec![unit], UnitOrder::Move { target }), Ok(1)));
        let guest = &mut duel.clients[1];
        let unit = guest.army()[0];
        let order = guest.order(vec![unit], UnitOrder::Move { target });
        order.expect("a legal order");
        duel.frame();
    }
    duel.frames(60);
    duel.assert_playing();
    let shared = duel.clients[0].ran.iter().any(|tick| {
        let players = tick.bundle.commands.iter().map(|command| command.player_id);
        players.collect::<std::collections::BTreeSet<_>>().len() == 2
    });
    assert!(shared, "some tick held orders of both players");
    let answers = |client: &Client| -> Vec<_> {
        let notices = client.notices.iter();
        notices
            .map(|notice| (Ok(notice.sequence), result_of(notice)))
            .collect()
    };
    assert_eq!(answers(&duel.clients[0]), given);
    let guests = answers(&duel.clients[1]);
    assert_eq!(guests.len(), 6);
    assert!(guests.iter().all(|(_, result)| *result == Ok(1)));
}

#[test]
fn an_outage_stops_both_and_a_hidden_tab_neither() {
    let mut duel = Duel::begin(FAR);
    // What stops a battle against the computer does not stop this one.
    let mut lab = duel.clients[1].lab();
    lab.current_tab = LabTab::VisualLab;
    lab.battle_paused = true;
    lab.simulation_speed = 4;
    duel.frames(200);
    let before = duel.common_ticks();
    assert!(before > 90, "{before} ticks in four seconds");
    assert_eq!(duel.clients[1].battle().frames.pending_event_count(), 0);

    duel.weather.set(Weather { cut: true, ..FAR });
    duel.frames(150);
    let stopped = duel.common_ticks();
    assert!(stopped < before + 30, "{stopped} ticks after {before}");
    for client in &duel.clients {
        let late = client.net().peer_late();
        assert!(late > Some(Duration::from_secs(2)), "{late:?}");
    }
    // An order given meanwhile is kept, and still shown as waiting.
    let unit = duel.clients[0].army()[0];
    let target = point(30, 30);
    let given = duel.clients[0].order(vec![unit], UnitOrder::Move { target });
    duel.frames(5);
    assert_eq!(duel.clients[0].battle().commands.pending_len(), 1);

    duel.weather.set(FAR);
    duel.frames(100);
    duel.assert_playing();
    let after = duel.common_ticks();
    // Of the 50 ticks of these two seconds the line's delay and the wait for the next word to a peer
    // that was silent, 0.3 s at most after three seconds, cost 4 to 13, by where the cut ends between two.
    assert!(after > stopped + 35, "{after} ticks after {stopped}");
    let [notice] = &duel.clients[0].notices[..] else {
        panic!("one answer: {:?}", duel.clients[0].notices);
    };
    assert_eq!((Ok(notice.sequence), result_of(notice)), (given, Ok(1)));
    assert_eq!(duel.clients[0].net().peer_late(), None);
    for client in &duel.clients {
        let interruption = client.net().interruption().expect("it is over");
        assert!(
            interruption.length >= Duration::from_secs(3) && interruption.ago < FRAME * 100,
            "{interruption:?}"
        );
    }
}

/// The line's news is heard while nobody sees the window, when a frame may take a second.
#[test]
fn a_player_whose_window_is_hidden_hears_that_the_other_is_back() {
    let names = ["alert_player_away", "alert_player_back", "match_start"];
    let mut duel = Duel::begin(FAR);
    let (send, commands) = std::sync::mpsc::sync_channel(64);
    let hidden = &mut duel.clients[1].app;
    client::sound::install(hidden, named_sounds::sounds(&names), send);
    duel.frames(200);
    let begun = named_sounds::started(&commands, &names);
    assert_eq!(begun, ["match_start"]);
    duel.weather.set(Weather { cut: true, ..FAR });
    duel.frames(200);
    let away = named_sounds::started(&commands, &names);
    assert_eq!(away, ["alert_player_away"]);
    duel.weather.set(FAR);
    let slow = TimeUpdateStrategy::ManualDuration(Duration::from_secs(1));
    duel.clients[1].app.insert_resource(slow);
    for _ in 0..4 {
        for _ in 0..50 {
            duel.clients[0].frame();
        }
        duel.clients[1].app.update();
    }
    let back = named_sounds::started(&commands, &names);
    assert_eq!(back, ["alert_player_back"]);
}

#[test]
fn a_pause_stops_both_until_its_owner_ends_it() {
    let mut duel = Duel::begin(FAR);
    duel.frames(50);
    assert_eq!(duel.clients[0].net_mut().set_paused(true), Ok(()));
    duel.frames(20);
    let paused = |by_us: bool| {
        let by_peer = !by_us;
        Some(Wait::Paused { by_us, by_peer })
    };
    assert_eq!(duel.clients[0].net().wait(), paused(true));
    assert_eq!(duel.clients[1].net().wait(), paused(false));
    let ticks = duel.common_ticks();
    duel.frames(50);
    assert_eq!(duel.common_ticks(), ticks);
    let frames = &duel.clients[1].battle().frames;
    assert_eq!(frames.presented().tick, frames.current().tick);
    assert_eq!(duel.clients[0].net_mut().set_paused(false), Ok(()));
    duel.frames(50);
    assert!(duel.common_ticks() > ticks + 20);
    duel.assert_playing();
}

#[test]
fn a_peer_that_leaves_ends_the_match_and_the_battle_stands() {
    let mut duel = Duel::begin(FAR);
    duel.frames(50);
    // Dropping the match is enough: it says goodbye itself.
    drop(
        duel.clients[1]
            .app
            .world_mut()
            .remove_resource::<NetMatch>(),
    );
    let host = &mut duel.clients[0];
    for _ in 0..50 {
        host.frame();
    }
    assert_eq!(host.net().end_reason(), Some(&EndReason::PeerLeft));
    assert_eq!(
        host.net().peer_seat().map(|seat| seat.slot),
        Some(PlayerSlot::ALL[1])
    );
    let tick = host.world().current_tick;
    let unit = host.army()[0];
    let target = point(30, 30);
    let given = host.order(vec![unit], UnitOrder::Move { target });
    for _ in 0..20 {
        host.frame();
    }
    assert_eq!(host.world().current_tick, tick);
    let [refused] = &host.rejected[..] else {
        panic!("one refusal: {:?}", host.rejected);
    };
    assert_eq!(Ok(refused.sequence), given);
    assert_eq!(refused.reason, SubmissionError::MatchOver);
    assert_eq!(host.battle().commands.pending_len(), 0);
    assert!(host.lab().battle_failure.is_none());
}

/// Ticks of its past that a client says it has done, on its way back.
fn replayed(client: &Client) -> Option<u32> {
    match client.net().coming_back_stage()? {
        ReturnStage::Replays { done, .. } => Some(done.0),
        ReturnStage::Asks | ReturnStage::Receives => None,
    }
}

/// The past runs beside the frames and not in them: each frame shows a little more of it, and the match
/// goes on in the world the other side has.
#[test]
fn the_past_is_run_beside_the_frames_and_ends_in_the_same_world() {
    let mut duel = Duel::begin(FAR);
    for x in [20, 40, 30] {
        for client in &mut duel.clients {
            let target = point(x, 32);
            let given = client.order(client.army(), UnitOrder::Move { target });
            given.expect("an order");
        }
        duel.frames(200);
    }
    let before = duel.clients[1].ran.len();
    duel.restart_guest(FAR);
    let mut shown = Vec::new();
    for _ in 0..5_000 {
        duel.frame();
        let guest = &duel.clients[1];
        let Some(done) = replayed(guest) else {
            break;
        };
        assert!(guest.battle().has_battle() && guest.battle().world().is_none());
        assert_eq!(guest.battle().frames.current().tick.0, 0, "nothing to draw");
        // What both players read may be ahead of the world by what the thread needs, not by more.
        let ran = guest.ran.len();
        assert!(done as usize <= 3 * ran + 16, "{done} said, {ran} run");
        shown.push(done);
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(shown[0] <= 16, "the first frame did not wait: {shown:?}");
    assert!(shown.len() > 3 && shown.is_sorted(), "{shown:?}");
    assert!(duel.clients[1].world().current_tick as usize >= before);
    // The countdown takes five seconds.
    duel.frames(500);
    duel.assert_playing();
    assert!(duel.common_ticks() > before + 50);
    assert!(duel.clients[1].notices.is_empty(), "the past is no news");
}

#[test]
fn a_player_leaves_while_the_past_is_run() {
    let mut duel = Duel::begin(FAR);
    duel.frames(200);
    duel.restart_guest(FAR);
    duel.frame();
    assert!(replayed(&duel.clients[1]).is_some());
    duel.clients[1].net_mut().leave();
    duel.frames(20);
    let reasons = duel.clients.each_ref().map(|c| c.net().end_reason());
    assert_eq!(
        reasons,
        [Some(&EndReason::PeerGaveUp), Some(&EndReason::Left)]
    );
    let guest = &mut duel.clients[1];
    assert!(guest.lab().battle_failure.is_none());
    let mut battle = guest.app.world_mut().resource_mut::<BattleSession>();
    battle.end().expect("another generation");
    assert!(!battle.has_battle());
}

#[test]
fn a_battle_that_fails_or_goes_leaves_the_match() {
    let failure: fn(&mut Client) = |client| {
        client.lab().battle_failure = Some("the renderer failed".into());
    };
    let released: fn(&mut Client) = |client| {
        let mut battle = client.app.world_mut().resource_mut::<BattleSession>();
        battle.release_world();
    };
    for end in [failure, released] {
        let mut duel = Duel::begin(FAR);
        duel.frames(20);
        end(&mut duel.clients[1]);
        duel.frames(50);
        let reasons = duel.clients.each_ref().map(|c| c.net().end_reason());
        assert_eq!(
            reasons,
            [Some(&EndReason::PeerLeft), Some(&EndReason::Left)]
        );
    }
}

#[test]
fn a_failing_simulation_is_reported_and_leaves_the_match() {
    let mut duel = Duel::begin(FAR);
    duel.frames(20);
    let mut battle = duel.clients[1]
        .app
        .world_mut()
        .resource_mut::<BattleSession>();
    battle.world_mut().expect("a committed world").current_tick += 1;
    duel.frames(50);
    let failure = duel.clients[1].lab().battle_failure.clone();
    assert!(failure.is_some_and(|text| text.contains("differs from published tick")));
    let reasons = duel.clients.each_ref().map(|c| c.net().end_reason());
    assert_eq!(
        reasons,
        [Some(&EndReason::PeerLeft), Some(&EndReason::Left)]
    );
}

#[test]
fn a_battle_that_has_run_cannot_become_the_match() {
    let mut duel = Duel::begin(FAR);
    duel.frames(10);
    let ran = duel.clients[0].world().current_tick;
    assert_eq!(duel.clients[0].start(), Err(NetMatchError::AlreadyRun(ran)));
    duel.assert_playing();
}

/// The line that tells a newcomer how to mine is for a match against the computer. The same battle
/// at the same tick shows it as soon as it is no network match.
#[test]
fn a_network_match_shows_no_first_hint() {
    let mut harness =
        battle_harness::Harness::boot_scenario(ClientMode::Skirmish, SKIRMISH_SCENARIO);
    let mut guest = App::new();
    guest
        .add_plugins(MinimalPlugins)
        .insert_resource(TimeUpdateStrategy::ManualDuration(FRAME))
        .add_systems(Update, (receive_net_match, send_net_match).chain());
    let (links, _weather) = memory_links(FAR, 77);
    for ((app, link), session) in [&mut harness.app, &mut guest]
        .into_iter()
        .zip(links)
        .zip(sessions(1))
    {
        app.insert_resource(NetMatch::new(session, link));
    }
    for _ in 0..200 {
        harness.step(1);
        guest.update();
        let mut net = harness.app.world_mut().resource_mut::<NetMatch>();
        if let Some(question) = net.question().map(|question| question.id) {
            net.answer(question, true);
        }
        if matches!(net.phase(), Phase::Loading(_)) {
            break;
        }
    }
    harness
        .app
        .world_mut()
        .resource_scope(|world, mut net: Mut<'_, NetMatch>| {
            net.start(world.resource::<BattleSession>())
        })
        .expect("both agreed");

    // The guest plays no ticks, so the battle is built again as it stands when the line is due.
    let app = harness.app.world_mut();
    let definition = app.resource::<BattleDefinition>();
    let mut world = definition.instantiate().expect("the starting world");
    let due = FIRST_HINT_DELAY.as_millis() / 40 + 1;
    world.current_tick = u32::try_from(due).expect("a few seconds");
    let metadata = CommittedBattleMetadata::from_definition(definition).expect("metadata");
    let mut session = app.resource_mut::<BattleSession>();
    let generation = session.commands.generation().expect("a battle");
    *session = BattleSession::prepare(generation, &mut world, metadata)
        .expect("a session")
        .with_world(world);
    let hinted = |harness: &battle_harness::Harness| {
        let notices = harness.app.world().resource::<MatchNotices>();
        notices.lines().next().is_some()
    };
    harness.step(3);
    assert!(!hinted(&harness));
    harness.app.world_mut().remove_resource::<NetMatch>();
    harness.step(3);
    assert!(hinted(&harness));
}
