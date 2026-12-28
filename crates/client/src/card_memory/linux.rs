//! The graphics cards a Linux system lists, with their memory.
//!
//! The kernel's `amdgpu` driver publishes it as a file beside each card's PCI numbers. NVIDIA's own
//! driver has no such file, but comes with the tool `nvidia-smi`, which prints it; it is run only
//! when the card in use is NVIDIA's. Other drivers (Intel's, `nouveau`, `radeon`) give no figure.

use super::{hex, InstalledCard, NoFigure};
use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Where the kernel lists its graphics cards.
const DRM_CLASS: &str = "/sys/class/drm";

/// NVIDIA's PCI vendor number.
const NVIDIA: u32 = 0x10de;

/// The driver's tool and what makes it print a line per card: `0x1C8210DE, 4096`, the device number
/// before the vendor's, and MiB.
const NVIDIA_TOOL: &str = "nvidia-smi";
const NVIDIA_QUERY: [&str; 2] = [
    "--query-gpu=pci.device_id,memory.total",
    "--format=csv,noheader,nounits",
];

/// How long the tool may take. It usually answers in a fraction of a second.
const TOOL_LIMIT: Duration = Duration::from_secs(2);

/// Bytes in one MiB.
const MIB: u64 = 1024 * 1024;

/// The installed cards of `vendor`, and the kernel's list of all others unless that is NVIDIA.
pub(super) fn installed_cards(vendor: u32) -> Result<Vec<InstalledCard>, NoFigure> {
    if vendor == NVIDIA {
        return output_of(NVIDIA_TOOL, &NVIDIA_QUERY, TOOL_LIMIT).map(|text| nvidia_cards(&text));
    }
    kernel_cards(Path::new(DRM_CLASS))
}

/// The cards below `class`, a directory laid out like [`DRM_CLASS`]. Its other entries are the cards'
/// connectors (`card1-DP-1`) and render nodes. A display without PCI numbers is left out.
fn kernel_cards(class: &Path) -> Result<Vec<InstalledCard>, NoFigure> {
    let entries = std::fs::read_dir(class).map_err(|error| NoFigure::Read {
        what: class.display().to_string(),
        reason: error.to_string(),
    })?;
    let is_card = |name: &str| {
        name.strip_prefix("card")
            .is_some_and(|number| number.parse::<u32>().is_ok())
    };
    Ok(entries
        .filter_map(Result::ok)
        .filter(|entry| entry.file_name().to_str().is_some_and(is_card))
        .filter_map(|entry| {
            let read =
                |file: &str| std::fs::read_to_string(entry.path().join("device").join(file)).ok();
            Some(InstalledCard {
                vendor: hex(&read("vendor")?)?,
                device: hex(&read("device")?)?,
                bytes: read("mem_info_vram_total").and_then(|text| text.trim().parse().ok()),
            })
        })
        .collect())
}

/// The cards in the output of [`NVIDIA_TOOL`]. A line that is not a card is left out, and a card whose
/// memory is not a number (`[N/A]`: it shares main memory) has no figure.
fn nvidia_cards(output: &str) -> Vec<InstalledCard> {
    output
        .lines()
        .filter_map(|line| {
            let (numbers, mib) = line.split_once(',')?;
            let numbers = hex(numbers)?;
            Some(InstalledCard {
                vendor: numbers & 0xffff,
                device: numbers >> 16,
                bytes: mib
                    .trim()
                    .parse::<u64>()
                    .ok()
                    .and_then(|mib| mib.checked_mul(MIB)),
            })
        })
        .collect()
}

/// What `program` prints, if it succeeds within `limit`; one that takes longer is stopped.
///
/// For a few lines only: nothing is read before the program has ended.
fn output_of(program: &str, arguments: &[&str], limit: Duration) -> Result<String, NoFigure> {
    let failed = |reason: String| NoFigure::Read {
        what: program.to_owned(),
        reason,
    };
    let mut child = Command::new(program)
        .args(arguments)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| failed(error.to_string()))?;
    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if started.elapsed() < limit => {
                std::thread::sleep(Duration::from_millis(10));
            }
            Ok(None) => {
                let stopped = child.kill().and_then(|()| child.wait());
                return Err(failed(match stopped {
                    Ok(_) => format!("no answer within {limit:?}"),
                    Err(error) => format!("no answer within {limit:?}, and {error}"),
                }));
            }
            Err(error) => return Err(failed(error.to_string())),
        }
    };
    if !status.success() {
        return Err(failed(status.to_string()));
    }
    let mut text = String::new();
    if let Some(mut output) = child.stdout.take() {
        output
            .read_to_string(&mut text)
            .map_err(|error| failed(error.to_string()))?;
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    /// The files of this project's server (an RX 580 beside a virtual display), an Intel card, a
    /// display that is no PCI device, and a connector.
    #[test]
    fn the_kernels_cards_are_read_with_their_memory() -> TestResult {
        let class = tempfile::tempdir()?;
        let write = |card: &str, files: &[(&str, &str)]| -> std::io::Result<()> {
            let device = class.path().join(card).join("device");
            std::fs::create_dir_all(&device)?;
            files
                .iter()
                .try_for_each(|(file, text)| std::fs::write(device.join(file), text))
        };
        write("card0", &[("vendor", "0x1234\n"), ("device", "0x1111\n")])?;
        let amd = [
            ("vendor", "0x1002\n"),
            ("device", "0x67df\n"),
            ("mem_info_vram_total", "4294967296\n"),
        ];
        write("card1", &amd)?;
        write("card1-DP-1", &amd)?;
        write("card2", &[("vendor", "0x8086\n"), ("device", "0x56a0\n")])?;
        write("card3", &[("uevent", "DRIVER=vc4\n")])?;
        write("renderD128", &amd)?;
        let mut cards = kernel_cards(class.path())?;
        cards.sort_by_key(|card| card.vendor);
        let found: Vec<_> = cards
            .iter()
            .map(|card| (card.vendor, card.device, card.bytes))
            .collect();
        assert_eq!(
            found,
            [
                (0x1002, 0x67df, Some(4096 * MIB)),
                (0x1234, 0x1111, None),
                (0x8086, 0x56a0, None),
            ]
        );
        assert!(matches!(
            kernel_cards(&class.path().join("missing")),
            Err(NoFigure::Read { .. })
        ));
        Ok(())
    }

    #[test]
    fn nvidias_tool_lists_numbers_and_mib() {
        let cards = nvidia_cards("0x1C8210DE, 4096\n0x268410DE, 24564\n0x234210DE, [N/A]\n");
        let found: Vec<_> = cards
            .iter()
            .map(|card| (card.vendor, card.device, card.bytes))
            .collect();
        assert_eq!(
            found,
            [
                (NVIDIA, 0x1c82, Some(4096 * MIB)),
                (NVIDIA, 0x2684, Some(24564 * MIB)),
                (NVIDIA, 0x2342, None),
            ]
        );
        assert_eq!(nvidia_cards("No devices were found\n"), []);
    }

    #[test]
    fn a_tool_that_is_missing_fails_or_hangs_is_a_reason_not_a_wait() {
        assert_eq!(
            output_of("echo", &["4096"], TOOL_LIMIT),
            Ok("4096\n".into())
        );
        let short = Duration::from_millis(50);
        for (program, arguments, limit) in [
            ("space-scuffle-no-such-tool", [""], TOOL_LIMIT),
            ("false", [""], TOOL_LIMIT),
            ("sleep", ["60"], short),
        ] {
            assert!(
                matches!(output_of(program, &arguments, limit), Err(NoFigure::Read { what, .. }) if what == program)
            );
        }
    }
}
