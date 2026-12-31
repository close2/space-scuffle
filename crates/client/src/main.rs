//! Space Scuffle client application entry point.
//!
//! # Architectural Charter
//! Provides the command-line entrypoint for the Bevy 3D renderer and Bubble Visual Lab.
//! Supports flags for interactive visual inspection, the playable skirmish, the live
//! deterministic battle sandbox, swarm stress testing, and headless CI verification.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::Duration;

use bevy::app::AppExit;
use clap::Parser;
use client::bubble_look::BubbleLook;
use client::graphics_start::{self, NO_GRAPHICS_EXIT_CODE};
use client::log_file::LogFile;
use client::media_budget::BudgetSelection;
use client::net_match::trial::NetTrial;
use client::runtime_battle::{DEFAULT_BATTLE_SCENARIO, SKIRMISH_SCENARIO};
use client::skirmish::network::ticket::TicketFolder;
use client::skirmish::settings::{PlayerStart, SettingsFile};
use client::unit_haze::UnitHaze;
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

    /// Print what a network match compares with the other computer, and exit: two computers that
    /// print the same lines can play each other.
    #[arg(long, default_value_t = false)]
    pub content_identity: bool,

    /// Open the graphics card as the game would, say on the standard output how that went, and exit. The
    /// game starts itself with this before it opens its window (`graphics_start`).
    #[arg(long, default_value_t = false, hide = true)]
    pub probe_graphics: bool,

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

    /// Flipbook texture budget: a preset of `catalog/media_budget.ron` (e.g. `2gib`). Without
    /// it the graphics card's memory decides where the system tells it, else the file's default.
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
    /// Without this flag it is the look last chosen there, at first `solid`.
    #[arg(long)]
    pub bubble_look: Option<BubbleLook>,

    /// The haze moving units leave behind them: `off`, `dust` or `coloured`. The match menu switches it
    /// during a match. Without this flag it is what was last chosen there, at first `off`.
    #[arg(long)]
    pub unit_haze: Option<UnitHaze>,

    /// What a match over a network is tried out with.
    #[command(flatten)]
    pub network: NetArgs,
}

/// Flags for trying a match over a network out on one machine.
#[derive(clap::Args, Debug)]
#[command(next_help_heading = "Trying a network match out")]
pub struct NetArgs {
    /// Host on this address and port only (e.g. `127.0.0.1:7250` or `[::1]:7250`), whatever port is
    /// typed. `[::]:7250` is every address of this computer, IPv4 and IPv6.
    #[arg(long)]
    pub net_host_address: Option<SocketAddr>,

    /// Hold every datagram sent back for this many milliseconds.
    #[arg(long, default_value_t = 0, value_parser = clap::value_parser!(u16).range(..=2000))]
    pub net_delay_ms: u16,

    /// Lose this many datagrams of a hundred sent.
    #[arg(long, default_value_t = 0, value_parser = clap::value_parser!(u8).range(..=100))]
    pub net_loss: u8,

    /// Record every match in this directory when it ends, for the example `replay_log`.
    #[arg(long)]
    pub net_record: Option<PathBuf>,
}

impl NetArgs {
    fn trial(self) -> NetTrial {
        NetTrial {
            host_address: self.net_host_address,
            delay: Duration::from_millis(self.net_delay_ms.into()),
            loss: self.net_loss,
            record_to: self.net_record,
        }
    }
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

    /// Whether this run remembers what the player types and chooses: one a person plays does, one
    /// that ends by itself, as captures and automatic checks do, does not.
    fn is_played(&self) -> bool {
        let played = matches!(
            self.mode(),
            ClientMode::SkirmishSetup | ClientMode::Skirmish
        );
        played && self.max_frames.is_none() && self.screenshot_out.is_none()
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

/// Prints [`client::content_identity::report`] of the assets the game would play with.
fn print_content_identity() -> AppExit {
    let report = client::try_resolve_assets_dir()
        .map_err(|error| error.to_string())
        .and_then(|assets| {
            client::content_identity::report(&assets).map_err(|error| error.to_string())
        });
    match report {
        Ok(report) => {
            println!("{report}");
            AppExit::Success
        }
        Err(error) => {
            eprintln!("{error}");
            AppExit::error()
        }
    }
}

/// The player's settings file, or `None` with a line on the error output when there is no place
/// for one.
fn settings_file() -> Option<SettingsFile> {
    SettingsFile::of_player()
        .inspect_err(|error| eprintln!("Nothing will be remembered for the next start: {error}"))
        .ok()
}

/// The player's folder for tickets back into a match, or `None` with a line on the error output when
/// there is no place for one.
fn ticket_folder() -> Option<TicketFolder> {
    let folder = TicketFolder::of_player();
    if folder.is_none() {
        eprintln!("A match over a network cannot be entered again after a crash: this system names no folder for the user's data");
    }
    folder
}

/// The file for the log of this start, or `None` with a line on the error output when it cannot be made.
/// It has every panic from now on.
fn log_file() -> Option<LogFile> {
    let log = LogFile::of_player()
        .inspect_err(|error| eprintln!("The log is not kept in a file: {error}"))
        .ok()?;
    log.note_panics();
    Some(log)
}

fn main() -> AppExit {
    let args = CliArgs::parse();
    if args.content_identity {
        return print_content_identity();
    }
    if args.probe_graphics {
        return if graphics_start::probe() {
            AppExit::Success
        } else {
            AppExit::error()
        };
    }
    // The test harness plays too, and leaves nothing behind.
    let is_person = args.is_played() && std::env::var_os("SPACE_SCUFFLE_VIRTUAL_GPU").is_none();
    let log = is_person.then(log_file).flatten();
    let exit = play(args, is_person, log.clone());
    if let Some(log) = log {
        log.say(&format!("The game has ended: {exit:?}"));
        log.flush();
    }
    exit
}

/// Runs the game until it is closed. `is_person` says whether somebody sits before it.
fn play(args: CliArgs, is_person: bool, log: Option<LogFile>) -> AppExit {
    let graphics = match graphics_start::for_player(args.is_played()) {
        Ok(graphics) => graphics,
        Err(error) => {
            eprintln!("{error}");
            if let Some(log) = log {
                log.say(&error.to_string());
            }
            return AppExit::from_code(NO_GRAPHICS_EXIT_CODE);
        }
    };
    let mode = args.mode();
    let scenario = args.scenario_path();
    let media_budget = args.media_budget();
    let start = PlayerStart {
        look: args.bubble_look,
        haze: args.unit_haze,
        file: args.is_played().then(settings_file).flatten(),
        tickets: args.is_played().then(ticket_folder).flatten(),
        sound: is_person,
        graphics,
        log,
    };
    run_app_with_media_budget(
        mode,
        args.max_frames,
        &scenario,
        args.screenshot_out,
        &media_budget,
        args.network.trial(),
        start,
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
    fn the_bubble_look_is_left_open_unless_one_is_named() -> TestResult {
        assert_eq!(parse(&[])?.bubble_look, None);
        for look in BubbleLook::ALL {
            let args = parse(&["--bubble-look", look.name()])?;
            assert_eq!(args.bubble_look, Some(look));
        }
        assert!(parse(&["--bubble-look", "wood"]).is_err());
        Ok(())
    }

    #[test]
    fn the_haze_is_left_open_unless_one_is_named() -> TestResult {
        assert_eq!(parse(&[])?.unit_haze, None);
        for haze in UnitHaze::ALL {
            let args = parse(&["--unit-haze", haze.name()])?;
            assert_eq!(args.unit_haze, Some(haze));
        }
        assert!(parse(&["--unit-haze", "pink"]).is_err());
        Ok(())
    }

    #[test]
    fn only_a_run_a_person_plays_remembers_anything() -> TestResult {
        for flags in [
            &["--play"][..],
            &["--skirmish"],
            &["--play", "--net-loss", "5"],
        ] {
            assert!(parse(flags)?.is_played(), "{flags:?}");
        }
        for flags in [
            &[][..],
            &["--battle"],
            &["--swarm"],
            &["--play", "--headless-check"],
            &["--play", "--max-frames", "60"],
            &[
                "--skirmish",
                "--max-frames",
                "60",
                "--screenshot-out",
                "a.png",
            ],
        ] {
            assert!(!parse(flags)?.is_played(), "{flags:?}");
        }
        Ok(())
    }

    #[test]
    fn headless_check_outranks_skirmish() -> TestResult {
        let args = parse(&["--skirmish", "--headless-check"])?;
        assert_eq!(args.mode(), ClientMode::HeadlessCheck);
        Ok(())
    }
}
