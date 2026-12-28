//! How much memory the graphics card in use has, where the system says so without unsafe calls.
//!
//! # Responsibility
//! Neither wgpu nor the standard library gives the figure, and asking the graphics driver takes unsafe
//! calls, which this workspace forbids. [`of_adapter`] therefore reads what the system publishes
//! anyway and matches it to the adapter the renderer really uses:
//! - Linux: `mem_info_vram_total` of the kernel's `amdgpu` driver, and for a card of NVIDIA what the
//!   driver's own tool `nvidia-smi` lists ([`linux`]);
//! - Windows: what the display drivers record in the registry ([`windows`]);
//! - macOS and any other system or driver: nothing.
//!
//! Invariants:
//! - No figure is better than a wrong one. A card is matched by its PCI vendor and device number; when
//!   several installed cards match and their figures differ, there is none.
//! - Only a card with memory of its own has a figure. Graphics built into the processor use main memory
//!   and report the small part set aside for them, which says nothing about what a game may take.
//! - Not finding a figure is never a failure of the game: [`NoFigure`] says why, for the log.

#[cfg(any(target_os = "linux", test))]
mod linux;
#[cfg(any(target_os = "windows", test))]
mod windows;

use wgpu::{AdapterInfo, DeviceType};

/// Why the memory of the card in use is not known.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum NoFigure {
    /// The app does not render.
    #[error("no graphics card is in use")]
    NoAdapter,
    /// The adapter shares main memory, is software or is a virtual machine's.
    #[error("{0:?} is not a card with memory of its own")]
    NotACard(DeviceType),
    /// The renderer's backend does not say which PCI device it uses (OpenGL).
    #[error("the renderer does not name the card's PCI device")]
    NoDeviceNumber,
    /// This system has no source that can be read safely.
    #[error("this system does not tell a card's memory")]
    NoSource,
    /// The system's source could not be read.
    #[error("cannot read {what}: {reason}")]
    Read {
        /// The file, key or command.
        what: String,
        /// The system's reason.
        reason: String,
    },
    /// The source does not list the card in use, or lists it without a figure.
    #[error("the system gives no figure for card {vendor:04x}:{device:04x}")]
    NotListed {
        /// PCI vendor number.
        vendor: u32,
        /// PCI device number.
        device: u32,
    },
    /// Several installed cards have the numbers of the one in use, with different figures.
    #[error("{count} cards match the one in use and their figures differ")]
    Unclear {
        /// How many match.
        count: usize,
    },
}

/// A graphics card as the system lists it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct InstalledCard {
    /// PCI vendor number.
    vendor: u32,
    /// PCI device number.
    device: u32,
    /// Its own memory in bytes, if the system says.
    bytes: Option<u64>,
}

/// The memory in bytes of the card behind `adapter` (`None`: the app does not render).
///
/// It may wait up to two seconds for a driver's tool, so call it once, at startup.
///
/// # Errors
/// [`NoFigure`] when the figure is not known; the game then goes on with its default.
pub fn of_adapter(adapter: Option<&AdapterInfo>) -> Result<u64, NoFigure> {
    let adapter = adapter.ok_or(NoFigure::NoAdapter)?;
    figure(adapter, installed_cards)
}

/// [`of_adapter`] with the source of the installed cards, which gets the vendor number in use and is
/// only asked when the adapter can have a figure.
fn figure(
    adapter: &AdapterInfo,
    installed: impl FnOnce(u32) -> Result<Vec<InstalledCard>, NoFigure>,
) -> Result<u64, NoFigure> {
    if adapter.device_type != DeviceType::DiscreteGpu {
        return Err(NoFigure::NotACard(adapter.device_type));
    }
    let (vendor, device) = (adapter.vendor, adapter.device);
    if vendor == 0 || device == 0 {
        return Err(NoFigure::NoDeviceNumber);
    }
    let matching: Vec<_> = installed(vendor)?
        .into_iter()
        .filter(|card| (card.vendor, card.device) == (vendor, device))
        .map(|card| card.bytes.filter(|&bytes| bytes > 0))
        .collect();
    let first = matching.first().copied().flatten();
    if matching.iter().any(|&bytes| bytes != first) {
        return Err(NoFigure::Unclear {
            count: matching.len(),
        });
    }
    first.ok_or(NoFigure::NotListed { vendor, device })
}

/// The installed cards, at least those of `vendor`.
#[cfg(target_os = "linux")]
fn installed_cards(vendor: u32) -> Result<Vec<InstalledCard>, NoFigure> {
    linux::installed_cards(vendor)
}

/// The installed cards of every vendor.
#[cfg(target_os = "windows")]
fn installed_cards(_vendor: u32) -> Result<Vec<InstalledCard>, NoFigure> {
    windows::installed_cards()
}

/// No source on this system.
#[cfg(not(any(target_os = "linux", target_os = "windows")))]
fn installed_cards(_vendor: u32) -> Result<Vec<InstalledCard>, NoFigure> {
    Err(NoFigure::NoSource)
}

/// A hexadecimal number, with or without `0x`.
#[cfg(any(target_os = "linux", target_os = "windows", test))]
fn hex(text: &str) -> Option<u32> {
    let text = text.trim();
    let digits = text
        .strip_prefix("0x")
        .or_else(|| text.strip_prefix("0X"))
        .unwrap_or(text);
    u32::from_str_radix(digits, 16).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    const GIB: u64 = 1 << 30;

    fn adapter(device_type: DeviceType, vendor: u32, device: u32) -> AdapterInfo {
        AdapterInfo {
            name: "fixture".into(),
            vendor,
            device,
            device_type,
            driver: String::new(),
            driver_info: String::new(),
            backend: wgpu::Backend::Vulkan,
        }
    }

    fn card(vendor: u32, device: u32, bytes: Option<u64>) -> InstalledCard {
        InstalledCard {
            vendor,
            device,
            bytes,
        }
    }

    #[test]
    fn the_figure_is_that_of_the_card_in_use() {
        let in_use = adapter(DeviceType::DiscreteGpu, 0x1002, 0x67df);
        let of = |cards: Vec<InstalledCard>| figure(&in_use, |_| Ok(cards));
        let other = card(0x10de, 0x1c82, Some(2 * GIB));
        let own = card(0x1002, 0x67df, Some(4 * GIB));
        assert_eq!(of(vec![other, own]), Ok(4 * GIB));
        assert_eq!(of(vec![own, own]), Ok(4 * GIB), "two alike are clear");
        assert_eq!(
            of(vec![own, card(0x1002, 0x67df, Some(8 * GIB))]),
            Err(NoFigure::Unclear { count: 2 })
        );
        assert_eq!(
            of(vec![own, card(0x1002, 0x67df, None)]),
            Err(NoFigure::Unclear { count: 2 })
        );
        let not_listed = Err(NoFigure::NotListed {
            vendor: 0x1002,
            device: 0x67df,
        });
        assert_eq!(of(vec![other]), not_listed);
        assert_eq!(of(vec![card(0x1002, 0x67df, None)]), not_listed);
        assert_eq!(of(vec![card(0x1002, 0x67df, Some(0))]), not_listed);
    }

    #[test]
    fn an_adapter_that_cannot_have_a_figure_asks_nothing() {
        let asked = |adapter: &AdapterInfo| {
            figure(adapter, |_| {
                Ok(vec![card(adapter.vendor, adapter.device, Some(GIB / 4))])
            })
        };
        for shared in [
            DeviceType::IntegratedGpu,
            DeviceType::Cpu,
            DeviceType::VirtualGpu,
            DeviceType::Other,
        ] {
            assert_eq!(
                asked(&adapter(shared, 0x1002, 0x1638)),
                Err(NoFigure::NotACard(shared))
            );
        }
        assert_eq!(
            asked(&adapter(DeviceType::DiscreteGpu, 0x1002, 0)),
            Err(NoFigure::NoDeviceNumber)
        );
        assert_eq!(of_adapter(None), Err(NoFigure::NoAdapter));
    }
}
