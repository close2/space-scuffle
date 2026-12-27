//! Real worlds for the tests: the shipped map, rules and scripted players.
//!
//! # Responsibility
//! [`Shipped`] holds what two clients load from `assets/`, and [`Player`] is one client's half of
//! a match: its world, built from the agreed setup, and a scripted opponent that gives the orders
//! a person would.
//!
//! # Invariants
//! - The two players share nothing but the files. Each scripted player reads its own world only
//!   and orders through its own session, so its orders take the way a person's would.

#![allow(dead_code)]

use super::network::{offered, play_due, welcome, AnyError, TestResult};
use lockstep::{Lockstep, MatchSetup, Phase, RulesDigest, Turn};
use opponent::{load_opponents, Opponent, OpponentSlot, ScriptLibrary};
use sim_core::catalog::RuntimeCatalogs;
use sim_core::scenario::{build_world_with_catalogs, PlayerSetup, StartLoadoutCatalog};
use sim_core::SimWorld;
use sim_map::{MapDocument, MapFile};
use sim_types::{EntityId, PlayerId, RenderSnapshot, Tick, TickBundle};
use std::path::PathBuf;

/// Recorded ticks a returning client runs in one frame.
const REPLAYED_PER_FRAME: usize = 20;

/// The files both clients have.
pub struct Shipped {
    root: PathBuf,
    map: MapDocument,
    loadouts: StartLoadoutCatalog,
    pub catalogs: RuntimeCatalogs,
    scripts: ScriptLibrary,
}

impl Shipped {
    pub fn load(map: &str) -> Result<Self, AnyError> {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        Ok(Self {
            map: MapFile::load(&root.join(format!("maps/{map}.scmap.ron")))?.decode()?,
            loadouts: StartLoadoutCatalog::load(root.join("catalog/start_loadouts.ron"))?,
            catalogs: RuntimeCatalogs::load_from_directory(root.join("catalog"))?,
            scripts: ScriptLibrary::load(&root)?,
            root,
        })
    }

    /// The start loadouts a script plays, sorted.
    pub fn scripted_loadouts(&self) -> Vec<String> {
        let scripts = self.scripts.scripts().iter();
        scripts.map(|entry| entry.script.loadout.clone()).collect()
    }

    /// The digest of `file` below the assets root.
    pub fn digest(&self, file: &str) -> Result<RulesDigest, AnyError> {
        let content = std::fs::read(self.root.join(file))?;
        Ok(RulesDigest::of_files([(file, &content[..])]))
    }

    /// The starting world of `setup`.
    pub fn world(&self, setup: &MatchSetup) -> Result<SimWorld, AnyError> {
        let players = players_of(setup);
        let catalogs = self.catalogs.clone();
        Ok(build_world_with_catalogs(
            &self.map,
            &self.loadouts,
            &players,
            setup.seed,
            catalogs.units,
            catalogs.upgrades,
        )?)
    }

    /// The scripted player of `slot` in `setup`, at the strongest level: the tests need many
    /// orders, whatever the default level is tuned to.
    pub fn script(&self, setup: &MatchSetup, slot: u8) -> Result<Opponent, AnyError> {
        let players = players_of(setup);
        let own = players.iter().find(|player| player.player_slot == slot);
        let loadout = &own.ok_or("the slot plays")?.loadout_slug;
        let entry = self.scripts.for_loadout(loadout).next();
        let slots = [OpponentSlot {
            player_slot: slot,
            script: entry.ok_or("a script plays the loadout")?.path.clone(),
            level: Some("hard".to_owned()),
        }];
        let loaded = load_opponents(&self.root, &slots, &players, &self.catalogs)?;
        let loaded = loaded.first().ok_or("one slot, one player")?;
        Ok(loaded.start(&self.map, setup.seed))
    }
}

fn players_of(setup: &MatchSetup) -> [PlayerSetup; 2] {
    [&setup.host, &setup.guest].map(|seat| PlayerSetup {
        player_slot: seat.slot.id().0,
        loadout_slug: seat.loadout.as_str().to_owned(),
    })
}

/// Drops the recipients that died since the order was given.
pub fn drop_lost(turn: &mut Turn, world: &SimWorld) {
    let commands = |player: PlayerId, id: EntityId| {
        let entity = world.entities.get(&id);
        entity.is_some_and(|entity| entity.owner == player && entity.is_alive())
    };
    turn.retain_recipients(commands);
}

/// One client: a world and who orders its units about.
pub struct Player {
    pub world: SimWorld,
    script: Opponent,
    snapshot: RenderSnapshot,
    /// Checksum after each tick, the starting world's first.
    pub checksums: Vec<u64>,
    /// Commands run, both players' together.
    pub commands: usize,
    /// Every tick run, as a client records it: after the lost recipients were dropped.
    pub record: Vec<TickBundle>,
}

impl Player {
    pub fn new(shipped: &Shipped, setup: &MatchSetup, slot: u8) -> Result<Self, AnyError> {
        let world = shipped.world(setup)?;
        Ok(Self {
            checksums: vec![world.last_checksum()],
            world,
            script: shipped.script(setup, slot)?,
            snapshot: RenderSnapshot::default(),
            commands: 0,
            record: Vec::new(),
        })
    }

    /// Runs some of the ticks recorded in `session` again, and goes back into the match after the
    /// last one.
    fn replay(&mut self, session: &mut Lockstep) -> TestResult {
        for _ in 0..REPLAYED_PER_FRAME {
            let Some(mut turn) = session.next_recorded() else {
                let tick = Tick(self.world.current_tick);
                session.rejoin(tick, self.world.last_checksum())?;
                break;
            };
            drop_lost(&mut turn, &self.world);
            self.step(turn.bundle)?;
        }
        Ok(())
    }

    fn step(&mut self, bundle: TickBundle) -> TestResult {
        self.commands += bundle.commands.len();
        self.world.step_into(&bundle, &mut self.snapshot);
        if let Some(diagnostic) = self.world.diagnostics().first() {
            return Err(diagnostic.to_string().into());
        }
        self.checksums.push(self.world.last_checksum());
        self.record.push(bundle);
        Ok(())
    }

    /// Runs one tick and gives the orders that follow from it.
    fn play(&mut self, session: &mut Lockstep, mut turn: Turn) -> Result<u64, AnyError> {
        assert_eq!(turn.bundle.tick.0, self.world.current_tick);
        drop_lost(&mut turn, &self.world);
        self.step(turn.bundle)?;
        let mut orders = Vec::new();
        self.script.decide(&self.world, &mut orders);
        for order in orders {
            session.submit(order)?;
        }
        Ok(self.world.last_checksum())
    }
}

/// One frame of a client: builds the world once the match is agreed or its record is here, runs a
/// record again, and plays what is due.
pub fn frame(
    shipped: &Shipped,
    player: &mut Option<Box<Player>>,
    slot: u8,
    session: &mut Lockstep,
) -> TestResult {
    welcome(session);
    if let Some(setup) = offered(session) {
        let built = Player::new(shipped, &setup, slot)?;
        session.begin(built.world.last_checksum())?;
        *player = Some(Box::new(built));
    }
    let recorded = match session.phase() {
        Phase::Replaying(setup) => Some(setup.clone()),
        _ => None,
    };
    if let Some(setup) = recorded {
        if player.is_none() {
            *player = Some(Box::new(Player::new(shipped, &setup, slot)?));
        }
        if let Some(player) = player {
            player.replay(session)?;
        }
    }
    if let Some(player) = player {
        play_due(session, |session, turn| player.play(session, turn))?;
    }
    Ok(())
}
