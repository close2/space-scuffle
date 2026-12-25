//! The opponent itself: one player's decisions, tick by tick.
//!
//! # Responsibility
//! [`Opponent`] holds everything a computer-controlled player remembers and turns what it sees
//! into `PlayerCommand`s.
//!
//! # How it fits
//! Whoever steps the world calls [`Opponent::decide`] before every tick and puts the commands
//! into that tick's bundle, beside those of the other players. Order of a decision: trouble at
//! home and the workers that fight it, supply and workers, then the script's goals, then the army's
//! training, then who gathers, then the energy spent on production, then the army's abilities and
//! its movement, and at the end whether to give up.
//!
//! # Invariants
//! - The same worlds, script and seed give the same commands. The world is only read, through
//!   `Sight`.
//! - Between decisions, and once the match is over for this player, nothing is read or ordered.

use crate::alarm::Alarm;
use crate::army::{self, Army};
use crate::building::Building;
use crate::casting::Casting;
use crate::economy;
use crate::ground::Ground;
use crate::militia::Militia;
use crate::quicken::Quicken;
use crate::script::Strategy;
use crate::sight::{Sight, SightBuffers};
use crate::surrender::Resolve;
use crate::turn::Turn;
use rand::SeedableRng;
use rand_chacha::ChaCha8Rng;
use sim_core::SimWorld;
use sim_types::{PlayerCommand, PlayerId, SimVec2, UnitOrder};

/// Keeps the opponent's draws apart from the simulation's, which starts from the same seed.
const SEED_DOMAIN: u64 = 0x6f70_706f_6e65_6e74;

/// A computer-controlled player in one match.
#[derive(Debug, Clone)]
pub struct Opponent {
    player: PlayerId,
    /// The centre of its start location, world units.
    home: SimVec2,
    strategy: Strategy,
    rng: ChaCha8Rng,
    ground: Ground,
    building: Building,
    alarm: Alarm,
    militia: Militia,
    army: Army,
    casting: Casting,
    quicken: Quicken,
    /// Whether the extractor crews mine minerals because the bank holds enough gas.
    gas_rests: bool,
    resolve: Resolve,
    sight: SightBuffers,
}

impl Opponent {
    /// `player` at the start of a match seeded with `seed`, playing `strategy`.
    ///
    /// `home` is the centre of its start location and `starts` those of the other players, world
    /// units.
    #[must_use]
    pub fn new(
        player: PlayerId,
        strategy: Strategy,
        home: SimVec2,
        starts: Vec<SimVec2>,
        seed: u64,
    ) -> Self {
        let mut rng =
            ChaCha8Rng::seed_from_u64(seed ^ SEED_DOMAIN.rotate_left(u32::from(player.0)));
        let army = Army::new(&strategy, home, starts.clone(), &mut rng);
        Self {
            player,
            home,
            strategy,
            rng,
            ground: Ground::default(),
            building: Building::new(home, starts),
            alarm: Alarm::default(),
            militia: Militia::default(),
            army,
            casting: Casting::default(),
            quicken: Quicken::default(),
            gas_rests: false,
            resolve: Resolve::default(),
            sight: SightBuffers::default(),
        }
    }

    /// The player this opponent plays.
    #[must_use]
    pub fn player(&self) -> PlayerId {
        self.player
    }

    /// The attack waves sent so far.
    #[must_use]
    pub fn waves(&self) -> u32 {
        self.army.waves()
    }

    /// Appends this player's commands for the tick `world` is about to run.
    ///
    /// Orders nothing on ticks between two decisions (the script's `decision_ticks`), after the
    /// match has ended and after this player's defeat.
    pub fn decide(&mut self, world: &SimWorld, commands: &mut Vec<PlayerCommand>) {
        let turn_tick = world.current_tick.wrapping_add(u32::from(self.player.0));
        if !turn_tick.is_multiple_of(self.strategy.decision_ticks)
            || world.match_state.result.is_over()
            || world.match_state.is_defeated(self.player)
        {
            return;
        }
        let sight = Sight::open(world, self.player, self.home, &mut self.sight);
        let mut turn = Turn::new(sight, self.player, commands);
        self.ground.survey(turn.sight);
        self.alarm.look(turn.sight, &self.strategy);
        let released = self.militia.muster(&mut turn, &self.strategy, &self.alarm);
        self.building
            .review(&mut turn, &self.ground, &self.strategy);
        economy::run(
            &mut turn,
            &self.strategy,
            &mut self.building,
            self.militia.is_out(),
        );
        let pressed = self.army.is_pressed() || self.militia.is_out();
        self.building
            .pursue(&mut turn, &self.strategy, &self.ground, pressed);
        army::train(&mut turn, &self.strategy);
        let last_stand = army::is_last_stand(&turn);
        if !last_stand {
            economy::assign_workers(&mut turn, &self.strategy, &released, &mut self.gas_rests);
        }
        if self.strategy.quickens {
            self.quicken.run(&mut turn);
        }
        let army = &self.army;
        self.casting
            .run(&mut turn, &self.strategy, |unit| army.is_out(unit));
        self.army.command(
            &mut turn,
            &self.strategy,
            &self.ground,
            self.alarm.threats(),
            last_stand,
            &mut self.rng,
        );
        // Last, since nothing is admitted after it.
        let plan = self.strategy.surrender.as_ref();
        if plan.is_some_and(|plan| {
            self.resolve
                .is_broken(turn.sight, &self.ground, plan, self.home)
        }) {
            commands.push(PlayerCommand {
                player_id: self.player,
                entities: Vec::new(),
                order: UnitOrder::Surrender,
                queue: false,
            });
        }
    }
}
