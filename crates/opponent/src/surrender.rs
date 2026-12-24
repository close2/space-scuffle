//! When to give the match up.
//!
//! # Responsibility
//! [`Resolve`] says whether the match is clearly lost, by the script's [`SurrenderPlan`]: the start
//! base has no hall, next to no army stands, what the player has and could buy is little, and enemies
//! far stronger than that were seen lately. All of it must have held at every decision for a while.
//!
//! # How it fits
//! `brain` asks once at the end of a decision and gives the command. The other parts play on as if
//! there were no such rule, so a match is the same up to that command.
//!
//! # Invariants
//! - Only the player's own views count: an enemy nobody saw does not make it give up, so after a
//!   trade of bases that left no enemy army the match goes on.
//! - A player that still has, or has begun, a hall at its start never gives up.

use crate::forces::{exceeds, seen_strength};
use crate::ground::Ground;
use crate::script::{is_fighter, SurrenderPlan};
use crate::sight::Sight;
use sim_types::{SimVec2, Supply};

/// Minerals that count as one supply: what the basic units cost.
const PRICE_PER_SUPPLY: u32 = 50;

/// What one decision knows of the player's chances.
#[derive(Debug, Clone, Copy)]
struct Standing {
    /// Whether a hall, finished or not, stands at the start base.
    holds_home: bool,
    /// The fighters that stand.
    army: Supply,
    /// Used supply, workers and units in the making included, and what the bank would buy.
    left: Supply,
    /// The armed enemies in sight.
    enemies: Supply,
}

impl Standing {
    fn of(sight: Sight<'_>, ground: &Ground, home: SimVec2) -> Self {
        let field = ground.field_at(home);
        let holds_home = sight.own().any(|(unit, archetype)| {
            archetype.capabilities.is_resource_dropoff && ground.field_at(unit.position) == field
        });
        let fighters = sight.own().filter(|(_, archetype)| is_fighter(archetype));
        let army = fighters.map(|(_, archetype)| archetype.supply_cost.halves());
        let status = &sight.view.status;
        let bank = Supply::checked_whole(status.minerals / PRICE_PER_SUPPLY);
        Self {
            holds_home,
            army: Supply::from_halves(army.fold(0, u32::saturating_add)),
            left: bank
                .and_then(|bank| bank.checked_add(status.supply_used))
                .unwrap_or(Supply::MAX),
            enemies: seen_strength(sight, &sight.forces.others),
        }
    }
}

/// What the opponent remembers of a match that goes badly.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Resolve {
    /// The strongest enemies seen together within the plan's `memory_ticks`, and when.
    seen: Option<(Supply, u32)>,
    /// The tick since which the match has looked lost at every decision.
    lost_since: Option<u32>,
}

impl Resolve {
    /// Takes in what is in sight now and says whether to give up. `home` is the centre of the start
    /// location, world units.
    pub fn is_broken(
        &mut self,
        sight: Sight<'_>,
        ground: &Ground,
        plan: &SurrenderPlan,
        home: SimVec2,
    ) -> bool {
        let standing = Standing::of(sight, ground, home);
        self.weigh(standing, plan, sight.view.tick.0)
    }

    fn weigh(&mut self, standing: Standing, plan: &SurrenderPlan, now: u32) -> bool {
        let fresh = |tick: u32| now.saturating_sub(tick) <= plan.memory_ticks;
        self.seen = self
            .seen
            .filter(|&(strength, tick)| strength > standing.enemies && fresh(tick))
            .or(Some((standing.enemies, now)));
        let (enemies, _) = self.seen.unwrap_or_default();
        let is_lost = !standing.holds_home
            && standing.army <= plan.army()
            && standing.left <= plan.left()
            && exceeds(enemies, plan.outmatched_percent, standing.left);
        if !is_lost {
            self.lost_since = None;
            return false;
        }
        let since = *self.lost_since.get_or_insert(now);
        now.saturating_sub(since) >= plan.lasting_ticks
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLAN: SurrenderPlan = SurrenderPlan {
        army: 4,
        left: 24,
        outmatched_percent: 200,
        memory_ticks: 3_000,
        lasting_ticks: 500,
    };

    /// Without a hall at home, with 10 supply left and 40 supply of enemies in sight.
    fn beaten() -> Standing {
        Standing {
            holds_home: false,
            army: Supply::whole(4),
            left: Supply::whole(10),
            enemies: Supply::whole(40),
        }
    }

    /// The first tick from 1,000 to 9,000, one decision every ten, on which a player whose
    /// standing at each is `standing` gives up.
    fn gives_up(standing: impl Fn(u32) -> Standing) -> Option<u32> {
        let mut resolve = Resolve::default();
        (1_000..9_000)
            .step_by(10)
            .find(|&now| resolve.weigh(standing(now), &PLAN, now))
    }

    #[test]
    fn a_beaten_player_gives_up_after_the_while() {
        assert_eq!(gives_up(|_| beaten()), Some(1_500));
    }

    #[test]
    fn a_match_that_could_be_won_is_played_on() {
        let home_stands = Standing {
            holds_home: true,
            ..beaten()
        };
        assert_eq!(gives_up(|_| home_stands), None, "a lost first wave");
        let army_stands = Standing {
            army: Supply::from_halves(9),
            ..beaten()
        };
        assert_eq!(gives_up(|_| army_stands), None, "a trade of bases");
        let economy_stands = Standing {
            left: Supply::from_halves(49),
            enemies: Supply::whole(200),
            ..beaten()
        };
        assert_eq!(gives_up(|_| economy_stands), None, "more than `left`");
        let ahead = Standing {
            enemies: Supply::whole(20),
            ..beaten()
        };
        assert_eq!(gives_up(|_| ahead), None, "the enemy is not far stronger");
        let nobody = Standing {
            enemies: Supply::ZERO,
            army: Supply::ZERO,
            left: Supply::ZERO,
            ..beaten()
        };
        assert_eq!(gives_up(|_| nobody), None, "no enemy was seen");
    }

    #[test]
    fn one_better_decision_starts_the_wait_anew() {
        let relieved = |now| Standing {
            holds_home: now == 1_490,
            ..beaten()
        };
        assert_eq!(gives_up(relieved), Some(2_000));
    }

    #[test]
    fn enemies_out_of_sight_are_reckoned_with_for_a_time() {
        let razed_at = |razed: u32| {
            move |now| Standing {
                holds_home: now < razed,
                enemies: Supply::whole(if now == 1_000 { 40 } else { 0 }),
                ..beaten()
            }
        };
        assert_eq!(gives_up(razed_at(3_500)), Some(4_000), "seen just in time");
        assert_eq!(gives_up(razed_at(3_510)), None, "forgotten before the end");
    }
}
