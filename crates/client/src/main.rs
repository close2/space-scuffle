//! Space Scuffle client application entry point.
//!
//! # Architectural Charter
//! Provides the command-line entrypoint for the Bevy 3D renderer and Bubble Visual Lab.
//! Supports flags for interactive visual inspection, the playable skirmish, the live
//! deterministic battle sandbox, swarm stress testing, and headless CI verification.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

use std::path::PathBuf;

use clap::Parser;
use client::bubble_look::BubbleLook;
use client::media_budget::BudgetSelection;
use client::runtime_battle::{DEFAULT_BATTLE_SCENARIO, SKIRMISH_SCENARIO};
use client::{run_app_with_media_budget, ClientMode};

/// Command-line arguments configuring the client launch mode.
#[derive(Parser, Debug)]
#[command(name = "client")]
#[command(about = "Space Scuffle Bevy 3D Client & Bubble Visual Lab")]
#[command(version)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each flag is an independent user-facing toggle"
)]
pub struct CliArgs {
    /// Boot into the Interactive Bubble & Dome Visual Lab inspector (default).
    #[arg(long, default_value_t = false)]
    pub lab: bool,

    /// Boot into the developer sandbox: a live 2-army `sim_core` battle with the full inspector.
    #[arg(long, default_value_t = false)]
    pub battle: bool,

    /// Open the skirmish setup screen: pick the factions and the map, then play. Takes precedence
    /// over `--skirmish` and `--battle`.
    #[arg(long, default_value_t = false, conflicts_with = "scenario")]
    pub play: bool,

    /// Play the skirmish scenario as one side, without the setup screen. Takes precedence over `--battle`.
    #[arg(long, default_value_t = false)]
    pub skirmish: bool,

    /// Boot into the 200-bubble swarm readability stress test.
    #[arg(long, default_value_t = false)]
    pub swarm: bool,

    /// Run 60 frames in headless CI mode and exit cleanly with code 0.
    #[arg(long, default_value_t = false)]
    pub headless_check: bool,

    /// Exit cleanly after executing the specified number of rendered frames (for GPU CI and automated verification).
    #[arg(long)]
    pub max_frames: Option<u64>,

    /// Declarative battle scenario, relative to the selected assets root.
    /// Defaults to the skirmish under `--skirmish` and to the default battle otherwise.
    #[arg(long)]
    pub scenario: Option<PathBuf>,

    /// Optional output file path for capturing a full-resolution PNG screenshot on `max_frames`.
    #[arg(long)]
    pub screenshot_out: Option<PathBuf>,

    /// Flipbook texture budget: a preset of `catalog/media_budget.ron` (e.g. `2gib`).
    #[arg(long)]
    pub media_budget: Option<String>,

    /// Flipbook texture budget in MiB, instead of a preset.
    #[arg(long)]
    pub media_budget_mib: Option<u32>,

    /// Forces a tier of `catalog/media_budget.ron`'s ladder for every session.
    #[arg(long)]
    pub media_tier: Option<String>,

    /// How the bubbles look: `video`, or a still picture in `clear` glass, in `tinted` glass or on
    /// a `solid` token, or 3D `models` for the units that have one. The match menu switches it during a match.
    #[arg(long, default_value = "video")]
    pub bubble_look: BubbleLook,
}

impl CliArgs {
    /// The launch mode these flags select. `--headless-check` outranks every other flag.
    fn mode(&self) -> ClientMode {
        if self.headless_check {
            ClientMode::HeadlessCheck
        } else if self.play {
            ClientMode::SkirmishSetup
        } else if self.skirmish {
            ClientMode::Skirmish
        } else if self.battle {
            ClientMode::LiveBattle
        } else if self.swarm {
            ClientMode::SwarmStressTest
        } else {
            ClientMode::VisualLab
        }
    }

    /// The flipbook texture budget these flags select; names are checked against the data file
    /// at startup.
    fn media_budget(&self) -> BudgetSelection {
        BudgetSelection {
            preset: self.media_budget.clone(),
            mib: self.media_budget_mib,
            tier: self.media_tier.clone(),
        }
    }

    /// The scenario to load, relative to the assets root. An explicit `--scenario` always wins.
    fn scenario_path(&self) -> PathBuf {
        self.scenario.clone().unwrap_or_else(|| {
            PathBuf::from(if self.skirmish {
                SKIRMISH_SCENARIO
            } else {
                DEFAULT_BATTLE_SCENARIO
            })
        })
    }
}

fn main() -> bevy::app::AppExit {
    let args = CliArgs::parse();
    let mode = args.mode();
    let scenario = args.scenario_path();
    let media_budget = args.media_budget();
    run_app_with_media_budget(
        mode,
        args.max_frames,
        &scenario,
        args.screenshot_out,
        &media_budget,
        args.bubble_look,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    type TestResult = Result<(), clap::Error>;

    fn parse(flags: &[&str]) -> Result<CliArgs, clap::Error> {
        CliArgs::try_parse_from(std::iter::once(&"client").chain(flags))
    }

    #[test]
    fn skirmish_selects_its_mode_and_scenario() -> TestResult {
        let args = parse(&["--skirmish"])?;
        assert_eq!(args.mode(), ClientMode::Skirmish);
        assert_eq!(args.scenario_path(), PathBuf::from(SKIRMISH_SCENARIO));
        Ok(())
    }

    #[test]
    fn skirmish_takes_precedence_over_battle() -> TestResult {
        let args = parse(&["--battle", "--skirmish"])?;
        assert_eq!(args.mode(), ClientMode::Skirmish);
        assert_eq!(args.scenario_path(), PathBuf::from(SKIRMISH_SCENARIO));
        Ok(())
    }

    #[test]
    fn play_opens_the_setup_screen_and_takes_no_scenario() -> TestResult {
        for flags in [&["--play"][..], &["--play", "--skirmish"]] {
            assert_eq!(parse(flags)?.mode(), ClientMode::SkirmishSetup);
        }
        assert!(parse(&["--play", "--scenario", "scenarios/chosen.ron"]).is_err());
        Ok(())
    }

    #[test]
    fn battle_keeps_the_default_scenario() -> TestResult {
        let args = parse(&["--battle"])?;
        assert_eq!(args.mode(), ClientMode::LiveBattle);
        assert_eq!(args.scenario_path(), PathBuf::from(DEFAULT_BATTLE_SCENARIO));
        Ok(())
    }

    #[test]
    fn an_explicit_scenario_wins_in_either_mode() -> TestResult {
        let chosen = "scenarios/chosen.ron";
        for flags in [
            ["--skirmish", "--scenario", chosen],
            ["--battle", "--scenario", chosen],
        ] {
            assert_eq!(parse(&flags)?.scenario_path(), PathBuf::from(chosen));
        }
        Ok(())
    }

    #[test]
    fn the_media_flags_select_a_budget_and_a_tier() -> TestResult {
        assert_eq!(parse(&[])?.media_budget(), BudgetSelection::default());
        let args = parse(&["--media-budget", "2gib", "--media-tier", "half"])?;
        assert_eq!(
            args.media_budget(),
            BudgetSelection {
                preset: Some("2gib".into()),
                mib: None,
                tier: Some("half".into()),
            }
        );
        assert_eq!(
            parse(&["--media-budget-mib", "1536"])?.media_budget().mib,
            Some(1536)
        );
        assert!(parse(&["--media-budget-mib", "lots"]).is_err());
        Ok(())
    }

    #[test]
    fn the_bubble_look_is_the_videos_unless_one_is_named() -> TestResult {
        assert_eq!(parse(&[])?.bubble_look, BubbleLook::Video);
        for look in BubbleLook::ALL {
            assert_eq!(parse(&["--bubble-look", look.name()])?.bubble_look, look);
        }
        assert!(parse(&["--bubble-look", "wood"]).is_err());
        Ok(())
    }

    #[test]
    fn headless_check_outranks_skirmish() -> TestResult {
        let args = parse(&["--skirmish", "--headless-check"])?;
        assert_eq!(args.mode(), ClientMode::HeadlessCheck);
        Ok(())
    }
}
