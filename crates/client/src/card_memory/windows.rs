//! The graphics cards a Windows system lists, with their memory.
//!
//! Every display driver has a numbered key below the display class key of the registry, in which it
//! records the card it was installed for and that card's memory. A key can outlive its card, which
//! is harmless: a card is only used when its PCI numbers are those of the adapter in use.

#[cfg(target_os = "windows")]
use super::NoFigure;
use super::{hex, InstalledCard};

/// The key of all display drivers, below `HKEY_LOCAL_MACHINE`.
#[cfg(target_os = "windows")]
const DISPLAY_CLASS: &str =
    r"SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}";

/// The value with the PCI numbers the driver was installed for.
#[cfg(target_os = "windows")]
const MATCHING_DEVICE: &str = "MatchingDeviceId";

/// The value with the card's memory in bytes.
#[cfg(target_os = "windows")]
const MEMORY_SIZE: &str = "HardwareInformation.qwMemorySize";

/// The cards display drivers are installed for. A key that cannot be opened or names no PCI device
/// (`Properties`, a remote desktop's display) is left out.
#[cfg(target_os = "windows")]
pub(super) fn installed_cards() -> Result<Vec<InstalledCard>, NoFigure> {
    let failed = |error: &dyn std::fmt::Display| NoFigure::Read {
        what: format!(r"HKLM\{DISPLAY_CLASS}"),
        reason: error.to_string(),
    };
    let class = windows_registry::LOCAL_MACHINE
        .open(DISPLAY_CLASS)
        .map_err(|error| failed(&error))?;
    Ok(class
        .keys()
        .map_err(|error| failed(&error))?
        .filter_map(|name| {
            let driver = class.open(name).ok()?;
            let size = driver.get_value(MEMORY_SIZE).ok();
            recorded_card(&driver.get_string(MATCHING_DEVICE).ok()?, size.as_deref())
        })
        .collect())
}

/// The card of a driver's key: `matching` is like `PCI\VEN_1002&DEV_67DF&REV_E7` in any case, `size` the
/// eight bytes of a number, lowest first, whichever type the driver gave the value.
fn recorded_card(matching: &str, size: Option<&[u8]>) -> Option<InstalledCard> {
    let matching = matching.to_ascii_uppercase();
    let numbers = matching.strip_prefix(r"PCI\")?;
    let number = |name: &str| {
        numbers
            .split('&')
            .find_map(|part| part.strip_prefix(name))
            .and_then(hex)
    };
    Some(InstalledCard {
        vendor: number("VEN_")?,
        device: number("DEV_")?,
        bytes: size
            .and_then(|bytes| bytes.try_into().ok())
            .map(u64::from_le_bytes),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drivers_key_names_its_card_and_the_memory() {
        let two_gib = (2_u64 << 30).to_le_bytes();
        let card = |vendor, device, bytes| {
            Some(InstalledCard {
                vendor,
                device,
                bytes,
            })
        };
        assert_eq!(
            recorded_card(r"PCI\VEN_1002&DEV_67DF&REV_E7", Some(&two_gib)),
            card(0x1002, 0x67df, Some(2 << 30))
        );
        assert_eq!(
            recorded_card(r"pci\ven_10de&dev_1c82&subsys_11bf1043", Some(&two_gib)),
            card(0x10de, 0x1c82, Some(2 << 30))
        );
        assert_eq!(
            recorded_card(r"PCI\VEN_8086&DEV_3E92", Some(&[0, 0, 0, 64])),
            card(0x8086, 0x3e92, None),
            "four bytes are not this value"
        );
        assert_eq!(
            recorded_card(r"PCI\VEN_8086&DEV_3E92", None),
            card(0x8086, 0x3e92, None)
        );
        assert_eq!(recorded_card(r"ROOT\BasicDisplay", Some(&two_gib)), None);
        assert_eq!(recorded_card(r"PCI\CC_0300", Some(&two_gib)), None);
    }
}
