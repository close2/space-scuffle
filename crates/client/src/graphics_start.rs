//! Which graphics system the game starts on, found out before a window opens.
//!
//! Vulkan comes first on Windows. A Vulkan driver can be installed and still fail to open the graphics
//! card, or crash while it does, on a computer where Direct3D 12 works. A crash cannot be caught in the process it
//! happens in, so [`for_player`] starts the program a second time with `--probe-graphics` ([`probe`]):
//! that one opens the card just as the game will, clears one small picture and ends. If it does
//! not get that far, a second one tries Direct3D 12 alone, and the game follows what worked.
//!
//! Only Windows has two systems the game runs on, so only a person's game on Windows asks
//! ([`Asking::is_needed`]); a `WGPU_BACKEND` set by hand always wins.

use std::fmt;
use std::io::Read;
use std::process::{Command, ExitStatus, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use bevy::prelude::*;
use bevy::render::renderer::{initialize_renderer, RenderAdapterInfo};
use bevy::render::settings::{Backends, MemoryHints, WgpuSettings};
use bevy::tasks::block_on;

/// The variable that names a graphics system by hand; the renderer reads it itself.
const BY_HAND: &str = "WGPU_BACKEND";

/// The program's exit code after it has told the player that no graphics system works. `play.bat`
/// then adds no words of its own.
pub const NO_GRAPHICS_EXIT_CODE: u8 = 3;

/// How long one trial may take. A driver that needs longer is taken for one that hangs.
const PATIENCE: Duration = Duration::from_secs(10);

/// How often a running trial is looked at.
const LOOK_EVERY: Duration = Duration::from_millis(5);

// What a trial says on its standard output, one line each: the card before it is opened, then either of these.
const CARD: &str = "card ";
const FAULT: &str = "fault ";
const OPENED: &str = "opened";

/// The graphics systems a start may use.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Systems {
    /// Every one there is, or what `WGPU_BACKEND` names.
    #[default]
    All,
    /// Direct3D 12 alone, after a trial with all of them failed.
    Direct3D12,
}

/// The renderer's settings for a start on `systems`. The game and the trial both use them, so the
/// trial asks the driver for the same features and limits.
///
// PERFORMANCE RATIONALE:
// Why: by default the renderer rounds every texture below 32 MiB up to a power of two and takes
//   memory for uploads in blocks of 128 and 256 MiB, which it keeps. A match of two factions so held
//   0.4 GiB of graphics memory and 0.2 GiB of main memory in which nothing lay.
// What: textures of 8 MiB and more get exactly their size, and blocks are 8 to 64 MiB.
// Trade-off: a few dozen more allocations while a match loads; none while it is played.
#[must_use]
pub fn renderer_settings(systems: Systems) -> WgpuSettings {
    let usual = WgpuSettings::default();
    WgpuSettings {
        backends: match systems {
            Systems::All => usual.backends,
            Systems::Direct3D12 => Some(Backends::DX12),
        },
        memory_hints: MemoryHints::MemoryUsage,
        ..usual
    }
}

/// How a trial ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ending {
    /// The card was opened and drew.
    Opened,
    /// The driver or the renderer refused, in the words given.
    Failed(String),
    /// The process died without a word; the text names its exit status.
    Crashed(String),
    /// It was still at it after this time, and was ended.
    Hung(Duration),
    /// The trial could not be made at all, which says nothing about the driver.
    Unknown(String),
}

impl fmt::Display for Ending {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Opened => write!(f, "the graphics card was opened"),
            Self::Failed(why) => write!(f, "opening the graphics card failed: {why}"),
            Self::Crashed(status) => {
                write!(
                    f,
                    "the driver crashed while opening the graphics card ({status})"
                )
            }
            Self::Hung(after) => write!(
                f,
                "opening the graphics card did not end within {} s",
                after.as_secs()
            ),
            Self::Unknown(why) => write!(f, "the trial could not be made: {why}"),
        }
    }
}

/// What came of one trial.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Trial {
    /// The card and the graphics system it was to be opened with, if the trial got as far as finding one.
    pub card: Option<String>,
    /// How it ended.
    pub ending: Ending,
}

/// The graphics systems this start uses, and why not all of them.
#[derive(Resource, Debug, Clone, Default, PartialEq, Eq)]
pub struct GraphicsStart {
    /// What the renderer may choose from.
    pub systems: Systems,
    /// The failed trial for which Vulkan was left out.
    pub left_out: Option<Trial>,
    /// What the trials added to the start; `None` if there were none.
    pub asked_for: Option<Duration>,
}

/// No graphics system works. Its text is for the player.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error(
    "\nSpace Scuffle cannot start: this computer's graphics driver does not work with it.\n\
     Graphics card: {card}\n\n\
     What to do: update the graphics driver. Get it from the website of the card's maker (NVIDIA, AMD\n\
     or Intel) or through Windows Update, restart the computer and start the game again.\n\n\
     If that does not help, send us a picture of this window. What was tried:\n\
     - all graphics systems: {all}\n\
     - Direct3D 12 alone: {direct3d12}\n"
)]
pub struct NoGraphics {
    card: String,
    all: Ending,
    direct3d12: Ending,
}

/// What decides whether a start makes a trial.
#[derive(Debug, Clone, Copy)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "four independent facts about a start"
)]
pub struct Asking {
    /// The system has a second graphics system to go to.
    pub windows: bool,
    /// A person plays: no capture, no automatic check.
    pub played: bool,
    /// The test harness runs the game.
    pub under_test: bool,
    /// `WGPU_BACKEND` is set.
    pub by_hand: bool,
}

impl Asking {
    /// Whether the start makes a trial first.
    #[must_use]
    pub fn is_needed(self) -> bool {
        self.windows && self.played && !self.under_test && !self.by_hand
    }
}

/// The graphics systems for this start; `played` says whether a person plays. Takes as long as the
/// trials do.
///
/// # Errors
/// [`NoGraphics`] if neither all systems nor Direct3D 12 alone can open the card.
pub fn for_player(played: bool) -> Result<GraphicsStart, NoGraphics> {
    let asking = Asking {
        windows: cfg!(windows),
        played,
        under_test: std::env::var_os("SPACE_SCUFFLE_VIRTUAL_GPU").is_some(),
        by_hand: std::env::var_os(BY_HAND).is_some(),
    };
    if !asking.is_needed() {
        return Ok(GraphicsStart::default());
    }
    let start = Instant::now();
    let mut chosen = choose(|systems| match std::env::current_exe() {
        Ok(program) => {
            let mut command = Command::new(program);
            command.arg("--probe-graphics");
            if systems == Systems::Direct3D12 {
                command.env(BY_HAND, "dx12");
            }
            run_trial(command, PATIENCE)
        }
        Err(error) => Trial {
            card: None,
            ending: Ending::Unknown(error.to_string()),
        },
    })?;
    chosen.asked_for = Some(start.elapsed());
    Ok(chosen)
}

/// Chooses the graphics systems by what `trial` says of them.
///
/// Only a failure or a crash with Direct3D 12 too ends the start. A trial that hung may have been
/// a slow computer, and one that could not be made says nothing, so then the game tries for itself.
///
/// # Errors
/// [`NoGraphics`] if neither way opens the card.
pub fn choose(mut trial: impl FnMut(Systems) -> Trial) -> Result<GraphicsStart, NoGraphics> {
    let all = trial(Systems::All);
    if matches!(all.ending, Ending::Opened | Ending::Unknown(_)) {
        return Ok(GraphicsStart::default());
    }
    let second = trial(Systems::Direct3D12);
    if matches!(second.ending, Ending::Failed(_) | Ending::Crashed(_)) {
        return Err(NoGraphics {
            card: second
                .card
                .or(all.card)
                .unwrap_or_else(|| "none was found".to_owned()),
            all: all.ending,
            direct3d12: second.ending,
        });
    }
    Ok(GraphicsStart {
        systems: Systems::Direct3D12,
        left_out: Some(all),
        asked_for: None,
    })
}

/// Runs `command`, which is to behave as [`probe`] does, for at most `patience`.
fn run_trial(mut command: Command, patience: Duration) -> Trial {
    let unknown = |error: std::io::Error| Trial {
        card: None,
        ending: Ending::Unknown(error.to_string()),
    };
    let mut child = match command.stdin(Stdio::null()).stdout(Stdio::piped()).spawn() {
        Ok(child) => child,
        Err(error) => return unknown(error),
    };
    // Read beside the waiting: a driver that writes a lot must not block on a full pipe.
    let (send, said) = mpsc::channel();
    if let Some(mut output) = child.stdout.take() {
        std::thread::spawn(move || {
            let mut bytes = Vec::new();
            // What was read before an error still counts, and nobody may be waiting any more.
            drop(output.read_to_end(&mut bytes));
            drop(send.send(bytes));
        });
    }
    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if start.elapsed() < patience => std::thread::sleep(LOOK_EVERY),
            Ok(None) => {
                // It may have ended just now; then there is nothing to kill.
                drop(child.kill());
                drop(child.wait());
                break None;
            }
            Err(error) => return unknown(error),
        }
    };
    let said = said
        .recv_timeout(Duration::from_secs(1))
        .unwrap_or_default();
    judge(&String::from_utf8_lossy(&said), status, patience)
}

/// Reads a trial from what it `said` and how it ended; `None` is one that was ended after `patience`.
fn judge(said: &str, status: Option<ExitStatus>, patience: Duration) -> Trial {
    let line = |kind: &str| {
        said.lines()
            .find_map(|line| line.strip_prefix(kind))
            .map(|rest| rest.trim().to_owned())
    };
    let ending = if line(OPENED).is_some() {
        // The card works, whatever the driver did while the process ended.
        Ending::Opened
    } else if let Some(why) = line(FAULT) {
        Ending::Failed(why)
    } else if let Some(status) = status {
        // Names the code in hexadecimal on Windows and the signal elsewhere.
        Ending::Crashed(status.to_string())
    } else {
        Ending::Hung(patience)
    };
    Trial {
        card: line(CARD),
        ending,
    }
}

/// The trial itself, in a process of its own: opens the card with the settings of the game, clears
/// a small picture on it and says on the standard output how far it came. Returns whether it worked.
#[must_use]
pub fn probe() -> bool {
    // The renderer panics when the driver refuses. The game reads the reason, so it becomes one line.
    std::panic::set_hook(Box::new(|panic| {
        let why = panic
            .payload()
            .downcast_ref::<String>()
            .map(String::as_str)
            .or_else(|| panic.payload().downcast_ref::<&str>().copied())
            .unwrap_or("no reason given");
        // Of "called `Result::unwrap()` on an `Err` value: …" only the error means something.
        let why = why.split_once("` value: ").map_or(why, |(_, error)| error);
        println!("{FAULT}{}", why.replace(['\r', '\n'], " "));
    }));
    let settings = renderer_settings(Systems::All);
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: settings.backends.unwrap_or_default(),
        dx12_shader_compiler: settings.dx12_shader_compiler.clone(),
        flags: settings.instance_flags,
        gles_minor_version: settings.gles3_minor_version,
    });
    let options = wgpu::RequestAdapterOptions {
        power_preference: settings.power_preference,
        ..wgpu::RequestAdapterOptions::default()
    };
    let Some(adapter) = block_on(instance.request_adapter(&options)) else {
        println!("{FAULT}no graphics card with a working driver was found");
        return false;
    };
    println!("{CARD}{}", describe(&adapter.get_info()));
    drop(adapter);
    let (device, queue, _, _) = block_on(initialize_renderer(&instance, &settings, &options));
    clear_a_picture(device.wgpu_device(), &queue);
    println!("{OPENED}");
    true
}

/// Has the card clear a picture of 64 by 64 pixels, and waits until it has.
fn clear_a_picture(device: &wgpu::Device, queue: &wgpu::Queue) {
    let picture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("graphics trial"),
        size: wgpu::Extent3d {
            width: 64,
            height: 64,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let view = picture.create_view(&wgpu::TextureViewDescriptor::default());
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    drop(encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: &view,
            resolve_target: None,
            ops: wgpu::Operations::default(),
        })],
        ..wgpu::RenderPassDescriptor::default()
    }));
    queue.submit([encoder.finish()]);
    device.poll(wgpu::Maintain::Wait);
}

/// The card, the graphics system and the driver in a few words, e.g. "Radeon RX 580 (Vulkan, driver radv Mesa 25.0.7)".
fn describe(info: &wgpu::AdapterInfo) -> String {
    let system = match info.backend {
        wgpu::Backend::Dx12 => "Direct3D 12",
        wgpu::Backend::Vulkan => "Vulkan",
        wgpu::Backend::Metal => "Metal",
        wgpu::Backend::Gl => "OpenGL",
        wgpu::Backend::BrowserWebGpu => "WebGPU",
        wgpu::Backend::Empty => "no graphics system",
    };
    let driver = format!("{} {}", info.driver, info.driver_info);
    match driver.trim() {
        "" => format!("{} ({system})", info.name),
        driver => format!("{} ({system}, driver {driver})", info.name),
    }
}

/// The log's line about the graphics: the card in use, what the trials took and why Vulkan was left out.
fn report(start: &GraphicsStart, card: &str) -> String {
    let took = start.asked_for.map_or_else(String::new, |took| {
        format!(", tried in {:.2} s", took.as_secs_f32())
    });
    let left_out = start.left_out.as_ref().map_or_else(String::new, |trial| {
        let card = trial.card.as_deref().unwrap_or("no card named");
        format!("; Vulkan was left out, because {} [{card}]", trial.ending)
    });
    format!("Graphics: {card}{took}{left_out}.")
}

/// Startup system: writes [`report`] into the log. An app without a renderer has no card to name.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Bevy systems take their parameters by value"
)]
pub(crate) fn log_graphics(
    start: Res<'_, GraphicsStart>,
    card: Option<Res<'_, RenderAdapterInfo>>,
) {
    if let Some(card) = card {
        info!("{}", report(&start, &describe(&card)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn trial(ending: Ending) -> Trial {
        Trial {
            card: Some("Card (Vulkan)".into()),
            ending,
        }
    }

    /// What is chosen when the first trial ends like `all` and the second like `second`, and how many were made.
    fn chosen(all: &Ending, second: &Ending) -> (Result<GraphicsStart, NoGraphics>, usize) {
        let mut asked = Vec::new();
        let result = choose(|systems| {
            asked.push(systems);
            trial(match systems {
                Systems::All => all.clone(),
                Systems::Direct3D12 => second.clone(),
            })
        });
        (result, asked.len())
    }

    fn every_fault() -> [Ending; 3] {
        [
            Ending::Failed("Device(Lost)".into()),
            Ending::Crashed("exit code: 0xc0000005".into()),
            Ending::Hung(PATIENCE),
        ]
    }

    #[test]
    fn a_good_first_trial_and_one_that_cannot_be_made_change_nothing() {
        for ending in [Ending::Opened, Ending::Unknown("refused".into())] {
            let result = chosen(&ending, &Ending::Opened);
            assert_eq!(result, (Ok(GraphicsStart::default()), 1));
        }
    }

    #[test]
    fn vulkan_is_left_out_after_a_failure_a_crash_and_a_hang() {
        for fault in every_fault() {
            // A second trial that hung or could not be made is no reason to give up.
            for second in [
                Ending::Opened,
                Ending::Hung(PATIENCE),
                Ending::Unknown("refused".into()),
            ] {
                let expected = GraphicsStart {
                    systems: Systems::Direct3D12,
                    left_out: Some(trial(fault.clone())),
                    asked_for: None,
                };
                assert_eq!(chosen(&fault, &second), (Ok(expected), 2));
            }
        }
    }

    #[test]
    fn when_nothing_works_the_player_reads_the_card_and_what_to_do() {
        for fault in every_fault() {
            let (result, _) = chosen(&fault, &Ending::Crashed("exit code: 0xc0000005".into()));
            let text = result.map_or_else(|error| error.to_string(), |start| format!("{start:?}"));
            for words in ["Card (Vulkan)", "update the graphics driver", "0xc0000005"] {
                assert!(text.contains(words), "{words}: {text}");
            }
        }
    }

    #[test]
    fn only_a_persons_game_on_windows_without_a_choice_by_hand_asks() {
        let person = Asking {
            windows: true,
            played: true,
            under_test: false,
            by_hand: false,
        };
        assert!(person.is_needed());
        for other in [
            Asking {
                windows: false,
                ..person
            },
            Asking {
                played: false,
                ..person
            },
            Asking {
                under_test: true,
                ..person
            },
            Asking {
                by_hand: true,
                ..person
            },
        ] {
            assert!(!other.is_needed(), "{other:?}");
        }
    }

    #[test]
    fn the_log_line_names_the_card_and_why_vulkan_was_left_out() {
        assert_eq!(
            report(&GraphicsStart::default(), "Card (Vulkan)"),
            "Graphics: Card (Vulkan)."
        );
        let start = GraphicsStart {
            systems: Systems::Direct3D12,
            left_out: Some(trial(Ending::Hung(PATIENCE))),
            asked_for: Some(Duration::from_millis(10_250)),
        };
        assert_eq!(
            report(&start, "Card (Direct3D 12)"),
            "Graphics: Card (Direct3D 12), tried in 10.25 s; Vulkan was left out, because opening \
             the graphics card did not end within 10 s [Card (Vulkan)]."
        );
    }

    /// Trials by real processes: each script behaves like one driver.
    #[cfg(unix)]
    #[test]
    fn a_process_is_judged_by_its_words_and_its_end() {
        let run = |script: &str, patience| {
            let mut command = Command::new("sh");
            command.args(["-c", script]);
            run_trial(command, patience)
        };
        let long = Duration::from_secs(60);
        let good = run("echo 'card A (Vulkan)'; echo opened", long);
        assert_eq!(good.card.as_deref(), Some("A (Vulkan)"));
        assert_eq!(good.ending, Ending::Opened);
        let crash_at_the_end = run("echo opened; kill -SEGV $$", long);
        assert_eq!(crash_at_the_end.ending, Ending::Opened);
        let failed = run("echo 'card A'; echo 'fault Device(Lost)'; exit 101", long);
        assert_eq!(failed.ending, Ending::Failed("Device(Lost)".into()));
        let crashed = run("echo 'card A'; kill -SEGV $$", long);
        assert_eq!(crashed.card.as_deref(), Some("A"));
        assert!(matches!(crashed.ending, Ending::Crashed(_)), "{crashed:?}");
        // More than a pipe holds.
        let wordy = run("head -c 300000 /dev/zero; echo; echo opened", long);
        assert_eq!(wordy.ending, Ending::Opened);

        let short = Duration::from_millis(300);
        let hung = run("echo 'card A'; exec sleep 60", short);
        assert_eq!(hung.card.as_deref(), Some("A"));
        assert_eq!(hung.ending, Ending::Hung(short));
        let missing = run_trial(Command::new("/there/is/no/such/program"), long);
        assert!(matches!(missing.ending, Ending::Unknown(_)), "{missing:?}");
    }
}
