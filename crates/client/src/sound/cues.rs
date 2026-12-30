//! What the interface has to be heard for: the news and answers that are no effect of the battle.
//!
//! # Responsibility
//! [`Cue`] names each sound of the interface and each alert, by the names of
//! `docs/media/missing-audio.md`. Whoever tells the player something counts it in its own [`Cues`]
//! beside the telling: the message feed, the minimap's alerts, the command queue, the control
//! groups. [`super::interface`] looks once a frame at what was counted since, so that none of them
//! knows of sounds, and a client without sound only counts.

/// A sound of the interface, or an alert.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cue {
    /// A button is pressed, by the mouse or by its key.
    Click,
    /// The match menu, or its question, closes.
    MenuBack,
    /// An order is refused.
    Refusal,
    /// A move order, or another that sends somewhere without attacking, is given.
    OrderMove,
    /// An attack order is given.
    OrderAttack,
    /// A control group is set or joined.
    Group,
    /// A building site is chosen.
    Place,
    /// The player's own ping on the minimap.
    Ping,
    /// A unit is under attack.
    UnitAttack,
    /// A structure is under attack.
    BaseAttack,
    /// An order is refused for want of supply.
    Supply,
    /// A structure is finished.
    Complete,
    /// Research is finished.
    Research,
    /// A unit is ready.
    UnitReady,
    /// A structure lost power, a planned one was dropped, or a unit cannot reach its task.
    Trouble,
    /// The resources a unit gathered have run out.
    Depleted,
    /// The match stands still: the line to the other player is cut, or somebody paused.
    PlayerAway,
    /// It goes on, or will after a countdown.
    PlayerBack,
    /// A second of that countdown.
    Countdown,
    /// A match begins.
    MatchStart,
    /// The viewer has won.
    Victory,
    /// The viewer has lost.
    Defeat,
    /// Nobody has won.
    Draw,
}

/// How many cues there are.
pub const CUES: usize = Cue::ALL.len();

impl Cue {
    /// Every cue, in the order of the enum.
    pub const ALL: [Self; 23] = [
        Self::Click,
        Self::MenuBack,
        Self::Refusal,
        Self::OrderMove,
        Self::OrderAttack,
        Self::Group,
        Self::Place,
        Self::Ping,
        Self::UnitAttack,
        Self::BaseAttack,
        Self::Supply,
        Self::Complete,
        Self::Research,
        Self::UnitReady,
        Self::Trouble,
        Self::Depleted,
        Self::PlayerAway,
        Self::PlayerBack,
        Self::Countdown,
        Self::MatchStart,
        Self::Victory,
        Self::Defeat,
        Self::Draw,
    ];

    /// The name of its sound in `sounds.ron`.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Click => "ui_click",
            Self::MenuBack => "ui_back",
            Self::Refusal => "ui_refusal",
            Self::OrderMove => "ui_order_move",
            Self::OrderAttack => "ui_order_attack",
            Self::Group => "ui_group",
            Self::Place => "ui_place",
            Self::Ping => "ui_ping",
            Self::UnitAttack => "alert_unit_attack",
            Self::BaseAttack => "alert_base_attack",
            Self::Supply => "alert_supply",
            Self::Complete => "alert_complete",
            Self::Research => "alert_research",
            Self::UnitReady => "alert_unit_ready",
            Self::Trouble => "alert_trouble",
            Self::Depleted => "alert_depleted",
            Self::PlayerAway => "alert_player_away",
            Self::PlayerBack => "alert_player_back",
            Self::Countdown => "alert_countdown",
            Self::MatchStart => "match_start",
            Self::Victory => "match_victory",
            Self::Defeat => "match_defeat",
            Self::Draw => "match_draw",
        }
    }

    /// Whether it is news, which nobody wants to hear twice within seconds, and not the answer to
    /// something the player did or a clock.
    #[must_use]
    pub const fn is_news(self) -> bool {
        match self {
            Self::Click
            | Self::MenuBack
            | Self::Refusal
            | Self::OrderMove
            | Self::OrderAttack
            | Self::Group
            | Self::Place
            | Self::Ping
            | Self::Countdown => false,
            Self::UnitAttack
            | Self::BaseAttack
            | Self::Supply
            | Self::Complete
            | Self::Research
            | Self::UnitReady
            | Self::Trouble
            | Self::Depleted
            | Self::PlayerAway
            | Self::PlayerBack
            | Self::MatchStart
            | Self::Victory
            | Self::Defeat
            | Self::Draw => true,
        }
    }
}

/// How often each cue was given. It only grows, so that a reader who keeps a copy knows what is new.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Cues([u32; CUES]);

impl Cues {
    /// Counts `cue`.
    pub fn give(&mut self, cue: Cue) {
        let count = &mut self.0[cue as usize];
        *count = count.wrapping_add(1);
    }

    /// Whether `cue` was given since `self` was a copy of `current`.
    #[must_use]
    pub const fn lacks(&self, current: &Self, cue: Cue) -> bool {
        self.0[cue as usize] != current.0[cue as usize]
    }

    /// The cues given since `self` was a copy of `current`, each once however often it was given, and
    /// takes them as known.
    pub fn catch_up(&mut self, current: &Self) -> impl Iterator<Item = Cue> {
        let before = std::mem::replace(self, *current);
        let current = *current;
        let new = move |cue: &Cue| before.lacks(&current, *cue);
        Cue::ALL.into_iter().filter(new)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_cue_has_its_own_place_and_what_is_new_is_told_once() {
        for (place, cue) in Cue::ALL.into_iter().enumerate() {
            assert_eq!(cue as usize, place, "{cue:?}");
        }
        let (mut given, mut seen) = (Cues::default(), Cues::default());
        given.give(Cue::Defeat);
        given.give(Cue::Trouble);
        given.give(Cue::Trouble);
        let new: Vec<_> = seen.catch_up(&given).collect();
        assert_eq!(new, [Cue::Trouble, Cue::Defeat]);
        assert_eq!(seen.catch_up(&given).count(), 0);
    }
}
