//! Runs the record of a match again and says where its checksum differs from the recorded one.
//!
//! # Responsibility
//! The command line of [`client::command_replay`]:
//! `cargo run -p client --example replay_log -- <file.sslog> [assets directory]`.
//! It ends with 0 when every checksum matches, 1 when one differs and 2 when the file or the
//! assets cannot be used.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use client::command_log::MatchRecord;
use client::command_replay::{replay, Outcome, Replay};

fn main() -> ExitCode {
    let mut arguments = std::env::args_os().skip(1).map(PathBuf::from);
    let (Some(file), assets, None) = (arguments.next(), arguments.next(), arguments.next()) else {
        eprintln!("usage: replay_log <file.sslog> [assets directory]");
        return ExitCode::from(2);
    };
    match run(&file, assets) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::from(2)
        }
    }
}

/// Reports on the record in `file`; `true` when the run equals it.
fn run(file: &Path, assets: Option<PathBuf>) -> Result<bool, Box<dyn std::error::Error>> {
    let record = MatchRecord::read(file)?;
    let assets = match assets {
        Some(path) => path,
        None => client::try_resolve_assets_dir()?,
    };
    let header = &record.header;
    let setup = &header.setup;
    println!(
        "{} on {}, seed {}: {} and {}; written by slot {} of build {}; {} ticks",
        file.display(),
        setup.map,
        setup.seed,
        setup.host.name,
        setup.guest.name,
        header.local.id().0,
        header.build,
        record.ticks.len(),
    );
    if let Some(desync) = record.desync {
        println!(
            "the two games parted at tick {}: {:016x} on the recording machine, {:016x} on the other",
            desync.tick.0, desync.ours, desync.theirs
        );
    }
    let Replay { outcome, notes } = replay(&record, &assets)?;
    for note in notes {
        println!("note: {note}");
    }
    Ok(match outcome {
        Outcome::Matches { ticks } => {
            println!("this run matches the record at every tick up to {ticks}");
            true
        }
        Outcome::Differs {
            tick,
            recorded,
            replayed,
        } => {
            println!(
                "this run differs at tick {}: {replayed:016x}, recorded {recorded:016x}",
                tick.0
            );
            if record
                .desync
                .is_some_and(|desync| desync.tick == tick && desync.theirs == replayed)
            {
                println!("this run agrees with the other machine");
            }
            false
        }
    })
}
